//! The session-carrying Studica HTTP client: [`ClientConfig`], [`StudicaClient`] and the
//! status-to-error mapping.
//!
//! The client never retries (the poller in `studica-core` owns backoff) and never logs
//! credentials, URLs or bodies — only endpoint path templates and status codes.

use std::fmt;
use std::sync::{RwLock, RwLockWriteGuard};
use std::time::{Duration, SystemTime};

use reqwest::header::{AUTHORIZATION, COOKIE, LOCATION, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;
use uuid::Uuid;

use crate::error::{ApiError, DecodeError, NetworkErrorKind};
use crate::models::Endpoint;
use crate::models::administration::{
    CalendarEvent, CalendarEventsPlanQuery, EmployeeName, EmployeeNamesBody, RoomDesignation,
    SchoolHourEntryTime, SchoolHourEntryTimesBody, calendar_events_plan_endpoint,
    employee_names_endpoint, room_designations_endpoint, school_hour_entry_times_endpoint,
};
use crate::models::exams::{
    PublishedExam, PublishedExamsForRoomQuery, PublishedExamsForStudentQuery,
    published_exams_for_room_endpoint, published_exams_for_student_endpoint,
};
use crate::models::permission::{
    AuthorizationClaims, AvailableSchool, authorization_claims_endpoint, available_schools_endpoint,
};
use crate::models::schedule::{SessionPlan, SessionPlanQuery, session_plan_endpoint};
use crate::models::student::{StudentProfile, student_profile_endpoint};
use crate::session::Session;

const SELECTED_SCHOOL_CODE: &str = "X-Selected-SchoolCode";
const CORRELATION_ID: &str = "X-Correlation-Id";

/// Endpoint identifier used in errors raised while constructing the HTTP client itself.
const CLIENT_BUILD: &str = "(client build)";
const MAX_JSON_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// Configuration for [`StudicaClient`].
#[derive(Clone)]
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
    selected_school_code: Option<String>,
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
            selected_school_code: None,
        }
    }

    /// Replaces the user agent.
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Sets the school code sent as `X-Selected-SchoolCode` on every request.
    pub fn with_school_code(mut self, school_code: impl Into<String>) -> Self {
        self.selected_school_code = Some(school_code.into());
        self
    }

    /// Replaces the connect and whole-request timeouts.
    pub fn with_timeouts(mut self, connect_timeout: Duration, request_timeout: Duration) -> Self {
        self.connect_timeout = connect_timeout;
        self.request_timeout = request_timeout;
        self
    }
}

