//! The session-carrying Teams API client (`studicamsteamapi.azurewebsites.net`).
//!
//! Every request carries `Authorization: Bearer …`, the public `x-functions-key`, the selected
//! `schoolcode` and an `Origin` of the Teams web app. The function key is discovered at runtime
//! (never hard-coded) and re-discovered once when the API answers 401/403, because the deployed
//! key rotates with the app bundle. The client never retries beyond that and never logs tokens or
//! the key — only endpoint path templates and status codes.

use std::fmt;
use std::sync::{Arc, RwLock, RwLockWriteGuard};
use std::time::{Duration, SystemTime};

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, ORIGIN, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;
use uuid::Uuid;

use crate::error::NetworkErrorKind;
use crate::models::Endpoint;
use crate::models::teams::TEAMS_API_ORIGIN;
use crate::models::teams::analytics::{AnalyticsRequest, AnalyticsResponse, analytics_endpoint};
use crate::models::teams::assignments::{
    FILE_PART, FILE_PART_BODY, PARAMS_PART, StudentAssignmentsBody, StudentAssignmentsResponse,
    student_assignments_endpoint,
};
use crate::models::teams::classes::{
    ClassFunctionBody, ClassFunctionResponse, StudentOperationBody, StudentOperationResponse,
    class_function_endpoint, student_operation_endpoint,
};
use crate::models::teams::homework::{CalendarsRequest, CalendarsResponse, calendars_endpoint};
use crate::models::teams::topics::{TopicRequest, TopicResponse, topic_endpoint};
use crate::session::Session;
use crate::teams::error::TeamsError;
use crate::teams::function_key::{FunctionKey, discover};

const CORRELATION_ID: &str = "X-Correlation-Id";
const FUNCTIONS_KEY: &str = "x-functions-key";
const SCHOOL_CODE: &str = "schoolcode";
const CLIENT_BUILD: &str = "(teams client build)";
const MAX_JSON_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const FORM_JSON_PART: &str = "application/json";

/// Configuration for [`TeamsClient`].
#[derive(Clone)]
pub struct TeamsClientConfig {
    /// Base URL of the Teams Functions API (paths under `/api/…` resolve against it).
    pub api_base: Url,
    /// Origin of the Teams single-page app (function-key discovery and the `Origin` header).
    pub app_origin: Url,
    /// `User-Agent` header value.
    pub user_agent: String,
    /// TCP connect timeout.
    pub connect_timeout: Duration,
    /// Whole-request timeout, including reading the response body.
    pub request_timeout: Duration,
    school_code: String,
}

impl TeamsClientConfig {
    pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
    pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

    /// The production endpoints, with an empty school code (set it with [`Self::with_school_code`]).
    pub fn production() -> Result<Self, TeamsError> {
        Self::build(TEAMS_API_ORIGIN, crate::models::teams::TEAMS_APP_ORIGIN)
    }

    /// Configuration against explicit origins (offline tests).
    pub fn build(api_base: &str, app_origin: &str) -> Result<Self, TeamsError> {
        Ok(Self {
            api_base: Url::parse(api_base).map_err(|_| build_error())?,
            app_origin: Url::parse(app_origin).map_err(|_| build_error())?,
            user_agent: default_user_agent(),
            connect_timeout: Self::DEFAULT_CONNECT_TIMEOUT,
            request_timeout: Self::DEFAULT_REQUEST_TIMEOUT,
            school_code: String::new(),
        })
    }

    /// Sets the school code sent as `schoolcode` on every request. The MitID side discovers it
    /// during login (`settings.toml`); the Teams API requires it on every call.
    pub fn with_school_code(mut self, school_code: impl Into<String>) -> Self {
        self.school_code = school_code.into();
        self
    }

    /// Replaces the user agent.
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Replaces the connect and whole-request timeouts.
    pub fn with_timeouts(mut self, connect_timeout: Duration, request_timeout: Duration) -> Self {
        self.connect_timeout = connect_timeout;
        self.request_timeout = request_timeout;
        self
    }
}

impl fmt::Debug for TeamsClientConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TeamsClientConfig")
            .field("api_base", &self.api_base)
            .field("app_origin", &self.app_origin)
            .field("user_agent", &self.user_agent)
            .field("connect_timeout", &self.connect_timeout)
            .field("request_timeout", &self.request_timeout)
            .field(
                "school_code",
                &if self.school_code.is_empty() {
                    "none"
                } else {
                    "<redacted>"
                },
            )
            .finish()
    }
}

fn build_error() -> TeamsError {
    TeamsError::Network {
        endpoint: CLIENT_BUILD,
        kind: NetworkErrorKind::Build,
    }
}

fn default_user_agent() -> String {
    format!(
        "Lectica/{} (+{})",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_REPOSITORY")
    )
}

/// Async Teams API client that attaches the current [`Session`] and function key to every request.
///
/// Cheap to clone: every clone shares one `reqwest` connection pool, one session slot and one
/// function-key cache, so a long-lived client can be reused across work syncs and only the
/// credentials have to be swapped with [`TeamsClient::set_session`].
#[derive(Clone)]
pub struct TeamsClient {
    inner: Arc<TeamsClientInner>,
}

