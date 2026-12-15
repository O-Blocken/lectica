//! Real Studica authentication and schedule-source wiring.
//!
//! The backend thread owns this module's state. Access tokens live only in memory; the refresh
//! token (and optional expiry) is persisted through `TokenStore`. School and student entity IDs
//! are non-secret and live in `settings.toml`.

use crate::app::Session as AppSession;
use crate::backend::{BackendEvent, Wake};
use crate::platform::keyring::{SessionToken, TokenStore, TokenStoreError};
use crate::settings::{self, SharedSettings};
use jiff::civil::Date;
use mitid_auth::flow::{Pending, PollOutcome};
use mitid_auth::transport::{
    HttpRequest, HttpResponse, HttpTransport, ReqwestTransport, TransportError,
};
use mitid_auth::{MitIdError, StudicaLogin};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use studica_api::auth::{AuthError, OAuthClient, OAuthConfig, PkceVerifier, TokenSet};
use studica_api::models::permission::AvailableSchool;
use studica_api::{ApiError, ClientConfig, StudicaClient};
use studica_core::StudicaSource;
use studica_core::cache::Cache;
use studica_core::model::{ScheduleSnapshot, WorkUpdate};
use studica_core::poller::{ScheduleSource, SourceError};
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, mpsc};
use url::Url;

const REDIRECT_URI: &str = "https://app.studica.dk/";
const STUDICA_BASE_URL: &str = "https://app.studica.dk/";
const ACCESS_TOKEN_REFRESH_SKEW: Duration = Duration::from_secs(60);
const LOGIN_OVERALL_DEADLINE: Duration = Duration::from_secs(10 * 60);
/// After MitID the tokens are saved, and the Studica bootstrap that follows is retried on
/// transient failures for about two minutes. A phone cuts the network of an app in the
/// background or behind the lock screen, which is often where Lectica is when the approval
/// arrives; failing then would throw away a completed MitID sign-in.
const PREPARE_RETRY_DELAY: Duration = Duration::from_secs(2);
const PREPARE_RETRIES: u32 = 60;
const SIGNED_OUT_MARKER_CONTENTS: &[u8] = b"signed-out\n";

#[derive(Clone)]
pub struct RealEndpoints {
    oauth: OAuthConfig,
    api_base: Url,
    redirect_uri: Url,
}

impl RealEndpoints {
    pub fn production() -> Result<Self, RealError> {
        let redirect_uri = Url::parse(REDIRECT_URI).map_err(|_| AuthError::Build)?;
        let api_base = Url::parse(STUDICA_BASE_URL).map_err(|_| AuthError::Build)?;
        Ok(Self {
            oauth: OAuthConfig::studica(redirect_uri.clone()),
            api_base,
            redirect_uri,
        })
    }

    #[cfg(test)]
    fn for_test(authorize_url: Url, token_url: Url, api_base: Url) -> Self {
        let redirect_uri = Url::parse(REDIRECT_URI).unwrap();
        Self {
            oauth: OAuthConfig::studica(redirect_uri.clone())
                .with_endpoints(authorize_url, token_url),
            api_base,
            redirect_uri,
        }
    }
}

#[derive(Debug, Error)]
pub enum RealError {
    #[error(transparent)]
    TokenStore(#[from] TokenStoreError),
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error("available schools request failed: {0}")]
    AvailableSchools(ApiError),
    #[error("authorization claims request failed: {0}")]
    AuthorizationClaims(ApiError),
    #[error("student profile request failed: {0}")]
    StudentProfile(ApiError),
    #[error("session identity settings could not be saved: {0}")]
    Settings(#[from] io::Error),
    #[error("the sign-out marker could not be updated: {0}")]
    SignOutMarker(io::Error),
    #[error("the Studica account has no available school")]
    NoSchool,
    #[error("no Studica student schedule could be verified for this account")]
    NoStudent,
    #[error("the selected school is not available for this account")]
    InvalidSchool,
    #[error("Studica did not return a refresh token")]
    MissingRefreshToken,
    #[error("school selection is still required")]
    SchoolSelectionRequired,
}

impl RealError {
    pub fn source_error(&self) -> SourceError {
        match self {
            Self::Auth(AuthError::RefreshTokenExpired) => SourceError::Unauthorized,
            Self::Auth(AuthError::Network) => SourceError::Transient,
            Self::Auth(_) => SourceError::Other,
            Self::Api(error)
            | Self::AvailableSchools(error)
            | Self::AuthorizationClaims(error)
            | Self::StudentProfile(error) => api_source_error(error),
            _ => SourceError::Other,
        }
    }

    pub fn is_session_expired(&self) -> bool {
        self.source_error() == SourceError::Unauthorized
    }