impl fmt::Debug for ClientConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClientConfig")
            .field("base_url", &self.base_url)
            .field("user_agent", &self.user_agent)
            .field("connect_timeout", &self.connect_timeout)
            .field("request_timeout", &self.request_timeout)
            .field(
                "selected_school_code",
                &self.selected_school_code.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Async Studica client that attaches the current [`Session`] to every request.
///
/// Cookie sessions commonly bounce to a login page instead of returning 401, so the client
/// also maps auth redirects and HTML login pages to [`ApiError::Unauthorized`]. The client
/// does not follow redirects (redirects would silently carry credentials elsewhere) and does
/// not retry; both policies belong to the caller (`studica-core`'s poller).
pub struct StudicaClient {
    http: reqwest::Client,
    base_url: Url,
    session: RwLock<Session>,
    selected_school_code: Option<String>,
}

impl StudicaClient {
    /// Builds a client for `config.base_url` carrying `session`.
    pub fn new(config: ClientConfig, session: Session) -> Result<Self, ApiError> {
        let selected_school_code = config.selected_school_code.clone();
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
            selected_school_code,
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
        self.send_request::<Q, (), T>(endpoint, None).await
    }

    /// Sends `endpoint` with a JSON request body and decodes the JSON response into `T`.
    pub async fn send_json_with_body<Q, B, T>(
        &self,
        endpoint: &Endpoint<'_, Q>,
        body: &B,
    ) -> Result<T, ApiError>
    where
        Q: Serialize,
        B: Serialize,
        T: DeserializeOwned,
    {
        self.send_request(endpoint, Some(body)).await
    }

    async fn send_request<Q, B, T>(
        &self,
        endpoint: &Endpoint<'_, Q>,
        body: Option<&B>,
    ) -> Result<T, ApiError>
    where
        Q: Serialize,
        B: Serialize,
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
        let mut request = self
            .http
            .request(endpoint.method().clone(), url)
            .header(CORRELATION_ID, Uuid::new_v4().to_string());
        if let Some(school_code) = &self.selected_school_code {
            request = request.header(SELECTED_SCHOOL_CODE, school_code);
        }
        if let Some(token) = session.bearer() {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(cookies) = session.cookie_header() {
            request = request.header(COOKIE, cookies);
        }
        if let Some(query) = endpoint.query() {
            request = request.query(query);
        }
        if let Some(body) = body {
            request = request.json(body);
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

    /// Returns schools available to the current access token.
    pub async fn available_schools(&self) -> Result<Vec<AvailableSchool>, ApiError> {
        self.send_json(&available_schools_endpoint()).await
    }

    /// Returns the current user's roles and the entity IDs used by schedule queries.
    pub async fn authorization_claims(&self) -> Result<AuthorizationClaims, ApiError> {
        self.send_json(&authorization_claims_endpoint()).await
    }

    /// Returns the small student-profile subset needed by Lectica.
    pub async fn student_profile_for_student(
        &self,
        student_id: &str,
    ) -> Result<StudentProfile, ApiError> {
        self.send_json(&student_profile_endpoint(student_id)).await
    }

    /// Fetches sessions and their embedded course/programme records for an inclusive date window.
    pub async fn session_plan(&self, query: SessionPlanQuery<'_>) -> Result<SessionPlan, ApiError> {
        self.send_json(&session_plan_endpoint(query)).await
    }

    /// Resolves employee IDs to display initials and names.
    pub async fn employee_names(
        &self,
        employee_ids: &[String],
    ) -> Result<Vec<EmployeeName>, ApiError> {
        let body = EmployeeNamesBody { employee_ids };
        self.send_json_with_body(&employee_names_endpoint(), &body)
            .await
    }

    /// Resolves school-hour entry IDs to local start/end times.
    pub async fn school_hour_entry_times(
        &self,
        school_hour_entry_ids: &[String],
    ) -> Result<Vec<SchoolHourEntryTime>, ApiError> {
        let body = SchoolHourEntryTimesBody {
            school_hour_entry_ids,
        };
        self.send_json_with_body(&school_hour_entry_times_endpoint(), &body)
            .await
    }

    /// Returns room ID to designation mappings for the selected school.
    pub async fn room_designations(&self) -> Result<Vec<RoomDesignation>, ApiError> {
        self.send_json(&room_designations_endpoint()).await
    }

    /// Fetches the school calendar events for an inclusive date window and entity.
    pub async fn calendar_events_plan(
        &self,
        query: CalendarEventsPlanQuery<'_>,
    ) -> Result<Vec<CalendarEvent>, ApiError> {
        self.send_json(&calendar_events_plan_endpoint(query)).await
    }

    /// Fetches the exams published for a student, optionally restricted to a date window.
    pub async fn published_exams_for_student(
        &self,
        query: PublishedExamsForStudentQuery<'_>,
    ) -> Result<Vec<PublishedExam>, ApiError> {
        self.send_json(&published_exams_for_student_endpoint(query))
            .await
    }

    /// Fetches the exams published for a room, optionally restricted to a date window.
    pub async fn published_exams_for_room(
        &self,
        query: PublishedExamsForRoomQuery<'_>,
    ) -> Result<Vec<PublishedExam>, ApiError> {
        self.send_json(&published_exams_for_room_endpoint(query))
            .await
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

impl fmt::Debug for StudicaClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StudicaClient")
            .field("base_url", &self.base_url)
            .field("session", &self.read_session())
            .field(
                "selected_school_code",
                &self.selected_school_code.as_ref().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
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
    let body = read_bounded_body(response, endpoint, MAX_JSON_RESPONSE_BYTES).await?;
    if looks_like_html_document(&body) {
        // A login page where JSON was expected: the session is gone.
        return Err(ApiError::Unauthorized);
    }
    serde_json::from_slice(&body).map_err(|err| ApiError::SchemaChanged {
        endpoint,
        source: DecodeError::from_json(&err),
    })
}

/// Reads a JSON response without trusting `Content-Length` or allocating an unbounded buffer.
pub(crate) async fn read_bounded_body(
    mut response: reqwest::Response,
    endpoint: &'static str,
    limit: usize,
) -> Result<Vec<u8>, ApiError> {
    let declared = response.content_length();
    if declared.is_some_and(|length| length > limit as u64) {
        return Err(ApiError::ResponseTooLarge { endpoint, limit });
    }
    // The declared length is a safe allocation hint once it is known to be within the cap: it
    // removes the geometric regrowth of a body that arrives in many chunks. Without one the
    // buffer starts empty and the streaming cap below still bounds it.
    let mut body = Vec::with_capacity(declared_capacity(declared, limit));
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| network_error(&err, endpoint))?
    {
        if chunk.len() > limit.saturating_sub(body.len()) {
            return Err(ApiError::ResponseTooLarge { endpoint, limit });
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The buffer capacity to reserve for a body whose `Content-Length` is `content_length`.
///
/// Only a length that is known to fit under `limit` is used; anything larger (already rejected by
/// the caller) or absent reserves nothing, so an untrusted header can never drive the allocation
/// past the caller's cap.
fn declared_capacity(content_length: Option<u64>, limit: usize) -> usize {
    match content_length {
        Some(length) => usize::try_from(length).unwrap_or(usize::MAX).min(limit),
        None => 0,
    }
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

    // --- bounded body reads -------------------------------------------------------

    const BOUNDED_LIMIT: usize = 8 * 1024 * 1024;

    #[test]
    fn declared_capacity_is_bounded_by_the_limit() {
        assert_eq!(declared_capacity(None, BOUNDED_LIMIT), 0);
        assert_eq!(declared_capacity(Some(0), BOUNDED_LIMIT), 0);
        assert_eq!(declared_capacity(Some(4_096), BOUNDED_LIMIT), 4_096);
        assert_eq!(
            declared_capacity(Some(BOUNDED_LIMIT as u64), BOUNDED_LIMIT),
            BOUNDED_LIMIT
        );
        // A hostile header can never grow the reservation past the caller's cap.
        assert_eq!(
            declared_capacity(Some(u64::MAX), BOUNDED_LIMIT),
            BOUNDED_LIMIT
        );
    }

    const CRLF: &str = "\r\n";

    /// Serves one HTTP/1.1 response with a chunked body (no `Content-Length`) on a loopback port.
    /// The request headers are consumed before the response starts, so closing the socket cannot
    /// reset an as-yet-unread request on Windows.
    fn serve_chunked(chunks: Vec<Vec<u8>>) -> std::net::SocketAddr {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let address = listener.local_addr().expect("loopback address");
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut request = Vec::with_capacity(1024);
            let mut buffer = [0_u8; 1024];
            let header_end = format!("{CRLF}{CRLF}");
            while !request
                .windows(header_end.len())
                .any(|window| window == header_end.as_bytes())
            {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => return,
                    Ok(read) => {
                        request.extend_from_slice(&buffer[..read]);
                        if request.len() > 16 * 1024 {
                            return;
                        }
                    }
                }
            }

            let head = [
                "HTTP/1.1 200 OK",
                "Content-Type: application/json",
                "Transfer-Encoding: chunked",
                "Connection: close",
                "",
                "",
            ]
            .join(CRLF);
            if stream.write_all(head.as_bytes()).is_err() {
                return;
            }
            for chunk in chunks {
                if write!(stream, "{:x}{}", chunk.len(), CRLF).is_err()
                    || stream.write_all(&chunk).is_err()
                    || stream.write_all(CRLF.as_bytes()).is_err()
                {
                    return;
                }
            }
            if stream
                .write_all(format!("0{CRLF}{CRLF}").as_bytes())
                .is_err()
            {
                return;
            }
            let _ = stream.shutdown(std::net::Shutdown::Write);
        });
        address
    }

    async fn chunked_response(chunks: Vec<Vec<u8>>) -> reqwest::Response {
        let address = serve_chunked(chunks);
        reqwest::Client::new()
            .get(format!("http://{address}/chunked"))
            .send()
            .await
            .expect("chunked response")
    }

    #[tokio::test]
    async fn a_declared_length_is_reserved_instead_of_regrown() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let payload = vec![b' '; 4_096];
        Mock::given(method("GET"))
            .and(path("/declared"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .mount(&server)
            .await;
        let response = reqwest::Client::new()
            .get(format!("{}/declared", server.uri()))
            .send()
            .await
            .expect("response");
        assert_eq!(response.content_length(), Some(payload.len() as u64));

        let body = read_bounded_body(response, "test-double/{id}", BOUNDED_LIMIT)
            .await
            .expect("bounded body");
        assert_eq!(body, payload);
        // A `Vec::new()` buffer would have doubled past the body length; the announced length is
        // reserved once, so the capacity never exceeds it.
        assert!(
            body.capacity() <= payload.len(),
            "capacity {} should not exceed the {} bytes the header announced",
            body.capacity(),
            payload.len()
        );
    }

    #[tokio::test]
    async fn a_declared_length_at_the_limit_is_accepted() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        let payload = vec![b' '; 8];
        Mock::given(method("GET"))
            .and(path("/exact"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .mount(&server)
            .await;
        let response = reqwest::Client::new()
            .get(format!("{}/exact", server.uri()))
            .send()
            .await
            .expect("response");
        let body = read_bounded_body(response, "test-double/{id}", 8)
            .await
            .expect("a body exactly at the limit is accepted");
        assert_eq!(body, payload);
    }

    /// One bounded read of a chunked loopback response, under a deadline so a stalled socket
    /// fails the test instead of hanging the suite.
    async fn bounded_chunked_read(chunks: Vec<Vec<u8>>, limit: usize) -> Result<Vec<u8>, ApiError> {
        tokio::time::timeout(Duration::from_secs(10), async {
            let response = chunked_response(chunks).await;
            read_bounded_body(response, "test-double/{id}", limit).await
        })
        .await
        .expect("the loopback chunked read finishes")
    }

    #[tokio::test]
    async fn a_chunked_body_past_the_limit_is_rejected_while_streaming() {
        // No `Content-Length` at all: only the per-chunk streaming cap can reject this body.
        let error = bounded_chunked_read(vec![vec![b' '; 6], vec![b' '; 6]], 8)
            .await
            .expect_err("chunked body past the cap is rejected");
        assert!(matches!(
            error,
            ApiError::ResponseTooLarge {
                endpoint: "test-double/{id}",
                limit: 8
            }
        ));
    }

    #[tokio::test]
    async fn a_chunked_body_within_the_limit_is_read_whole() {
        let body = bounded_chunked_read(vec![vec![b'a'; 3], vec![b'b'; 5]], 8)
            .await
            .expect("chunked body within the cap");
        assert_eq!(body.as_slice(), b"aaabbbbb");
    }
}
