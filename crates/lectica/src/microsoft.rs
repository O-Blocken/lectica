//! Microsoft (Teams) session controller: Entra ID device-code sign-in, silent refresh through
//! the OS credential store, and the assignments/homework fetch for the background poller.
//!
//! The backend thread owns this module's state. Access tokens live only in memory; the Microsoft
//! refresh token is persisted through `TokenStore` under its own credential name (see
//! `platform::keyring`). Nothing here logs or prints tokens or the functions key.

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
use crate::platform::keyring::{SessionToken, TokenStore, TokenStoreError};
use crate::real::LoginSink;

/// Refresh the access token this long before it expires.
const ACCESS_TOKEN_REFRESH_SKEW: Duration = Duration::from_secs(60);
/// Overall deadline for a device-code sign-in (the code itself expires in 15 minutes).
const SIGN_IN_DEADLINE: Duration = Duration::from_secs(15 * 60);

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
}

#[derive(Clone)]
pub struct MicrosoftControl {
    inner: Arc<AsyncMutex<MicrosoftState>>,
    auth: Arc<TeamsAuthClient>,
    endpoints: MicrosoftEndpoints,
    token_store: TokenStore,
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
    ) -> Result<Self, MicrosoftSignInError> {
        let auth = TeamsAuthClient::new(endpoints.auth.clone()).map_err(sign_in_error)?;
        let stored_refresh = match token_store.load() {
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
            })),
            auth: Arc::new(auth),
            endpoints,
            token_store,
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
        self.token_store
            .save(&refresh)
            .map_err(|_| MicrosoftSignInError::TokenSave)?;
        let mut state = self.inner.lock().await;
        state.stored_refresh = Some(refresh);
        state.tokens = Some((tokens, Instant::now()));
        Ok(())
    }

    /// Clears both the in-memory tokens and the persisted credential.
    pub async fn sign_out(&self) -> Result<(), TokenStoreError> {
        {
            let mut state = self.inner.lock().await;
            state.tokens = None;
            state.stored_refresh = None;
        }
        self.token_store.delete()
    }

    /// Fetches assignments and homework via [`TeamsSource`], refreshing the Entra access token
    /// (and rotating the stored refresh token) as needed.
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
        let client = TeamsClient::new(
            TeamsClientConfig::build(&self.endpoints.api_base, &self.endpoints.app_origin)
                .map_err(|_| SourceError::Other)?
                .with_school_code(school_code),
            session,
        )
        .map_err(|_| SourceError::Other)?;
        TeamsSource::new(client, student_id)
            .fetch_work(from, to)
            .await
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
    loop {
        match control.auth.poll(&code).await.map_err(sign_in_error)? {
            DeviceCodePoll::Pending { retry_after } => {
                tokio::time::sleep(retry_after).await;
            }
            DeviceCodePoll::Completed(tokens) => {
                control.install_tokens(tokens).await?;
                return Ok(());
            }
        }
    }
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
    use crate::platform::keyring::{TokenNamespace, TokenStore};
    use crate::settings::{Settings, shared};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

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
        let control = MicrosoftControl::new(endpoints(&server), shared(Settings::default()), store)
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
}