    /// Value-free stage, variant, endpoint and status for live diagnostics.
    pub fn diagnostic(&self) -> String {
        match self {
            Self::TokenStore(error) => {
                format!("step=token persistence; error={}", error.diagnostic())
            }
            Self::Auth(error) => {
                format!(
                    "step=OAuth token exchange; error={}",
                    auth_diagnostic(error)
                )
            }
            Self::Api(error) => {
                format!("step=schedule bootstrap; {}", api_diagnostic(error))
            }
            Self::AvailableSchools(error) => {
                format!("step=available schools; {}", api_diagnostic(error))
            }
            Self::AuthorizationClaims(error) => {
                format!("step=authorization claims; {}", api_diagnostic(error))
            }
            Self::StudentProfile(error) => {
                format!("step=student profile; {}", api_diagnostic(error))
            }
            Self::Settings(_) => "step=settings persistence; error=io".to_owned(),
            Self::SignOutMarker(_) => "step=sign-out marker; error=io".to_owned(),
            Self::NoSchool => "step=available schools; error=no-school".to_owned(),
            Self::NoStudent => "step=student profile; error=no-student".to_owned(),
            Self::InvalidSchool => "step=school selection; error=invalid-school".to_owned(),
            Self::MissingRefreshToken => {
                "step=token persistence; error=missing-refresh-token".to_owned()
            }
            Self::SchoolSelectionRequired => {
                "step=schedule bootstrap; error=school-selection-required".to_owned()
            }
        }
    }
}

fn api_source_error(error: &ApiError) -> SourceError {
    match error {
        ApiError::Unauthorized => SourceError::Unauthorized,
        ApiError::RateLimited { .. } => SourceError::RateLimited,
        ApiError::Network { .. }
        | ApiError::Http {
            status: 500..=599, ..
        } => SourceError::Transient,
        _ => SourceError::Other,
    }
}

fn api_diagnostic(error: &ApiError) -> String {
    match error {
        ApiError::Unauthorized => "error=unauthorized".to_owned(),
        ApiError::RateLimited { .. } => "error=rate-limited".to_owned(),
        ApiError::SchemaChanged { endpoint, .. } => {
            format!("error=schema-changed; endpoint={endpoint}")
        }
        ApiError::ResponseTooLarge { endpoint, .. } => {
            format!("error=response-too-large; endpoint={endpoint}")
        }
        ApiError::Http { endpoint, status } => {
            format!("error=http; status={status}; endpoint={endpoint}")
        }
        ApiError::Network { endpoint, kind } => {
            format!("error=network/{kind}; endpoint={endpoint}")
        }
    }
}

fn auth_diagnostic(error: &AuthError) -> String {
    match error {
        AuthError::RefreshTokenExpired => "refresh-token-expired".to_owned(),
        AuthError::AuthorizationCodeRejected => "authorization-code-rejected".to_owned(),
        AuthError::InvalidVerifier => "invalid-verifier".to_owned(),
        AuthError::Http { status } => format!("http-{status}"),
        AuthError::SchemaChanged => "schema-changed".to_owned(),
        AuthError::ResponseTooLarge => "response-too-large".to_owned(),
        AuthError::Network => "network".to_owned(),
        AuthError::Build => "client-build".to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchoolChoice {
    pub code: String,
    pub name: String,
}

impl From<AvailableSchool> for SchoolChoice {
    fn from(school: AvailableSchool) -> Self {
        Self {
            code: school.school_code,
            name: school.school_name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepare {
    Ready,
    Schools(Vec<SchoolChoice>),
    SignedOut,
}

struct RealState {
    tokens: Option<TokenSet>,
    stored_refresh: Option<SessionToken>,
    source: Option<StudicaSource>,
    pending_schools: Vec<SchoolChoice>,
    /// A school the user picked that no student profile has verified yet; kept transient so a
    /// bad choice cannot pin `settings.toml` and strand the login.
    school_candidate: Option<String>,
    next_error: Option<SourceError>,
}

#[derive(Clone)]
pub struct RealControl {
    inner: Arc<AsyncMutex<RealState>>,
    oauth: Arc<OAuthClient>,
    endpoints: RealEndpoints,
    settings: SharedSettings,
    settings_path: Option<PathBuf>,
    token_store: TokenStore,
    lookup_cache_path: Option<PathBuf>,
    sign_out_marker: Option<PathBuf>,
}

impl RealControl {
    pub fn new(
        endpoints: RealEndpoints,
        settings: SharedSettings,
        settings_path: Option<PathBuf>,
        token_store: TokenStore,
        lookup_cache_path: Option<PathBuf>,
        sign_out_marker: Option<PathBuf>,
    ) -> Result<(Self, AppSession), RealError> {
        let oauth = OAuthClient::new(endpoints.oauth.clone())?;
        let (stored_refresh, startup) = if signed_out_marker_is_set(sign_out_marker.as_deref())? {
            (None, AppSession::SignedOut)
        } else {
            match token_store.load() {
                Ok(None) => (None, AppSession::SignedOut),
                Ok(Some(token)) if token.is_expired() => (Some(token), AppSession::Expired),
                Ok(Some(token)) => (Some(token), AppSession::Active),
                Err(error) => {
                    tracing::warn!(
                        kind = %error.diagnostic(),
                        "stored refresh token could not be read; login is required"
                    );
                    (None, AppSession::Expired)
                }
            }
        };
        let control = Self {
            inner: Arc::new(AsyncMutex::new(RealState {
                tokens: None,
                stored_refresh,
                source: None,
                pending_schools: Vec::new(),
                school_candidate: None,
                next_error: None,
            })),
            oauth: Arc::new(oauth),
            endpoints,
            settings,
            settings_path,
            token_store,
            lookup_cache_path,
            sign_out_marker,
        };
        Ok((control, startup))
    }

    pub async fn install_tokens(&self, tokens: TokenSet) -> Result<(), RealError> {
        let mut state = self.inner.lock().await;
        let stored = session_token(&tokens, None)?;
        clear_signed_out_marker(self.sign_out_marker.as_deref())?;
        self.token_store.save(&stored)?;
        state.stored_refresh = Some(stored);
        state.tokens = Some(tokens);
        state.source = None;
        state.pending_schools.clear();
        state.school_candidate = None;
        state.next_error = None;
        Ok(())
    }

    pub async fn prepare(&self) -> Result<Prepare, RealError> {
        let mut state = self.inner.lock().await;
        state.next_error = None;
        if state.tokens.is_none() && state.stored_refresh.is_none() {
            return Ok(Prepare::SignedOut);
        }
        self.refresh_locked(&mut state, false).await?;
        match self.ensure_source_locked(&mut state).await {
            // The access token can be expired server-side while its local expiry still looks
            // fresh (a suspended laptop's `Instant` pauses with it). Force one refresh and
            // retry once instead of declaring the session expired over a valid refresh token.
            Err(error) if error.is_session_expired() => {
                tracing::debug!("schedule bootstrap was unauthorized; forcing one oauth refresh");
                self.refresh_locked(&mut state, true).await?;
                self.ensure_source_locked(&mut state).await
            }
            result => result,
        }
    }

    pub async fn fail_next(&self, error: SourceError) {
        self.inner.lock().await.next_error = Some(error);
    }

    pub async fn select_school(&self, code: &str) -> Result<(), RealError> {
        let mut state = self.inner.lock().await;
        let selected = state
            .pending_schools
            .iter()
            .find(|school| school.code == code)
            .cloned()
            .ok_or(RealError::InvalidSchool)?;
        // The choice stays transient until a student profile verifies it: persisting it first
        // would pin `settings.toml` to a bad school and empty the picker with no way back.
        state.school_candidate = Some(selected.code);
        state.source = None;
        Ok(())
    }

    pub async fn sign_out(&self) -> Result<(), RealError> {
        // Write the non-secret marker before attempting deletion. If the OS store refuses
        // deletion, the next launch still cannot silently reuse the surviving credential.
        let marker_result = write_signed_out_marker(self.sign_out_marker.as_deref());
        let delete_result = self.token_store.delete();
        {
            let mut state = self.inner.lock().await;
            state.tokens = None;
            state.stored_refresh = None;
            state.source = None;
            state.pending_schools.clear();
            state.school_candidate = None;
            state.next_error = None;
        }
        let settings_result = {
            let mut settings = settings::lock(&self.settings);
            settings.clear_session_identity();
            self.save_settings(&settings)
        };
        marker_result?;
        delete_result?;
        settings_result?;
        Ok(())
    }

    async fn take_next_error(&self) -> Option<SourceError> {
        self.inner.lock().await.next_error.take()
    }

    async fn refresh_locked(&self, state: &mut RealState, force: bool) -> Result<(), RealError> {
        let fresh = state
            .tokens
            .as_ref()
            .is_some_and(|tokens| tokens.expires_at() > Instant::now() + ACCESS_TOKEN_REFRESH_SKEW);
        if fresh && !force {
            return Ok(());
        }
        let previous_expiry = state
            .stored_refresh
            .as_ref()
            .and_then(SessionToken::refresh_expires_at);
        let refresh_token = state.stored_refresh.clone().or_else(|| {
            state
                .tokens
                .as_ref()
                .and_then(TokenSet::refresh_token)
                .map(SessionToken::new)
        });
        let Some(refresh_token) = refresh_token else {
            return Err(RealError::MissingRefreshToken);
        };
        if state
            .stored_refresh
            .as_ref()
            .is_some_and(SessionToken::is_expired)
        {
            self.expire_locked(state);
            return Err(AuthError::RefreshTokenExpired.into());
        }
        tracing::debug!(forced = force, "oauth refresh started");
        let tokens = match self.oauth.refresh(refresh_token.expose_secret()).await {
            Ok(tokens) => tokens,
            Err(AuthError::RefreshTokenExpired) => {
                self.expire_locked(state);
                tracing::debug!(forced = force, status = "expired", "oauth refresh failed");
                return Err(AuthError::RefreshTokenExpired.into());
            }
            Err(error) => {
                tracing::debug!(forced = force, status = "error", "oauth refresh failed");
                return Err(error.into());
            }
        };
        let stored = session_token(&tokens, previous_expiry)?;
        self.token_store.save(&stored)?;
        state.stored_refresh = Some(stored);
        state.tokens = Some(tokens);
        state.source = None;
        tracing::debug!("oauth refresh succeeded; rotated refresh token persisted");
        Ok(())
    }

    fn expire_locked(&self, state: &mut RealState) {
        state.tokens = None;
        state.stored_refresh = None;
        state.source = None;
        state.school_candidate = None;
        if let Err(error) = write_signed_out_marker(self.sign_out_marker.as_deref()) {
            tracing::warn!(%error, "sign-out marker could not be written after session expiry");
        }
        if self.token_store.delete().is_err() {
            tracing::warn!("expired refresh token could not be deleted from the credential store");
        }
    }

    async fn ensure_source_locked(&self, state: &mut RealState) -> Result<Prepare, RealError> {
        let result = self.build_source_locked(state).await;
        if matches!(result, Err(RealError::NoStudent | RealError::InvalidSchool)) {
            // A school without a student profile must not stick: drop the transient candidate
            // so the next prepare rediscovers the schools and reopens the picker.
            state.school_candidate = None;
        }
        result
    }

    async fn build_source_locked(&self, state: &mut RealState) -> Result<Prepare, RealError> {
        if state.source.is_some() {
            return Ok(Prepare::Ready);
        }
        let session = state
            .tokens
            .as_ref()
            .ok_or(AuthError::RefreshTokenExpired)?
            .session();
        let (candidate, cached_school, cached_entity) = {
            let settings = settings::lock(&self.settings);
            (
                state.school_candidate.clone(),
                settings.school_code.clone(),
                settings.student_entity_id.clone(),
            )
        };

        let school = match candidate.clone().or(cached_school) {
            Some(school) => school,
            None => {
                let discovery = StudicaClient::new(
                    ClientConfig::new(self.endpoints.api_base.clone()),
                    session.clone(),
                )?;
                let schools = discovery
                    .available_schools()
                    .await
                    .map_err(RealError::AvailableSchools)?;
                let choices: Vec<SchoolChoice> =
                    schools.into_iter().map(SchoolChoice::from).collect();
                match choices.as_slice() {
                    [] => return Err(RealError::NoSchool),
                    [school] => school.code.clone(),
                    _ => {
                        state.pending_schools = choices.clone();
                        return Ok(Prepare::Schools(choices));
                    }
                }
            }
        };

        let client = StudicaClient::new(
            ClientConfig::new(self.endpoints.api_base.clone()).with_school_code(school.clone()),
            session,
        )?;
        // A fresh school candidate invalidates a previously verified student entity: it was
        // verified against a different school.
        let cached_entity = if candidate.is_some() {
            None
        } else {
            cached_entity
        };
        let entity = match cached_entity {
            Some(entity) => entity,
            None => {
                let claims = client
                    .authorization_claims()
                    .await
                    .map_err(RealError::AuthorizationClaims)?;
                if !claims.school_code.is_empty() && claims.school_code != school {
                    return Err(RealError::NoStudent);
                }
                let mut candidates = Vec::new();
                for role in claims.user_roles {
                    if !role.entity_id.is_empty() && !candidates.contains(&role.entity_id) {
                        candidates.push(role.entity_id);
                    }
                }
                let mut verified = None;
                for candidate in candidates {
                    match client.student_profile_for_student(&candidate).await {
                        Ok(profile)
                            if profile.id == candidate
                                && (profile.school_code.is_empty()
                                    || profile.school_code == school) =>
                        {
                            verified = Some(profile.id);
                            break;
                        }
                        Ok(_) => {}
                        Err(ApiError::Http {
                            status: 400..=499, ..
                        }) => {}
                        Err(error) => return Err(RealError::StudentProfile(error)),
                    }
                }
                verified.ok_or(RealError::NoStudent)?
            }
        };

        {
            let mut settings = settings::lock(&self.settings);
            settings.school_code = Some(school);
            settings.student_entity_id = Some(entity.clone());
            self.save_settings(&settings)?;
        }
        // Verification succeeded: the transient choice becomes the persisted one and the
        // picker has served its purpose.
        state.school_candidate = None;
        state.pending_schools.clear();
        state.source = Some(match self.lookup_cache_path.as_deref() {
            Some(path) => match Cache::open(path) {
                Ok(cache) => StudicaSource::with_cache(client, entity, cache),
                Err(error) => {
                    tracing::warn!(%error, "persisted lookup cache unavailable; using memory");
                    StudicaSource::new(client, entity)
                }
            },
            None => StudicaSource::new(client, entity),
        });
        tracing::debug!("studica school and student schedule identity verified");
        Ok(Prepare::Ready)
    }

    fn save_settings(&self, values: &crate::settings::Settings) -> Result<(), RealError> {
        if let Some(path) = &self.settings_path {
            settings::save(path, values)?;
        }
        Ok(())
    }

    async fn fetch_ready(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
        let state = self.inner.lock().await;
        let source = state.source.as_ref().ok_or(SourceError::Unauthorized)?;
        source.fetch(from, to).await
    }

    async fn force_refresh(&self) -> Result<(), RealError> {
        let mut state = self.inner.lock().await;
        self.refresh_locked(&mut state, true).await?;
        match self.ensure_source_locked(&mut state).await? {
            Prepare::Ready => Ok(()),
            Prepare::Schools(_) => Err(RealError::SchoolSelectionRequired),
            Prepare::SignedOut => Err(AuthError::RefreshTokenExpired.into()),
        }
    }

    #[cfg(test)]
    async fn has_access_token(&self) -> bool {
        self.inner.lock().await.tokens.is_some()
    }
}

pub(crate) fn signed_out_marker_is_set(path: Option<&Path>) -> Result<bool, RealError> {
    let Some(path) = path else {
        return Ok(false);
    };
    match std::fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(RealError::SignOutMarker(error)),
    }
}

pub(crate) fn write_signed_out_marker(path: Option<&Path>) -> Result<(), RealError> {
    let Some(path) = path else {
        return Ok(());
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(RealError::SignOutMarker)?;
    }
    std::fs::write(path, SIGNED_OUT_MARKER_CONTENTS).map_err(RealError::SignOutMarker)
}

pub(crate) fn clear_signed_out_marker(path: Option<&Path>) -> Result<(), RealError> {
    let Some(path) = path else {
        return Ok(());
    };
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RealError::SignOutMarker(error)),
    }
}

fn session_token(
    tokens: &TokenSet,
    fallback_expiry: Option<SystemTime>,
) -> Result<SessionToken, RealError> {
    let refresh = tokens
        .refresh_token()
        .filter(|token| !token.is_empty())
        .ok_or(RealError::MissingRefreshToken)?;
    let expiry = instant_to_system_time(tokens.refresh_token_expires_at()).or(fallback_expiry);
    Ok(SessionToken::with_refresh_expiry(refresh, expiry))
}

fn instant_to_system_time(instant: Option<Instant>) -> Option<SystemTime> {
    instant.map(|deadline| {
        let now = Instant::now();
        let system_now = SystemTime::now();
        if deadline >= now {
            system_now
                .checked_add(deadline.duration_since(now))
                .unwrap_or(system_now)
        } else {
            system_now
                .checked_sub(now.duration_since(deadline))
                .unwrap_or(system_now)
        }
    })
}

#[derive(Clone)]
pub struct RealSource {
    control: RealControl,
    microsoft: Option<crate::microsoft::MicrosoftControl>,
}

impl RealSource {
    /// A source that also syncs assignments/homework through the Microsoft session, when one is
    /// configured.
    pub fn with_microsoft(
        control: RealControl,
        microsoft: Option<crate::microsoft::MicrosoftControl>,
    ) -> Self {
        Self { control, microsoft }
    }

    async fn fetch_snapshot(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
        if let Some(error) = self.control.take_next_error().await {
            return Err(error);
        }
        match self.control.prepare().await {
            Ok(Prepare::Ready) => {}
            Ok(Prepare::SignedOut) => return Err(SourceError::Unauthorized),
            Ok(Prepare::Schools(_)) => return Err(SourceError::Other),
            Err(error) => return Err(error.source_error()),
        }
        let first = self.control.fetch_ready(from, to).await;
        if first != Err(SourceError::Unauthorized) {
            return first;
        }
        tracing::debug!("studica request was unauthorized; forcing one oauth refresh");
        self.control
            .force_refresh()
            .await
            .map_err(|error| error.source_error())?;
        self.control.fetch_ready(from, to).await
    }

    async fn fetch_work_inner(&self, from: Date, to: Date) -> Result<WorkUpdate, SourceError> {
        match &self.microsoft {
            Some(microsoft) => microsoft.fetch_work(from, to).await,
            None => Ok(WorkUpdate::default()),
        }
    }
}

impl ScheduleSource for RealSource {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        self.fetch_snapshot(from, to)
    }

    fn fetch_work(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<WorkUpdate, SourceError>> + Send {
        self.fetch_work_inner(from, to)
    }
}

/// Detailed, UI-independent sign-in failure categories. Display text is deliberately safe
/// to show directly; protocol diagnostics stay in the structured variant for debug logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginError {
    Network,
    Timeout,
    Protocol {
        step: &'static str,
        status: Option<u16>,
        mitid_error_code: Option<String>,
    },
    StateMismatch,
    Authentication,
    TokenPersistence,
    AvailableSchools,
    AuthorizationClaims,
    StudentProfile,
    ScheduleBootstrap,
    Cancelled,
    Rejected,
    Expired,
    BotCheck,
    UnknownUser,
    ParallelSessions,
    NoApp,
}

impl std::fmt::Display for LoginError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Network => {
                "MitID or Studica could not be reached. Check your connection and try again."
            }
            Self::Timeout => "MitID did not respond in time. Check your connection and try again.",
            Self::Protocol { .. } => "MitID rejected the request. Try again.",
            Self::StateMismatch => "Sign-in could not be verified. Try again.",
            Self::Authentication => "Studica could not complete sign-in. Try again.",
            Self::TokenPersistence => {
                "Sign-in succeeded, but the session could not be saved. Check OS credential storage and try again."
            }
            Self::AvailableSchools => {
                "Studica could not list your schools. Check your connection and try again."
            }
            Self::AuthorizationClaims => {
                "Studica could not read your account permissions. Try again."
            }
            Self::StudentProfile => "Studica could not verify your student profile. Try again.",
            Self::ScheduleBootstrap => "Studica could not prepare your schedule. Try again.",
            Self::Cancelled => "Sign-in was cancelled.",
            Self::Rejected => "The request was declined in the MitID app. Try again.",
            Self::Expired => "The MitID request expired. Start a new one and try again.",
            Self::BotCheck => {
                "A security check stopped sign-in. Disable any VPN or proxy and try again."
            }
            Self::UnknownUser => "Check the MitID username spelling and try again.",
            Self::ParallelSessions => "Close the other MitID request in the app, then try again.",
            Self::NoApp => "This account has no MitID app set up, which Lectica needs.",
        };
        formatter.write_str(text)
    }
}

