//! Async HTTP abstraction and the production reqwest/cookie-store transport.

use serde_json::Value;
use std::time::Duration;
use thiserror::Error;
use url::Url;

pub use crate::api::MitIdEndpoints;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const LONG_POLL_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const JSON_RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const HTML_RESPONSE_LIMIT: usize = 2 * 1024 * 1024;
// The same desktop Chrome-on-Windows shape used by the maintained public Aula client.
// STIL's security check fingerprints non-browser clients, so the login chain must not use
// Studica API's identifying `Lectica/<version>` agent or reqwest's absent-agent default.
const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Put,
    Post,
}

/// One HTTP header. Header values can contain secrets, so requests and responses
/// deliberately have no `Debug` implementation.
#[derive(Clone)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

impl HttpHeader {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// An HTTP request. JSON and form bodies are kept separate so browser form
/// posts never get serialised as JSON. `step` is a static diagnostic label.
#[derive(Clone)]
pub struct HttpRequest {
    pub step: &'static str,
    pub method: HttpMethod,
    pub url: Url,
    pub body: Option<Value>,
    pub form: Option<Vec<(String, String)>>,
    pub headers: Vec<HttpHeader>,
    response_limit: usize,
    request_timeout: Option<Duration>,
}

impl HttpRequest {
    pub fn new(step: &'static str, method: HttpMethod, url: Url) -> Self {
        Self {
            step,
            method,
            url,
            body: None,
            form: None,
            headers: Vec::new(),
            response_limit: JSON_RESPONSE_LIMIT,
            request_timeout: None,
        }
    }

    pub fn with_json(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    pub fn with_form(mut self, fields: Vec<(String, String)>) -> Self {
        self.form = Some(fields);
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push(HttpHeader::new(name, value));
        self
    }

    /// Applies the smaller limit used for broker HTML pages.
    pub(crate) fn with_html_response(mut self) -> Self {
        self.response_limit = HTML_RESPONSE_LIMIT;
        self
    }

    /// MitID holds app polls open until their state changes. The public Aula
    /// reference uses a 60-second read timeout for the same long-poll.
    pub(crate) fn with_long_poll_timeout(mut self) -> Self {
        self.request_timeout = Some(LONG_POLL_REQUEST_TIMEOUT);
        self
    }

    #[cfg(test)]
    fn with_response_limit(mut self, response_limit: usize) -> Self {
        self.response_limit = response_limit;
        self
    }
}

/// Owned response bytes and headers. No network or response data is logged.
#[derive(Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub final_url: Option<Url>,
    pub headers: Vec<HttpHeader>,
}

impl HttpResponse {
    pub fn new(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            body,
            final_url: None,
            headers: Vec::new(),
        }
    }

    pub fn with_final_url(mut self, final_url: Url) -> Self {
        self.final_url = Some(final_url);
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push(HttpHeader::new(name, value));
        self
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map(|header| header.value.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportErrorKind {
    Timeout,
    Connect,
    ResponseTooLarge,
    Other,
}

/// Redacted transport failure. The underlying reqwest error is intentionally
/// not formatted because it can contain a URL with session identifiers.
#[derive(Debug, Error)]
#[error("HTTP transport failed during {step}: {kind:?}")]
pub struct TransportError {
    step: &'static str,
    kind: TransportErrorKind,
    cause: Option<Cause>,
}

/// Why a request failed, without values: the client error's class and the I/O error kind in its
/// source chain, when there is one (a reset or closed connection, say).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause {
    pub class: &'static str,
    pub io: Option<std::io::ErrorKind>,
}

impl Cause {
    fn of(error: &reqwest::Error) -> Self {
        let class = if error.is_timeout() {
            "timeout"
        } else if error.is_connect() {
            "connect"
        } else if error.is_redirect() {
            "redirect"
        } else if error.is_body() {
            "body"
        } else if error.is_decode() {
            "decode"
        } else if error.is_request() {
            "request"
        } else {
            "other"
        };
        let mut source = std::error::Error::source(error);
        let mut io = None;
        while let Some(current) = source {
            if let Some(found) = current.downcast_ref::<std::io::Error>() {
                io = Some(found.kind());
                break;
            }
            source = current.source();
        }
        Self { class, io }
    }
}

impl TransportError {
    pub fn new(step: &'static str, kind: TransportErrorKind) -> Self {
        Self {
            step,
            kind,
            cause: None,
        }
    }

    fn from_reqwest(step: &'static str, kind: TransportErrorKind, error: &reqwest::Error) -> Self {
        Self {
            step,
            kind,
            cause: Some(Cause::of(error)),
        }
    }

    pub fn kind(&self) -> TransportErrorKind {
        self.kind
    }

    /// The request that failed, as a fixed description such as `polling app authentication`.
    pub fn step(&self) -> &'static str {
        self.step
    }

    /// Why it failed, when the HTTP client said.
    pub fn cause(&self) -> Option<Cause> {
        self.cause
    }
}

/// Owned request/response inputs with an associated-future implementation, so
/// mocks need no async-trait dependency or network stack.
pub trait HttpTransport {
    fn execute(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, TransportError>> + Send;
}

/// Production transport. Construct it once for the whole broker + MitID chain
/// so the same cookie jar is shared with the relying-party login.
#[derive(Clone)]
pub struct ReqwestTransport {
    client: reqwest::Client,
    user_agent: String,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, TransportError> {
        let client = reqwest::Client::builder()
            .cookie_store(true)
            .connect_timeout(DEFAULT_CONNECT_TIMEOUT)
            .timeout(DEFAULT_REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| {
                TransportError::new("building the HTTP client", TransportErrorKind::Other)
            })?;
        Ok(Self {
            client,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
        })
    }