/// The state every [`TeamsClient`] clone shares.
struct TeamsClientInner {
    http: reqwest::Client,
    api_base: Url,
    app_origin: Url,
    school_code: String,
    session: RwLock<Session>,
    function_key: RwLock<Option<FunctionKey>>,
}

impl TeamsClient {
    /// Builds a client carrying `session` (an Entra access token as bearer).
    pub fn new(config: TeamsClientConfig, session: Session) -> Result<Self, TeamsError> {
        let http = reqwest::Client::builder()
            .user_agent(config.user_agent)
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(Policy::none())
            .build()
            .map_err(|_| build_error())?;
        Ok(Self {
            inner: Arc::new(TeamsClientInner {
                http,
                api_base: config.api_base,
                app_origin: config.app_origin,
                school_code: config.school_code,
                session: RwLock::new(session),
                function_key: RwLock::new(None),
            }),
        })
    }

    /// Swaps the session credentials (the session-refresh hook after a silent Entra refresh).
    pub fn set_session(&self, session: Session) {
        *self.write_session() = session;
    }

    /// A clone of the current session. Treat it as secret.
    pub fn session(&self) -> Session {
        self.read_session()
    }

    /// `POST /api/StudentOperation`: the class bootstrap for the school year.
    pub async fn student_operation(
        &self,
        body: &StudentOperationBody<'_>,
    ) -> Result<StudentOperationResponse, TeamsError> {
        self.send_json(&student_operation_endpoint(), body).await
    }

    /// `POST /api/ClassFunction`: classes with assignments/homework for a window.
    pub async fn class_function(
        &self,
        body: &ClassFunctionBody<'_>,
    ) -> Result<ClassFunctionResponse, TeamsError> {
        self.send_json(&class_function_endpoint(), body).await
    }

    /// `POST /api/StudentAssignments`: the per-class assignment list (multipart form).
    pub async fn student_assignments(
        &self,
        body: &StudentAssignmentsBody<'_>,
    ) -> Result<StudentAssignmentsResponse, TeamsError> {
        let params = serde_json::to_vec(body).map_err(|_| build_error())?;
        self.send_multipart(&student_assignments_endpoint(), &params)
            .await
    }

    /// `POST /api/CalandersFunction`: the lesson/homework window (JSON body).
    pub async fn calendars(
        &self,
        body: &CalendarsRequest<'_>,
    ) -> Result<CalendarsResponse, TeamsError> {
        self.send_json(&calendars_endpoint(), body).await
    }

    /// `POST /api/Topic`: topic bundles (multipart form).
    pub async fn topics(&self, body: &TopicRequest<'_>) -> Result<TopicResponse, TeamsError> {
        let params = serde_json::to_vec(body).map_err(|_| build_error())?;
        self.send_multipart(&topic_endpoint(), &params).await
    }

    /// `POST /api/StudentStatisticalAnalytics`: grades and absence (JSON body).
    pub async fn student_statistical_analytics(
        &self,
        body: &AnalyticsRequest<'_>,
    ) -> Result<AnalyticsResponse, TeamsError> {
        self.send_json(&analytics_endpoint(), body).await
    }

    async fn send_json<B: Serialize, T: DeserializeOwned>(
        &self,
        endpoint: &Endpoint<'static, ()>,
        body: &B,
    ) -> Result<T, TeamsError> {
        let body = serde_json::to_vec(body).map_err(|_| build_error())?;
        let bytes = self
            .send_with_key(endpoint, |request| {
                request
                    .header(CONTENT_TYPE, FORM_JSON_PART)
                    .body(body.clone())
            })
            .await?;
        decode_body(&bytes, endpoint.name())
    }

    /// Sends `params` as the `params` part of the multipart form the web app uses
    /// (a trailing `file` part with the literal body `null`).
    async fn send_multipart<T: DeserializeOwned>(
        &self,
        endpoint: &Endpoint<'static, ()>,
        params_json: &[u8],
    ) -> Result<T, TeamsError> {
        let boundary = format!("lectica{:016x}", rand::random::<u64>());
        let mut body = Vec::with_capacity(params_json.len() + 256);
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{PARAMS_PART}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(params_json);
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{FILE_PART}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(FILE_PART_BODY.as_bytes());
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        let content_type = format!("multipart/form-data; boundary={boundary}");
        let bytes = self
            .send_with_key(endpoint, |request| {
                request
                    .header(CONTENT_TYPE, content_type.clone())
                    .body(body.clone())
            })
            .await?;
        decode_body(&bytes, endpoint.name())
    }