#[derive(Debug, Error)]
pub enum LoginDriveError {
    #[error("login cancelled")]
    Cancelled,
    #[error(transparent)]
    MitId(#[from] MitIdError),
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Real(#[from] RealError),
    #[error("OAuth callback state did not match the request")]
    StateMismatch,
    #[error("MitID rejected the approval")]
    Rejected,
    #[error("MitID approval expired")]
    Expired,
    #[error("login exceeded its overall deadline")]
    Timeout,
}

impl LoginDriveError {
    /// A value-free explanation for every login failure, including post-exchange stages.
    pub fn diagnostic(&self) -> String {
        match self {
            Self::Cancelled => "step=cancel; error=cancelled".to_owned(),
            Self::MitId(error) => mitid_diagnostic(error),
            Self::Auth(error) => {
                format!(
                    "step=OAuth token exchange; error={}",
                    auth_diagnostic(error)
                )
            }
            Self::Real(error) => error.diagnostic(),
            Self::StateMismatch => "step=OAuth state validation; error=state-mismatch".to_owned(),
            Self::Rejected => "step=MitID approval; error=rejected".to_owned(),
            Self::Expired => "step=MitID approval; error=expired".to_owned(),
            Self::Timeout => "step=overall login deadline; error=timeout".to_owned(),
        }
    }
}

fn mitid_diagnostic(error: &MitIdError) -> String {
    match error {
        MitIdError::Transport(error) => {
            let cause = error
                .cause()
                .map_or_else(String::new, |cause| match cause.io {
                    Some(io) => format!("; cause={}/{io:?}", cause.class),
                    None => format!("; cause={}", cause.class),
                });
            format!(
                "step=MitID transport ({}); error={:?}{cause}",
                error.step(),
                error.kind()
            )
        }
        MitIdError::HttpStatus {
            step,
            status,
            error_code,
        } => format!("step={step}; error=http-{status}; mitid_error_code={error_code:?}"),
        MitIdError::Schema { step, .. } => format!("step={step}; error=schema"),
        MitIdError::MissingField { step, field } => {
            format!("step={step}; error=missing-field/{field}")
        }
        MitIdError::RequestSerialization { step, .. } => {
            format!("step={step}; error=request-serialization")
        }
        MitIdError::InvalidEndpoint => {
            "step=MitID endpoint validation; error=invalid-endpoint".to_owned()
        }
        MitIdError::InvalidAuthorizeUrl => {
            "step=OAuth authorize; error=invalid-authorize-url".to_owned()
        }
        MitIdError::InvalidRedirectPrefix => {
            "step=OAuth callback validation; error=invalid-redirect-prefix".to_owned()
        }
        MitIdError::InvalidBootstrap { step } => format!("step={step}; error=invalid-bootstrap"),
        MitIdError::UnexpectedPage { step } => format!("step={step}; error=unexpected-page"),
        MitIdError::HopLimit { step } => format!("step={step}; error=hop-limit"),
        MitIdError::UserCancelled { step } => format!("step={step}; error=cancelled"),
        MitIdError::AuthenticationRejected { step } => format!("step={step}; error=rejected"),
        MitIdError::AuthenticationExpired { step } => format!("step={step}; error=expired"),
        MitIdError::NemLoginFailed { step } => format!("step={step}; error=nemlogin-failed"),
        MitIdError::InvalidPollUrl => {
            "step=MitID poll validation; error=invalid-poll-url".to_owned()
        }
        MitIdError::InvalidState(step) => format!("step={step}; error=invalid-state"),
        MitIdError::AppAuthenticatorUnavailable => {
            "step=app authenticator selection; error=no-app".to_owned()
        }
        MitIdError::ParallelSessions => {
            "step=app authentication; error=parallel-sessions".to_owned()
        }
        MitIdError::IdentityNotFound => {
            "step=user identification; error=identity-not-found".to_owned()
        }
        MitIdError::AuthenticationSessionNotFound => {
            "step=authentication session; error=session-not-found".to_owned()
        }
        MitIdError::AuthenticatorCannotStart(code) => {
            format!("step=authenticator selection; error=cannot-start/{code:?}")
        }
        MitIdError::Protocol { step, error_code } => {
            format!("step={step}; error=protocol; mitid_error_code={error_code:?}")
        }
        MitIdError::BotChallenge => "step=STIL security check; error=bot-challenge".to_owned(),
        MitIdError::ServerProofMismatch => "step=SRP proof; error=server-proof-mismatch".to_owned(),
        MitIdError::Broker(_) => "step=broker bootstrap; error=broker".to_owned(),
        MitIdError::Srp(_) => "step=SRP; error=srp".to_owned(),
        MitIdError::Crypto(_) => "step=MitID crypto; error=crypto".to_owned(),
        MitIdError::Qr(_) => "step=QR challenge; error=qr".to_owned(),
        MitIdError::Url(_) => "step=URL parsing; error=url".to_owned(),
    }
}

pub fn login_error(error: &LoginDriveError) -> LoginError {
    match error {
        LoginDriveError::Cancelled => LoginError::Cancelled,
        LoginDriveError::Rejected => LoginError::Rejected,
        LoginDriveError::Expired => LoginError::Expired,
        LoginDriveError::Timeout => LoginError::Timeout,
        LoginDriveError::StateMismatch => LoginError::StateMismatch,
        LoginDriveError::Real(RealError::TokenStore(_)) => LoginError::TokenPersistence,
        LoginDriveError::Real(RealError::AvailableSchools(_)) => LoginError::AvailableSchools,
        LoginDriveError::Real(RealError::AuthorizationClaims(_)) => LoginError::AuthorizationClaims,
        LoginDriveError::Real(RealError::StudentProfile(_)) => LoginError::StudentProfile,
        LoginDriveError::Real(RealError::Api(_)) => LoginError::ScheduleBootstrap,
        LoginDriveError::Auth(AuthError::Network)
        | LoginDriveError::Real(RealError::Auth(AuthError::Network)) => LoginError::Network,
        LoginDriveError::Auth(_) | LoginDriveError::Real(_) => LoginError::Authentication,
        LoginDriveError::MitId(MitIdError::BotChallenge) => LoginError::BotCheck,
        LoginDriveError::MitId(MitIdError::IdentityNotFound) => LoginError::UnknownUser,
        LoginDriveError::MitId(MitIdError::ParallelSessions) => LoginError::ParallelSessions,
        LoginDriveError::MitId(MitIdError::AppAuthenticatorUnavailable) => LoginError::NoApp,
        LoginDriveError::MitId(
            MitIdError::AuthenticationRejected { .. } | MitIdError::UserCancelled { .. },
        ) => LoginError::Rejected,
        LoginDriveError::MitId(MitIdError::AuthenticationExpired { .. }) => LoginError::Expired,
        LoginDriveError::MitId(MitIdError::Transport(error)) => match error.kind() {
            mitid_auth::transport::TransportErrorKind::Timeout => LoginError::Timeout,
            _ => LoginError::Network,
        },
        LoginDriveError::MitId(MitIdError::HttpStatus {
            step,
            status,
            error_code,
        }) => LoginError::Protocol {
            step,
            status: Some(*status),
            mitid_error_code: error_code.clone(),
        },
        LoginDriveError::MitId(MitIdError::Protocol { step, error_code }) => LoginError::Protocol {
            step,
            status: None,
            mitid_error_code: error_code.clone(),
        },
        LoginDriveError::MitId(_) => LoginError::Protocol {
            step: "processing the MitID response",
            status: None,
            mitid_error_code: None,
        },
    }
}

pub struct LoginSink {
    pub events: mpsc::Sender<BackendEvent>,
    pub wake: Wake,
}

/// Run one complete username-to-Studica-source login. Dropping this future aborts the chain
/// up to the token exchange; once the exchange has completed, cancellation is no longer raced,
/// so a late cancel can never leave the user signed in on disk while the UI shows the login
/// screen again.
pub async fn drive_login<T, F>(
    control: RealControl,
    transport: T,
    random_source: F,
    attempt: u64,
    username: &str,
    cancel: &mut mpsc::Receiver<u64>,
    sink: LoginSink,
) -> Result<Prepare, LoginDriveError>
where
    T: HttpTransport + Send + Sync + 'static,
    F: FnMut(&mut [u8]) + Send + 'static,
{
    let tokens = tokio::select! {
        biased;
        () = wait_for_cancel(cancel, attempt) => return Err(LoginDriveError::Cancelled),
        result = tokio::time::timeout(
            LOGIN_OVERALL_DEADLINE,
            drive_login_inner(
                control.clone(),
                transport,
                random_source,
                attempt,
                username,
                sink,
            ),
        ) => match result {
            Ok(result) => result?,
            Err(_) => return Err(LoginDriveError::Timeout),
        },
    };
    control.install_tokens(tokens).await?;
    tracing::debug!("oauth authorization code exchanged; refresh token persisted");
    // Not raced against cancel: the session is persisted, so a late cancel must not strand it.
    Ok(prepare_with_retry(&control).await?)
}

/// [`RealControl::prepare`], retried while it fails transiently (see [`PREPARE_RETRIES`]).
async fn prepare_with_retry(control: &RealControl) -> Result<Prepare, RealError> {
    let mut retries = 0;
    loop {
        match control.prepare().await {
            Err(error)
                if error.source_error() == SourceError::Transient && retries < PREPARE_RETRIES =>
            {
                retries += 1;
                tracing::debug!(retries, "studica bootstrap failed transiently; retrying");
                tokio::time::sleep(PREPARE_RETRY_DELAY).await;
            }
            result => return result,
        }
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

async fn drive_login_inner<T, F>(
    control: RealControl,
    transport: T,
    random_source: F,
    attempt: u64,
    username: &str,
    sink: LoginSink,
) -> Result<TokenSet, LoginDriveError>
where
    T: HttpTransport + Send + Sync + 'static,
    F: FnMut(&mut [u8]) + Send + 'static,
{
    let LoginSink { events, wake } = sink;
    let oauth = OAuthClient::new(control.endpoints.oauth.clone())?;
    let verifier = PkceVerifier::generate();
    let authorize = oauth.authorize_request(&verifier);
    let transport = DiagnosticTransport { inner: transport };
    let mut login = StudicaLogin::start_with_random_source(
        transport,
        authorize.url().clone(),
        control.endpoints.redirect_uri.clone(),
        random_source,
    )
    .await?;
    // On a phone the MitID app is on this device: report an app-switch channel binding like
    // MitID's web client does there, so the app opened by the app-switch link skips its QR scan.
    #[cfg(target_os = "android")]
    {
        login = login.with_risk_data(mitid_auth::RiskData::app_switch());
    }
    let challenge = login.submit_username(username).await?;
    emit_login(
        &events,
        &wake,
        BackendEvent::LoginPending {
            attempt,
            pending: Pending {
                challenge,
                update_count: 0,
                repoll_after: Duration::ZERO,
                app_switch: login.app_switch().cloned(),
            },
        },
    )
    .await;

    loop {
        match login.poll().await? {
            PollOutcome::Pending(pending) => {
                let delay = pending.repoll_after;
                emit_login(
                    &events,
                    &wake,
                    BackendEvent::LoginPending { attempt, pending },
                )
                .await;
                tokio::time::sleep(delay).await;
            }
            PollOutcome::Approved => break,
            PollOutcome::Rejected => return Err(LoginDriveError::Rejected),
            PollOutcome::Expired => return Err(LoginDriveError::Expired),
        }
    }
    emit_login(&events, &wake, BackendEvent::LoginApproved { attempt }).await;
    // On a phone the approval usually arrives while the MitID app is in front, and Android
    // restricts the network of an app behind it: the requests below then failed or stalled and
    // lost an approved sign-in. MitID keeps the approval, so they wait until Lectica is back in
    // front, which Lectica asks for itself (closing the MitID screen) so the person need not
    // know to press Back. The login's overall deadline still bounds the wait.
    #[cfg(target_os = "android")]
    if !crate::focus::in_front() {
        tracing::info!("MitID approved behind another app; finishing once Lectica is in front");
        crate::android::return_from_mitid_app();
        crate::focus::wait_until_in_front().await;
    }
    let response = login.finish().await?;
    if !constant_time_eq(response.state(), authorize.state()) {
        tracing::warn!("oauth callback state mismatch; authorization code rejected locally");
        return Err(LoginDriveError::StateMismatch);
    }
    tracing::debug!("oauth callback state verified");
    tracing::debug!(hop = "KMD OAuth token exchange", "login hop started");
    let exchange = oauth.exchange_code(response.code(), &verifier).await;
    match &exchange {
        Ok(_) => tracing::debug!(
            hop = "KMD OAuth token exchange",
            status = "success",
            "login hop completed"
        ),
        Err(_) => {
            tracing::debug!(
                hop = "KMD OAuth token exchange",
                status = "error",
                "login hop failed"
            )
        }
    }
    let tokens = exchange?;
    Ok(tokens)
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        difference |= usize::from(a ^ b);
    }
    difference == 0
}

async fn emit_login(events: &mpsc::Sender<BackendEvent>, wake: &Wake, event: BackendEvent) {
    if events.send(event).await.is_ok() {
        wake();
    }
}

struct DiagnosticTransport<T> {
    inner: T,
}

impl<T: HttpTransport + Sync> HttpTransport for DiagnosticTransport<T> {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let step = request.step;
        let method = request.method;
        let host = request
            .url
            .host_str()
            .unwrap_or("(invalid host)")
            .to_owned();
        tracing::debug!(hop = step, ?method, host, "login hop started");
        let result = self.inner.execute(request).await;
        match &result {
            Ok(response) => {
                tracing::debug!(
                    hop = step,
                    host,
                    status = response.status,
                    "login hop completed"
                )
            }
            Err(error) => {
                tracing::debug!(hop = step, host, kind = ?error.kind(), "login hop transport failure")
            }
        }
        result
    }
}

pub fn production_transport() -> Result<ReqwestTransport, MitIdError> {
    Ok(ReqwestTransport::new()?)
}

#[cfg(test)]
mod tests;