    /// Uses an existing client. Enable its cookie store and disable automatic
    /// redirects; use [`Self::new`] for the default cookie-enabled client.
    pub fn from_client(client: reqwest::Client) -> Self {
        Self {
            client,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
        }
    }

    /// Overrides the browser-shaped agent for a simulator or compatible deployment.
    /// A request's explicit `User-Agent` header still takes precedence.
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }
}

impl HttpTransport for ReqwestTransport {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let HttpRequest {
            step,
            method,
            url,
            body,
            form,
            headers,
            response_limit,
            request_timeout,
        } = request;
        let method = match method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Put => reqwest::Method::PUT,
            HttpMethod::Post => reqwest::Method::POST,
        };
        let has_accept = headers
            .iter()
            .any(|header| header.name.eq_ignore_ascii_case("accept"));
        let has_user_agent = headers
            .iter()
            .any(|header| header.name.eq_ignore_ascii_case("user-agent"));
        let mut builder = self.client.request(method, url);
        if !has_accept {
            builder = builder.header(reqwest::header::ACCEPT, "application/json");
        }
        if !has_user_agent {
            builder = builder.header(reqwest::header::USER_AGENT, &self.user_agent);
        }
        for header in headers {
            builder = builder.header(header.name.as_str(), header.value.as_str());
        }
        if let Some(body) = body {
            builder = builder.json(&body);
        }
        if let Some(fields) = form {
            builder = builder.form(&fields);
        }
        if let Some(timeout) = request_timeout {
            builder = builder.timeout(timeout);
        }
        let response = builder.send().await.map_err(|error| {
            let kind = if error.is_timeout() {
                TransportErrorKind::Timeout
            } else if error.is_connect() {
                TransportErrorKind::Connect
            } else {
                TransportErrorKind::Other
            };
            TransportError::from_reqwest(step, kind, &error)
        })?;
        let mut response = response;
        let status = response.status().as_u16();
        let final_url = Some(response.url().clone());
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|value| HttpHeader::new(name.as_str(), value))
            })
            .collect();
        if response
            .content_length()
            .is_some_and(|length| length > response_limit as u64)
        {
            return Err(TransportError::new(
                step,
                TransportErrorKind::ResponseTooLarge,
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            let kind = if error.is_timeout() {
                TransportErrorKind::Timeout
            } else {
                TransportErrorKind::Other
            };
            TransportError::from_reqwest(step, kind, &error)
        })? {
            if chunk.len() > response_limit.saturating_sub(body.len()) {
                return Err(TransportError::new(
                    step,
                    TransportErrorKind::ResponseTooLarge,
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse {
            status,
            body,
            final_url,
            headers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    fn server(
        status_and_headers: impl Into<String>,
        body: &'static [u8],
        delay: Duration,
    ) -> (Url, thread::JoinHandle<()>) {
        let status_and_headers = status_and_headers.into();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            thread::sleep(delay);
            let _ = stream.write_all(status_and_headers.as_bytes());
            let _ = stream.write_all(body);
        });
        (url, handle)
    }

    #[tokio::test]
    async fn a_stalled_loopback_peer_returns_a_typed_timeout() {
        let (url, handle) = server(
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n",
            b"{}",
            Duration::from_millis(200),
        );
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(25))
            .timeout(Duration::from_millis(25))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let transport = ReqwestTransport::from_client(client);
        let error = match transport
            .execute(HttpRequest::new("stalled test", HttpMethod::Get, url))
            .await
        {
            Err(error) => error,
            Ok(_) => panic!("stalled peer unexpectedly returned a response"),
        };
        assert_eq!(error.kind(), TransportErrorKind::Timeout);
        handle.join().unwrap();
    }

    #[tokio::test]
    async fn streamed_bodies_stop_at_the_response_limit() {
        let (url, handle) = server(
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n",
            b"12345",
            Duration::ZERO,
        );
        let transport = ReqwestTransport::from_client(reqwest::Client::new());
        let error = match transport
            .execute(HttpRequest::new("limited test", HttpMethod::Get, url).with_response_limit(4))
            .await
        {
            Err(error) => error,
            Ok(_) => panic!("oversized body unexpectedly succeeded"),
        };
        assert_eq!(error.kind(), TransportErrorKind::ResponseTooLarge);
        handle.join().unwrap();
    }

    #[tokio::test]
    async fn a_streamed_body_exactly_at_the_limit_is_accepted() {
        let (url, handle) = server(
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n",
            b"12345",
            Duration::ZERO,
        );
        let transport = ReqwestTransport::from_client(reqwest::Client::new());
        let response = match transport
            .execute(HttpRequest::new("limited test", HttpMethod::Get, url).with_response_limit(5))
            .await
        {
            Ok(response) => response,
            Err(error) => panic!("body at the limit failed: {:?}", error.kind()),
        };
        assert_eq!(response.body, b"12345");
        handle.join().unwrap();
    }

    /// Sends only headers declaring `length` bytes, so the body is never read
    /// when the declared length already exceeds the request's limit.
    async fn declared_length_too_large(request: HttpRequest, length: usize) -> bool {
        let (url, handle) = server(
            format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"),
            b"",
            Duration::ZERO,
        );
        let mut request = request;
        request.url = url;
        let result = ReqwestTransport::from_client(reqwest::Client::new())
            .execute(request)
            .await;
        handle.join().unwrap();
        matches!(result, Err(error) if error.kind() == TransportErrorKind::ResponseTooLarge)
    }

    #[tokio::test]
    async fn declared_lengths_are_limited_to_8_mib_json_and_2_mib_html() {
        let url = Url::parse("http://127.0.0.1/").unwrap();
        let json = || HttpRequest::new("json", HttpMethod::Get, url.clone());
        let html = || json().with_html_response();
        assert!(!declared_length_too_large(json(), 8 * 1024 * 1024).await);
        assert!(declared_length_too_large(json(), 8 * 1024 * 1024 + 1).await);
        assert!(!declared_length_too_large(html(), 2 * 1024 * 1024).await);
        assert!(declared_length_too_large(html(), 2 * 1024 * 1024 + 1).await);
    }

    fn user_agent_server() -> (Url, thread::JoinHandle<()>, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let captured = Arc::new(Mutex::new(String::new()));
        let request_text = captured.clone();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let count = stream.read(&mut request).unwrap();
            *request_text.lock().unwrap() = String::from_utf8_lossy(&request[..count]).into_owned();
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        });
        (url, handle, captured)
    }

    #[tokio::test]
    async fn desktop_user_agent_is_default_and_configurable() {
        let (url, handle, captured) = user_agent_server();
        ReqwestTransport::new()
            .unwrap()
            .execute(HttpRequest::new("UA default", HttpMethod::Get, url))
            .await
            .unwrap();
        handle.join().unwrap();
        assert!(captured.lock().unwrap().contains(DEFAULT_USER_AGENT));

        let (url, handle, captured) = user_agent_server();
        ReqwestTransport::new()
            .unwrap()
            .with_user_agent("Lectica-Test-Agent")
            .execute(HttpRequest::new("UA override", HttpMethod::Get, url))
            .await
            .unwrap();
        handle.join().unwrap();
        let request = captured.lock().unwrap().to_ascii_lowercase();
        assert!(request.contains("user-agent: lectica-test-agent"));
        assert!(!request.contains(&DEFAULT_USER_AGENT.to_ascii_lowercase()));
    }

    #[tokio::test]
    async fn json_accept_is_default_unless_the_request_sets_one() {
        let (url, handle, captured) = user_agent_server();
        ReqwestTransport::new()
            .unwrap()
            .execute(HttpRequest::new("Accept default", HttpMethod::Get, url))
            .await
            .unwrap();
        handle.join().unwrap();
        let request = captured.lock().unwrap().to_ascii_lowercase();
        assert!(request.contains("accept: application/json"));

        let (url, handle, captured) = user_agent_server();
        ReqwestTransport::new()
            .unwrap()
            .execute(
                HttpRequest::new("Accept override", HttpMethod::Get, url)
                    .with_header("Accept", "text/html"),
            )
            .await
            .unwrap();
        handle.join().unwrap();
        let request = captured.lock().unwrap().to_ascii_lowercase();
        assert!(request.contains("accept: text/html"));
        assert!(!request.contains("application/json"));
    }

    #[test]
    fn long_polls_get_the_longer_request_timeout() {
        let url = Url::parse("http://127.0.0.1/").unwrap();
        let poll = HttpRequest::new("poll", HttpMethod::Post, url).with_long_poll_timeout();
        assert_eq!(poll.request_timeout, Some(LONG_POLL_REQUEST_TIMEOUT));
    }
}
