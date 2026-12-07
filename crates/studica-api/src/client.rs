//! The session-carrying Studica HTTP client: [`ClientConfig`], [`StudicaClient`] and the
//! status-to-error mapping.
//!
//! The client never retries (the poller in `studica-core` owns backoff) and never logs
//! credentials, URLs or bodies — only endpoint path templates and status codes.

use std::sync::{RwLock, RwLockWriteGuard};
use std::time::{Duration, SystemTime};

use reqwest::header::{AUTHORIZATION, COOKIE, LOCATION, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;

use crate::error::{ApiError, DecodeError, NetworkErrorKind};
use crate::models::Endpoint;
use crate::session::Session;

/// Endpoint identifier used in errors raised while constructing the HTTP client itself.
const CLIENT_BUILD: &str = "(client build)";

/// Configuration for [`StudicaClient`].
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Base URL of the Studica API, e.g. `https://app.studica.dk/`. Paths of [`Endpoint`]s are
    /// resolved relative to it (a trailing slash is added if missing).
    pub base_url: Url,
    /// `User-Agent` header value.
    pub user_agent: String,
    /// TCP connect timeout.
    pub connect_timeout: Duration,
    /// Whole-request timeout, including reading the response body.
    pub request_timeout: Duration,
}

impl ClientConfig {
    /// Default TCP connect timeout.
    pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
    /// Default whole-request timeout.
    pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