    /// Sends one request with the current function key; on 401/403 the key is re-discovered once
    /// and the request retried, because the deployed key rotates with the app bundle.
    async fn send_with_key<F>(
        &self,
        endpoint: &Endpoint<'static, ()>,
        decorate: F,
    ) -> Result<Vec<u8>, TeamsError>
    where
        F: Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    {
        let key = self.cached_function_key().await?;
        let first = self.send_once(endpoint, &key, &decorate).await;
        if !matches!(
            first,
            Err(TeamsError::Unauthorized | TeamsError::Http { status: 403, .. })
        ) {
            return first;
        }
        tracing::debug!(
            endpoint = endpoint.name(),
            "teams request unauthorized; re-fetching the function key"
        );
        let key = self.refresh_function_key().await?;
        self.send_once(endpoint, &key, &decorate).await
    }

    async fn send_once<F>(
        &self,
        endpoint: &Endpoint<'static, ()>,
        key: &FunctionKey,
        decorate: &F,
    ) -> Result<Vec<u8>, TeamsError>
    where
        F: Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    {
        let name = endpoint.name();
        let url = self
            .inner
            .api_base
            .join(endpoint.path().trim_start_matches('/'))
            .map_err(|_| TeamsError::Network {
                endpoint: name,
                kind: NetworkErrorKind::Url,
            })?;
        let session = self.read_session();
        let mut request = self
            .inner
            .http
            .post(url)
            .header(CORRELATION_ID, Uuid::new_v4().to_string())
            .header(FUNCTIONS_KEY, key.expose())
            .header(SCHOOL_CODE, &self.inner.school_code)
            // Browsers send the Origin without a path; keep the header exactly like that.
            .header(ORIGIN, self.inner.app_origin.origin().ascii_serialization());
        if let Some(token) = session.bearer() {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = decorate(request)
            .send()
            .await
            .map_err(|err| network_error(&err, name))?;
        tracing::debug!(
            endpoint = name,
            status = response.status().as_u16(),
            "teams response"
        );
        decode_teams_response(response, name).await
    }

    async fn cached_function_key(&self) -> Result<FunctionKey, TeamsError> {
        if let Some(key) = self.read_function_key() {
            return Ok(key);
        }
        self.refresh_function_key().await
    }

    async fn refresh_function_key(&self) -> Result<FunctionKey, TeamsError> {
        let key = discover(&self.inner.http, &self.inner.app_origin).await?;
        *self.write_function_key() = Some(key.clone());
        Ok(key)
    }

    fn read_session(&self) -> Session {
        match self.inner.session.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn write_session(&self) -> RwLockWriteGuard<'_, Session> {
        match self.inner.session.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn read_function_key(&self) -> Option<FunctionKey> {
        match self.inner.function_key.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn write_function_key(&self) -> RwLockWriteGuard<'_, Option<FunctionKey>> {
        match self.inner.function_key.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl fmt::Debug for TeamsClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TeamsClient")
            .field("api_base", &self.inner.api_base)
            .field("app_origin", &self.inner.app_origin)
            .field("session", &self.read_session())
            .field(
                "school_code",
                &if self.inner.school_code.is_empty() {
                    "none"
                } else {
                    "<redacted>"
                },
            )
            .field(
                "function_key",
                &self.read_function_key().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
    }
}

/// Decodes a JSON body into `T`, mapping decode failures to [`TeamsError::SchemaChanged`].
fn decode_body<T: DeserializeOwned>(body: &[u8], endpoint: &'static str) -> Result<T, TeamsError> {
    serde_json::from_slice(body).map_err(|err| TeamsError::SchemaChanged {
        endpoint,
        source: crate::error::DecodeError::from_json(&err),
    })
}

/// Maps a Teams API response to its body or to the matching [`TeamsError`].
async fn decode_teams_response(
    response: reqwest::Response,
    endpoint: &'static str,
) -> Result<Vec<u8>, TeamsError> {
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(TeamsError::Unauthorized);
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(TeamsError::RateLimited {
            retry_after_secs: retry_after_secs(response.headers()),
        });
    }
    if !status.is_success() {
        return Err(TeamsError::Http {
            endpoint,
            status: status.as_u16(),
        });
    }
    crate::client::read_bounded_body(response, endpoint, MAX_JSON_RESPONSE_BYTES)
        .await
        .map_err(TeamsError::from)
}

/// Parses `Retry-After` as delta-seconds or as an HTTP-date relative to now.
fn retry_after_secs(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(secs);
    }
    let when = httpdate::parse_http_date(value).ok()?;
    Some(match when.duration_since(SystemTime::now()) {
        Ok(delta) => delta.as_secs(),
        Err(_) => 0,
    })
}

fn network_error(err: &reqwest::Error, endpoint: &'static str) -> TeamsError {
    let kind = if err.is_timeout() {
        NetworkErrorKind::Timeout
    } else if err.is_dns() {
        NetworkErrorKind::Dns
    } else if err.is_connect() {
        NetworkErrorKind::Connect
    } else if err.is_redirect() {
        NetworkErrorKind::Redirect
    } else if err.is_builder() {
        NetworkErrorKind::Build
    } else if err.is_request() || err.is_body() {
        NetworkErrorKind::Request
    } else {
        NetworkErrorKind::Other
    };
    TeamsError::Network { endpoint, kind }
}
