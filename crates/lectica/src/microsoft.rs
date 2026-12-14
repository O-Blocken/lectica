//! Microsoft (Teams) session controller: Entra ID device-code sign-in, silent refresh through
//! the OS credential store, and the assignments/homework fetch for the background poller.
//!
//! The backend thread owns this module's state. Access tokens live only in memory; the Microsoft
//! refresh token is persisted through `TokenStore` under its own credential name (see
//! `platform::keyring`). Nothing here logs or prints tokens or the functions key.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jiff::ZonedDateTime;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use studica_api::NetworkErrorKind;
use studica_api::session::Session;
use studica_api::teams::{
    DeviceCodePoll, MicrosoftTokens, TeamsAuthClient, TeamsAuthConfig, TeamsClient,
    TeamsClientConfig, TeamsError,
};
use studica_core::{SourceError, TeamsSource, WorkUpdate};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use crate::backend::BackendEvent;
use crate::platform::keyring::{SessionToken, TokenStore};
use crate::real::{
    LoginSink, RealError, clear_signed_out_marker, signed_out_marker_is_set,
    write_signed_out_marker,
};

/// Refresh the access token this long before it expires.
const ACCESS_TOKEN_REFRESH_SKEW: Duration = Duration::from_secs(60);
/// Overall deadline for a device-code sign-in (the code itself expires in 15 minutes).
const SIGN_IN_DEADLINE: Duration = Duration::from_secs(15 * 60);
/// First wait after a transient device-code poll failure; it doubles up to
/// [`POLL_RETRY_MAX_DELAY`]. The user enters the code in a browser, and a phone cuts the network
/// of Lectica in the background meanwhile, so the poll keeps trying until the code expires.
const POLL_RETRY_DELAY: Duration = Duration::from_secs(2);
const POLL_RETRY_MAX_DELAY: Duration = Duration::from_secs(10);

/// UI-facing categories of a failed Microsoft sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicrosoftSignInError {
    /// The user cancelled before completing sign-in. No failure event is emitted for it.
    Cancelled,
    /// The network or Microsoft service could not be reached.
    Network,
    /// A request timed out.
    Timeout,
    /// The user declined the sign-in.
    Declined,
    /// The device code expired before sign-in completed.
    Expired,
    /// A sign-in policy (Conditional Access) blocked the flow.
    Blocked,
    /// The Teams function key could not be discovered.
    FunctionKey,
    /// Sign-in succeeded but the refresh token could not be saved to the OS credential store.
    TokenSave,
    /// Any other refusal.
    Unexpected,
}

impl MicrosoftSignInError {
    /// Value-free category for diagnostics.
    pub fn diagnostic(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::Declined => "declined",
            Self::Expired => "expired",
            Self::Blocked => "blocked",
            Self::FunctionKey => "function-key",
            Self::TokenSave => "token-save",
            Self::Unexpected => "unexpected",
        }
    }
}

/// Endpoints of the Microsoft side: the Entra auth endpoints plus the Teams app/API origins.
#[derive(Clone)]
pub struct MicrosoftEndpoints {
    auth: TeamsAuthConfig,
    api_base: String,
    app_origin: String,
}

impl MicrosoftEndpoints {
    /// The production Entra `organizations` tenant and the Teams Studica app/API origins.
    pub fn production() -> Result<Self, MicrosoftSignInError> {
        Ok(Self {
            auth: TeamsAuthConfig::production().map_err(sign_in_error)?,
            api_base: studica_api::models::teams::TEAMS_API_ORIGIN.to_owned(),
            app_origin: studica_api::models::teams::TEAMS_APP_ORIGIN.to_owned(),
        })
    }

    /// Overrides every endpoint; used by offline tests against a loopback mock.
    #[cfg(test)]
    pub fn for_test(auth: TeamsAuthConfig, api_base: &str, app_origin: &str) -> Self {
        Self {
            auth,
            api_base: api_base.to_owned(),
            app_origin: app_origin.to_owned(),
        }
    }
}

struct MicrosoftState {
    /// In-memory access token plus its expiry deadline.
    tokens: Option<(MicrosoftTokens, Instant)>,
    /// The persisted refresh token copy, if any.
    stored_refresh: Option<SessionToken>,
    /// The Teams API client kept alive between work syncs (one connection pool and one cached
    /// function key per school code); dropped on sign-out.
    teams: Option<CachedTeamsClient>,
}