    /// Config with the default user agent (`Lectica/<version> (+repo url)`) and timeouts.
    pub fn new(base_url: Url) -> Self {
        Self {
            base_url,
            user_agent: default_user_agent(),
            connect_timeout: Self::DEFAULT_CONNECT_TIMEOUT,
            request_timeout: Self::DEFAULT_REQUEST_TIMEOUT,
        }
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

/// Async Studica client that attaches the current [`Session`] to every request.
///
/// Cookie sessions commonly bounce to a login page instead of returning 401, so the client
/// also maps auth redirects and HTML login pages to [`ApiError::Unauthorized`]. The client
/// does not follow redirects (redirects would silently carry credentials elsewhere) and does
/// not retry; both policies belong to the caller (`studica-core`'s poller).
#[derive(Debug)]
pub struct StudicaClient {
    http: reqwest::Client,
    base_url: Url,
    session: RwLock<Session>,
}

impl StudicaClient {
    /// Builds a client for `config.base_url` carrying `session`.
    pub fn new(config: ClientConfig, session: Session) -> Result<Self, ApiError> {
        let http = reqwest::Client::builder()
            .user_agent(config.user_agent)
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(Policy::none())
            .build()
            .map_err(|_| ApiError::Network {
                endpoint: CLIENT_BUILD,
                kind: NetworkErrorKind::Build,
            })?;
        let mut base_url = config.base_url;
        if !base_url.path().ends_with('/') {
            base_url
                .path_segments_mut()
                .map_err(|_| ApiError::Network {
                    endpoint: CLIENT_BUILD,
                    kind: NetworkErrorKind::Url,
                })?
                .push("");
        }
        Ok(Self {
            http,
            base_url,
            session: RwLock::new(session),
        })
    }

    /// Swaps the session credentials. This is the session-refresh hook: call it after
    /// re-authenticating, and the next request uses the new session.
    pub fn set_session(&self, session: Session) {
        *self.write_session() = session;
    }

    /// A clone of the current session. Treat it as secret.
    pub fn session(&self) -> Session {
        self.read_session()
    }

    /// Sends `endpoint` and decodes the JSON response body into `T`.
    ///
    /// Status mapping: 401/403 and login bounces -> [`ApiError::Unauthorized`], 429 ->
    /// [`ApiError::RateLimited`], other non-2xx -> [`ApiError::Http`], undecodable JSON ->
    /// [`ApiError::SchemaChanged`], transport failure -> [`ApiError::Network`].
    pub async fn send_json<Q, T>(&self, endpoint: &Endpoint<'_, Q>) -> Result<T, ApiError>
    where
        Q: Serialize,
        T: DeserializeOwned,
    {
        let session = self.read_session();
        let name = endpoint.name();
        let url = self
            .base_url
            .join(endpoint.path().trim_start_matches('/'))
            .map_err(|_| ApiError::Network {
                endpoint: name,
                kind: NetworkErrorKind::Url,
            })?;
        let mut request = self.http.request(endpoint.method().clone(), url);
        if let Some(token) = session.bearer() {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(cookies) = session.cookie_header() {
            request = request.header(COOKIE, cookies);
        }
        if let Some(query) = endpoint.query() {
            request = request.query(query);
        }
        let response = request
            .send()
            .await
            .map_err(|err| network_error(&err, name))?;
        tracing::debug!(
            endpoint = name,
            status = response.status().as_u16(),
            "studica response"
        );
        decode_response(response, name).await
    }

    fn read_session(&self) -> Session {
        match self.session.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn write_session(&self) -> RwLockWriteGuard<'_, Session> {
        match self.session.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn default_user_agent() -> String {
    format!(
        "Lectica/{} (+{})",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_REPOSITORY")
    )
}

/// Maps an HTTP response to `T` or to the matching [`ApiError`].
async fn decode_response<T: DeserializeOwned>(
    response: reqwest::Response,
    endpoint: &'static str,
) -> Result<T, ApiError> {
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(ApiError::Unauthorized);
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ApiError::RateLimited {
            retry_after_secs: retry_after_secs(response.headers()),
        });
    }
    if status.is_redirection() && response.headers().contains_key(LOCATION) {
        // Cookie sessions get bounced to the login page instead of getting a 401.
        return Err(ApiError::Unauthorized);
    }
    if !status.is_success() {
        return Err(ApiError::Http {
            endpoint,
            status: status.as_u16(),
        });
    }
    let body = response
        .bytes()
        .await
        .map_err(|err| network_error(&err, endpoint))?;
    if looks_like_html_document(&body) {
        // A login page where JSON was expected: the session is gone.
        return Err(ApiError::Unauthorized);
    }
    serde_json::from_slice(&body).map_err(|err| ApiError::SchemaChanged {
        endpoint,
        source: DecodeError::from_json(&err),
    })
}

/// Parses `Retry-After` as delta-seconds or as an HTTP-date relative to now.
///
/// An HTTP-date in the past yields `Some(0)`; an absent or unparseable header yields `None`.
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

/// Conservative HTML detection: only counts bodies that *start* like an HTML document.
///
/// A JSON body cannot start with `<`, so there are no false positives on JSON responses, and
/// an HTML-flavoured string inside JSON is never mistaken for a page.
fn looks_like_html_document(body: &[u8]) -> bool {
    let head: Vec<u8> = body
        .iter()
        .skip_while(|byte| byte.is_ascii_whitespace())
        .copied()
        .take(14)
        .map(|byte| byte.to_ascii_lowercase())
        .collect();
    head.starts_with(b"<!doctype html") || head.starts_with(b"<html")
}

/// Classifies a transport failure without keeping the `reqwest::Error`: its `Display` and
/// `Debug` include the request URL, which can carry secret query values.
fn network_error(err: &reqwest::Error, endpoint: &'static str) -> ApiError {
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
    ApiError::Network { endpoint, kind }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_detection_is_conservative() {
        assert!(looks_like_html_document(b"<!DOCTYPE html><html></html>"));
        assert!(looks_like_html_document(b"  \n <html lang=\"da\">"));
        // A body starting with `<html…` can never be JSON, so treating it as a page is safe.
        assert!(looks_like_html_document(b"<htmlish"));
        // Values that merely *mention* HTML inside JSON must not trigger the detection.
        assert!(!looks_like_html_document(b"{\"page\":\"<!doctype html>\"}"));
        assert!(!looks_like_html_document(b"[]"));
        assert!(!looks_like_html_document(b"text only"));
    }

    #[test]
    fn default_user_agent_follows_convention() {
        let agent = default_user_agent();
        assert!(
            agent.starts_with("Lectica/"),
            "unexpected user agent: {agent}"
        );
        assert!(agent.contains("(+https://github.com/O-Blocken/lectica)"));
    }
}