/// A reused [`TeamsClient`] together with the school code it was built for.
struct CachedTeamsClient {
    school_code: String,
    client: TeamsClient,
}

#[derive(Clone)]
pub struct MicrosoftControl {
    inner: Arc<AsyncMutex<MicrosoftState>>,
    auth: Arc<TeamsAuthClient>,
    endpoints: MicrosoftEndpoints,
    token_store: TokenStore,
    sign_out_marker: Option<PathBuf>,
    settings: crate::settings::SharedSettings,
    startup_signed_in: bool,
}

impl MicrosoftControl {
    /// Builds the controller and reads the persisted refresh token (if any) so a restart can
    /// resume silently.
    pub fn new(
        endpoints: MicrosoftEndpoints,
        settings: crate::settings::SharedSettings,
        token_store: TokenStore,
        sign_out_marker: Option<PathBuf>,
    ) -> Result<Self, MicrosoftSignInError> {
        let auth = TeamsAuthClient::new(endpoints.auth.clone()).map_err(sign_in_error)?;
        let stored_refresh = match signed_out_marker_is_set(sign_out_marker.as_deref()) {
            Ok(false) => token_store.load(),
            Ok(true) => Ok(None),
            Err(error) => {
                tracing::warn!(diagnostic = %error.diagnostic(), "microsoft sign-out state could not be read");
                Ok(None)
            }
        };
        let stored_refresh = match stored_refresh {
            Ok(token) => token,
            Err(error) => {
                tracing::warn!(
                    diagnostic = %error.diagnostic(),
                    "stored microsoft refresh token could not be read; sign-in is required"
                );
                None
            }
        };
        let startup_signed_in = stored_refresh.is_some();
        Ok(Self {
            inner: Arc::new(AsyncMutex::new(MicrosoftState {
                tokens: None,
                stored_refresh,
                teams: None,
            })),
            auth: Arc::new(auth),
            endpoints,
            token_store,
            sign_out_marker,
            settings,
            startup_signed_in,
        })
    }

    /// Whether the process started with a stored Microsoft session (for the initial UI state).
    pub fn startup_signed_in(&self) -> bool {
        self.startup_signed_in
    }

    /// Whether a Microsoft session exists (in memory or persisted).
    // Kept for the UI lane's Microsoft status display.
    #[allow(dead_code)]
    pub async fn is_signed_in(&self) -> bool {
        let state = self.inner.lock().await;
        state.tokens.is_some() || state.stored_refresh.is_some()
    }

    /// Stores a completed sign-in: refresh token to the OS credential store, tokens in memory.
    pub async fn install_tokens(
        &self,
        tokens: MicrosoftTokens,
    ) -> Result<(), MicrosoftSignInError> {
        let refresh = tokens
            .refresh_token()
            .filter(|token| !token.is_empty())
            .map(SessionToken::new)
            .ok_or(MicrosoftSignInError::Unexpected)?;
        let mut state = self.inner.lock().await;
        self.token_store
            .save(&refresh)
            .map_err(|_| MicrosoftSignInError::TokenSave)?;
        clear_signed_out_marker(self.sign_out_marker.as_deref())
            .map_err(|_| MicrosoftSignInError::TokenSave)?;
        state.stored_refresh = Some(refresh);
        state.tokens = Some((tokens, Instant::now()));
        Ok(())
    }

    /// Clears both the in-memory tokens, the persisted credential and the reused Teams client.
    pub async fn sign_out(&self) -> Result<(), RealError> {
        let mut state = self.inner.lock().await;
        let marker_result = write_signed_out_marker(self.sign_out_marker.as_deref());
        let delete_result = self.token_store.delete().map_err(RealError::from);
        state.tokens = None;
        state.stored_refresh = None;
        state.teams = None;
        marker_result.and(delete_result)
    }

    /// Fetches assignments and homework via [`TeamsSource`], refreshing the Entra access token
    /// (and rotating the stored refresh token) as needed.
    ///
    /// The [`TeamsClient`] is created once per school code and reused by later syncs, so its
    /// connection pool and discovered function key are not thrown away; only the bearer session
    /// is swapped for the one this call just refreshed.
    pub async fn fetch_work(&self, from: Date, to: Date) -> Result<WorkUpdate, SourceError> {
        let session = self.access_session().await?;
        let (student_id, school_code) = {
            let settings = crate::settings::lock(&self.settings);
            (
                settings.student_entity_id.clone(),
                settings.school_code.clone().unwrap_or_default(),
            )
        };
        let Some(student_id) = student_id.filter(|id| !id.is_empty()) else {
            tracing::debug!("microsoft work sync skipped: no student entity id yet");
            return Err(SourceError::Other);
        };
        let client = self.teams_client(session, school_code).await?;
        TeamsSource::new(client, student_id)
            .fetch_work(from, to)
            .await
    }

    /// The Teams client for `school_code`: reused (with its pool and function key) when the school
    /// did not change, rebuilt when it did, and always carrying the latest bearer session.
    async fn teams_client(
        &self,
        session: Session,
        school_code: String,
    ) -> Result<TeamsClient, SourceError> {
        let mut state = self.inner.lock().await;
        if let Some(cached) = state
            .teams
            .as_ref()
            .filter(|cached| cached.school_code == school_code)
        {
            cached.client.set_session(session);
            return Ok(cached.client.clone());
        }
        let config = TeamsClientConfig::build(&self.endpoints.api_base, &self.endpoints.app_origin)
            .map_err(|_| SourceError::Other)?
            .with_school_code(school_code.clone());
        let client = TeamsClient::new(config, session).map_err(|_| SourceError::Other)?;
        state.teams = Some(CachedTeamsClient {
            school_code,
            client: client.clone(),
        });
        Ok(client)
    }

    /// A bearer session from the in-memory access token, refreshing silently when needed.
    async fn access_session(&self) -> Result<Session, SourceError> {
        let mut state = self.inner.lock().await;
        let fresh = state
            .tokens
            .as_ref()
            .is_some_and(|(_, deadline)| *deadline > Instant::now() + ACCESS_TOKEN_REFRESH_SKEW);
        if fresh {
            let (tokens, _) = state.tokens.as_ref().ok_or(SourceError::Other)?;
            return Ok(Session::with_bearer(tokens.access_token()));
        }
        let refresh = state
            .stored_refresh
            .clone()
            .ok_or(SourceError::MicrosoftUnauthorized)?;
        if refresh.is_expired() {
            drop(state);
            self.forget_session().await;
            return Err(SourceError::MicrosoftUnauthorized);
        }
        tracing::debug!("microsoft oauth refresh started");
        let tokens = match self.auth.refresh(refresh.expose_secret()).await {
            Ok(tokens) => tokens,
            Err(TeamsError::RefreshTokenExpired) | Err(TeamsError::Unauthorized) => {
                drop(state);
                self.forget_session().await;
                return Err(SourceError::MicrosoftUnauthorized);
            }
            Err(error) => {
                tracing::debug!(
                    diagnostic = error.diagnostic(),
                    "microsoft oauth refresh failed"
                );
                return Err(SourceError::Transient);
            }
        };
        // Entra may rotate the refresh token on use; persist the new one when it does.
        if let Some(rotated) = tokens
            .refresh_token()
            .filter(|token| !token.is_empty() && *token != refresh.expose_secret())
        {
            let stored = SessionToken::new(rotated);
            self.token_store
                .save(&stored)
                .map_err(|_| SourceError::Other)?;
            state.stored_refresh = Some(stored);
        }
        let session = Session::with_bearer(tokens.access_token());
        let deadline = Instant::now() + tokens.expires_in();
        state.tokens = Some((tokens, deadline));
        tracing::debug!("microsoft oauth refresh succeeded");
        Ok(session)
    }

    /// Drops every trace of the Microsoft session after an expired or revoked refresh token.
    async fn forget_session(&self) {
        {
            let mut state = self.inner.lock().await;
            state.tokens = None;
            state.stored_refresh = None;
            state.teams = None;
        }
        if let Err(error) = self.token_store.delete() {
            tracing::warn!(
                diagnostic = %error.diagnostic(),
                "expired microsoft refresh token could not be deleted"
            );
        }
    }
}

/// Runs one complete device-code sign-in. Dropping this future aborts the flow.
///
/// Emits [`BackendEvent::MicrosoftSignInCode`] with the user code and verification URI to show,
/// then returns `Ok(())` once the tokens are stored; the caller emits the terminal event.
/// [`MicrosoftSignInError::Cancelled`] means the user backed out and wants no failure event.
pub async fn drive_microsoft_sign_in(
    control: MicrosoftControl,
    attempt: u64,
    cancel: &mut mpsc::Receiver<u64>,
    sink: LoginSink,
) -> Result<(), MicrosoftSignInError> {
    tokio::select! {
        biased;
        () = wait_for_cancel(cancel, attempt) => Err(MicrosoftSignInError::Cancelled),
        result = tokio::time::timeout(SIGN_IN_DEADLINE, drive_inner(control, attempt, sink)) => match result {
            Ok(result) => result,
            Err(_) => Err(MicrosoftSignInError::Expired),
        },
    }
}

async fn wait_for_cancel(cancel: &mut mpsc::Receiver<u64>, attempt: u64) {
    loop {
        match cancel.recv().await {
            Some(cancelled) if cancelled == attempt => return,
            Some(_) => {}
            None => std::future::pending::<()>().await,
        }
    }
}

async fn drive_inner(
    control: MicrosoftControl,
    attempt: u64,
    sink: LoginSink,
) -> Result<(), MicrosoftSignInError> {
    let LoginSink { events, wake } = sink;
    let code = control
        .auth
        .start_device_code()
        .await
        .map_err(sign_in_error)?;
    let expires_at = civil_deadline(code.expires_in);
    if events
        .send(BackendEvent::MicrosoftSignInCode {
            attempt,
            user_code: code.user_code.clone(),
            verification_uri: code.verification_uri.clone(),
            expires_at,
        })
        .await
        .is_ok()
    {
        wake();
    }
    let code_expires = Instant::now() + code.expires_in;
    let mut retry_delay = POLL_RETRY_DELAY;
    loop {
        match control.auth.poll(&code).await {
            Ok(DeviceCodePoll::Pending { retry_after }) => {
                retry_delay = POLL_RETRY_DELAY;
                tokio::time::sleep(retry_after).await;
            }
            Ok(DeviceCodePoll::Completed(tokens)) => {
                control.install_tokens(tokens).await?;
                return Ok(());
            }
            Err(error) if is_transient(&error) && Instant::now() < code_expires => {
                tracing::debug!(
                    ?retry_delay,
                    "microsoft sign-in poll failed transiently; retrying"
                );
                tokio::time::sleep(retry_delay).await;
                retry_delay = (retry_delay * 2).min(POLL_RETRY_MAX_DELAY);
            }
            Err(error) => return Err(sign_in_error(error)),
        }
    }
}

/// Failures a later poll can recover from: no network (as on a phone with Lectica in the
/// background), throttling and server errors.
fn is_transient(error: &TeamsError) -> bool {
    matches!(
        error,
        TeamsError::Network { .. }
            | TeamsError::RateLimited { .. }
            | TeamsError::Http {
                status: 500..=599,
                ..
            }
    )
}

/// The wall-clock moment `offset` from now, in Danish local time.
fn civil_deadline(offset: Duration) -> DateTime {
    let now = match TimeZone::get("Europe/Copenhagen") {
        Ok(zone) => ZonedDateTime::now().with_time_zone(zone),
        Err(_) => ZonedDateTime::now(),
    };
    let Ok(span) =
        jiff::Span::new().try_seconds(i64::try_from(offset.as_secs()).unwrap_or(i64::MAX))
    else {
        return now.datetime();
    };
    now.checked_add(span)
        .map(|deadline| deadline.datetime())
        .unwrap_or_else(|_| now.datetime())
}

fn sign_in_error(error: TeamsError) -> MicrosoftSignInError {
    match error {
        TeamsError::Network {
            kind: NetworkErrorKind::Timeout,
            ..
        } => MicrosoftSignInError::Timeout,
        TeamsError::Network { .. } | TeamsError::RateLimited { .. } | TeamsError::Http { .. } => {
            MicrosoftSignInError::Network
        }
        TeamsError::DeviceCodeExpired => MicrosoftSignInError::Expired,
        TeamsError::Declined => MicrosoftSignInError::Declined,
        TeamsError::Blocked => MicrosoftSignInError::Blocked,
        TeamsError::FunctionKeyNotFound => MicrosoftSignInError::FunctionKey,
        TeamsError::SchemaChanged { .. }
        | TeamsError::ResponseTooLarge { .. }
        | TeamsError::Unauthorized
        | TeamsError::RefreshTokenExpired => MicrosoftSignInError::Unexpected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::platform::keyring::{TokenNamespace, TokenStore};
    use crate::settings::{Settings, shared};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    fn endpoints(server: &MockServer) -> MicrosoftEndpoints {
        let auth = TeamsAuthConfig::production()
            .expect("production auth config")
            .with_endpoints(
                format!("{}/organizations/oauth2/v2.0/devicecode", server.uri())
                    .parse()
                    .expect("device code url"),
                format!("{}/organizations/oauth2/v2.0/token", server.uri())
                    .parse()
                    .expect("token url"),
            );
        MicrosoftEndpoints::for_test(auth, &server.uri(), &server.uri())
    }

    #[tokio::test]
    async fn device_code_sign_in_stores_the_refresh_token_and_sign_out_clears_it() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/devicecode"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "device_code": "SENTINEL-DEVICE",
                "user_code": "ABC123",
                "verification_uri": "https://login.microsoft.com/device",
                "expires_in": 900,
                "interval": 60
            })))
            .mount(&server)
            .await;
        // One completed poll is enough here; the pending/slow-down loop is covered by the
        // studica-api auth tests.
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "SENTINEL-ACCESS",
                "refresh_token": "SENTINEL-REFRESH",
                "expires_in": 8284
            })))
            .mount(&server)
            .await;

        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let control = MicrosoftControl::new(
            endpoints(&server),
            shared(Settings::default()),
            store.clone(),
            None,
        )
        .expect("control");
        assert!(!control.startup_signed_in());

        let (events, mut receiver) = mpsc::channel(8);
        let (_cancel, mut cancel_rx) = mpsc::channel(8);
        let sink = LoginSink {
            events,
            wake: Arc::new(|| {}),
        };
        drive_microsoft_sign_in(control.clone(), 1, &mut cancel_rx, sink)
            .await
            .expect("sign-in completes");

        match receiver.try_recv().expect("code event") {
            BackendEvent::MicrosoftSignInCode {
                attempt,
                user_code,
                verification_uri,
                ..
            } => {
                assert_eq!(attempt, 1);
                assert_eq!(user_code, "ABC123");
                assert_eq!(verification_uri, "https://login.microsoft.com/device");
            }
            other => panic!("unexpected event {other:?}"),
        }
        assert!(control.is_signed_in().await);
        let stored = store.load().expect("load").expect("stored token");
        assert_eq!(stored.expose_secret(), "SENTINEL-REFRESH");

        control.sign_out().await.expect("sign out");
        assert!(!control.is_signed_in().await);
        assert!(store.load().expect("load").is_none());
    }

    #[tokio::test]
    async fn stored_session_stays_signed_out_when_credential_deletion_fails() {
        let server = MockServer::start().await;
        let directory = tempfile::tempdir().unwrap();
        let marker = directory.path().join("microsoft-signed-out");
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        store
            .save(&SessionToken::new("previous-refresh-token"))
            .unwrap();
        let settings = shared(Settings::default());
        let restart = || {
            MicrosoftControl::new(
                endpoints(&server),
                settings.clone(),
                store.clone(),
                Some(marker.clone()),
            )
            .unwrap()
        };
        let control = restart();
        assert!(control.startup_signed_in());
        store.fail_deletes();
        assert!(control.sign_out().await.is_err());
        assert!(!control.is_signed_in().await);

        let reopened = restart();
        assert!(!reopened.startup_signed_in());
        assert!(!reopened.is_signed_in().await);
        mock_sign_in(&server, RotatingTokens::new(3600)).await;
        sign_in(&reopened).await;
        assert!(restart().startup_signed_in());
    }

    #[tokio::test]
    async fn a_cancelled_sign_in_reports_its_category() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/devicecode"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "device_code": "SENTINEL-DEVICE",
                "user_code": "ABC123",
                "verification_uri": "https://login.microsoft.com/device",
                "expires_in": 900,
                "interval": 60
            })))
            .mount(&server)
            .await;
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let control =
            MicrosoftControl::new(endpoints(&server), shared(Settings::default()), store, None)
                .expect("control");
        let (events, _receiver) = mpsc::channel(8);
        let (cancel, mut cancel_rx) = mpsc::channel(8);
        let sink = LoginSink {
            events,
            wake: Arc::new(|| {}),
        };
        cancel.try_send(7).expect("queue cancel");
        let result = drive_microsoft_sign_in(control, 7, &mut cancel_rx, sink).await;
        assert_eq!(result, Err(MicrosoftSignInError::Cancelled));
    }

    // --- Teams client reuse across work syncs -------------------------------------

    /// The Teams web app page the function key is discovered from.
    const SYNC_INDEX_HTML: &str = r#"<html><head><script defer=defer src=main.db5b86ee53be1cdbd897.bundle.js></script></head><body></body></html>"#;
    /// A bundle in the webpack module shape the key extractor expects.
    const SYNC_BUNDLE_JS: &str = concat!(
        "(()=>{const t=\"other\";})();",
        r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#,
        ",u=9;",
    );
    const SYNC_STUDENT_OPERATION: &str =
        include_str!("../../../fixtures/teams-student-operation.json");
    const SYNC_STUDENT_ASSIGNMENTS: &str =
        include_str!("../../../fixtures/teams-student-assignments.json");
    const SYNC_CALENDARS: &str = include_str!("../../../fixtures/teams-calendars.json");
    const SYNC_STATISTICS: &str = include_str!("../../../fixtures/teams-statistics.json");

    /// Mounts the function-key page/bundle plus the four Teams API calls one work sync makes.
    async fn mock_work_surface(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/index.html"))
            .respond_with(ResponseTemplate::new(200).set_body_string(SYNC_INDEX_HTML.to_owned()))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/main.db5b86ee53be1cdbd897.bundle.js"))
            .respond_with(ResponseTemplate::new(200).set_body_string(SYNC_BUNDLE_JS.to_owned()))
            .mount(server)
            .await;
        for (endpoint, body) in [
            ("/api/StudentOperation", SYNC_STUDENT_OPERATION),
            ("/api/StudentAssignments", SYNC_STUDENT_ASSIGNMENTS),
            ("/api/CalandersFunction", SYNC_CALENDARS),
            ("/api/StudentStatisticalAnalytics", SYNC_STATISTICS),
        ] {
            Mock::given(method("POST"))
                .and(path(endpoint))
                .respond_with(ResponseTemplate::new(200).set_body_string(body.to_owned()))
                .mount(server)
                .await;
        }
    }

    /// The Entra token endpoint: a fresh access/refresh pair per call, with the given
    /// access-token lifetime (one second forces the refresh-and-rotate path on every sync).
    struct RotatingTokens {
        issued: AtomicUsize,
        expires_in: u64,
    }

    impl RotatingTokens {
        fn new(expires_in: u64) -> Self {
            Self {
                issued: AtomicUsize::new(0),
                expires_in,
            }
        }
    }

    impl Respond for RotatingTokens {
        fn respond(&self, _request: &Request) -> ResponseTemplate {
            let sequence = self.issued.fetch_add(1, Ordering::SeqCst) + 1;
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": format!("SENTINEL-ACCESS-{sequence}"),
                "refresh_token": format!("SENTINEL-REFRESH-{sequence}"),
                "expires_in": self.expires_in
            }))
        }
    }

    /// Mounts the device-code and token endpoints one silent sign-in needs.
    async fn mock_sign_in(server: &MockServer, tokens: RotatingTokens) {
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/devicecode"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "device_code": "SENTINEL-DEVICE",
                "user_code": "ABC123",
                "verification_uri": "https://login.microsoft.com/device",
                "expires_in": 900,
                "interval": 60
            })))
            .mount(server)
            .await;
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/token"))
            .respond_with(tokens)
            .mount(server)
            .await;
    }

    /// Completes a device-code sign-in so the control holds real in-memory tokens.
    async fn sign_in(control: &MicrosoftControl) {
        let code = control.auth.start_device_code().await.expect("device code");
        match control.auth.poll(&code).await.expect("token poll") {
            DeviceCodePoll::Completed(tokens) => {
                control
                    .install_tokens(tokens)
                    .await
                    .expect("install tokens");
            }
            other => panic!("unexpected poll {other:?}"),
        }
    }

    fn work_settings(school_code: &str) -> Settings {
        Settings {
            school_code: Some(school_code.to_owned()),
            student_entity_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
            ..Settings::default()
        }
    }

    fn work_window() -> (Date, Date) {
        (
            Date::new(2026, 12, 7).expect("from date"),
            Date::new(2026, 12, 13).expect("to date"),
        )
    }

    fn count_path(requests: &[Request], path: &str) -> usize {
        requests
            .iter()
            .filter(|request| request.url.path() == path)
            .count()
    }

    fn bearer_tokens(requests: &[Request], path: &str) -> Vec<String> {
        requests
            .iter()
            .filter(|request| request.url.path() == path)
            .filter_map(|request| request.headers.get("authorization"))
            .map(|value| value.to_str().expect("ascii header").to_owned())
            .collect()
    }

    #[tokio::test]
    async fn two_work_syncs_reuse_the_teams_client_and_discover_the_key_once() {
        let server = MockServer::start().await;
        mock_work_surface(&server).await;
        // A long-lived access token: no refresh happens during the two syncs.
        mock_sign_in(&server, RotatingTokens::new(8284)).await;
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let control = MicrosoftControl::new(
            endpoints(&server),
            shared(work_settings("school-a")),
            store,
            None,
        )
        .expect("control");
        sign_in(&control).await;

        let (from, to) = work_window();
        control.fetch_work(from, to).await.expect("first sync");
        control.fetch_work(from, to).await.expect("second sync");

        let requests = server.received_requests().await.expect("requests");
        assert_eq!(
            count_path(&requests, "/index.html"),
            1,
            "the function key must be discovered once and then reused by the cached client"
        );
        assert_eq!(
            count_path(&requests, "/api/StudentOperation"),
            2,
            "both syncs ran"
        );
    }

    #[tokio::test]
    async fn a_changed_school_code_gets_a_distinct_teams_client() {
        let server = MockServer::start().await;
        mock_work_surface(&server).await;
        mock_sign_in(&server, RotatingTokens::new(8284)).await;
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let settings = shared(work_settings("school-a"));
        let control = MicrosoftControl::new(endpoints(&server), settings.clone(), store, None)
            .expect("control");
        sign_in(&control).await;

        let (from, to) = work_window();
        control.fetch_work(from, to).await.expect("first sync");
        {
            let mut settings = crate::settings::lock(&settings);
            settings.school_code = Some("school-b".to_owned());
        }
        control.fetch_work(from, to).await.expect("second sync");

        let requests = server.received_requests().await.expect("requests");
        assert_eq!(
            count_path(&requests, "/index.html"),
            2,
            "a different school code must get its own client and key"
        );
        let school_codes: Vec<String> = requests
            .iter()
            .filter(|request| request.url.path() == "/api/StudentOperation")
            .filter_map(|request| request.headers.get("schoolcode"))
            .map(|value| value.to_str().expect("ascii header").to_owned())
            .collect();
        assert_eq!(school_codes, vec!["school-a", "school-b"]);
    }

    #[tokio::test]
    async fn sign_out_drops_the_cached_teams_client() {
        let server = MockServer::start().await;
        mock_work_surface(&server).await;
        mock_sign_in(&server, RotatingTokens::new(8284)).await;
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let control = MicrosoftControl::new(
            endpoints(&server),
            shared(work_settings("school-a")),
            store.clone(),
            None,
        )
        .expect("control");
        sign_in(&control).await;

        let (from, to) = work_window();
        control.fetch_work(from, to).await.expect("first sync");
        control.sign_out().await.expect("sign out");
        sign_in(&control).await;
        control.fetch_work(from, to).await.expect("second sync");

        let requests = server.received_requests().await.expect("requests");
        assert_eq!(
            count_path(&requests, "/index.html"),
            2,
            "sign-out must drop the cached client, its key and its connection pool"
        );
    }

    #[tokio::test]
    async fn every_work_sync_carries_the_latest_access_token() {
        let server = MockServer::start().await;
        mock_work_surface(&server).await;
        // One-second lifetimes: the sign-in token is stale at once, so every sync refreshes.
        mock_sign_in(&server, RotatingTokens::new(1)).await;
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let control = MicrosoftControl::new(
            endpoints(&server),
            shared(work_settings("school-a")),
            store.clone(),
            None,
        )
        .expect("control");
        sign_in(&control).await;

        let (from, to) = work_window();
        control.fetch_work(from, to).await.expect("first sync");
        control.fetch_work(from, to).await.expect("second sync");

        let requests = server.received_requests().await.expect("requests");
        assert_eq!(
            bearer_tokens(&requests, "/api/StudentOperation"),
            vec!["Bearer SENTINEL-ACCESS-2", "Bearer SENTINEL-ACCESS-3"],
            "each sync must present the access token issued by its own refresh"
        );
        assert_eq!(
            count_path(&requests, "/index.html"),
            1,
            "the client stays cached"
        );
        let rotated = store.load().expect("load").expect("stored refresh token");
        assert_eq!(
            rotated.expose_secret(),
            "SENTINEL-REFRESH-3",
            "the rotated refresh token is persisted after every sync"
        );
    }
}
