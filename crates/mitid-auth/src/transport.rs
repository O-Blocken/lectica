//! Async HTTP abstraction and the production reqwest/cookie-store transport.

use serde_json::Value;
use thiserror::Error;
use url::Url;

pub use crate::api::MitIdEndpoints;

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
    Other,
}

/// Redacted transport failure. The underlying reqwest error is intentionally
/// not formatted because it can contain a URL with session identifiers.
#[derive(Debug, Error)]
#[error("HTTP transport failed during {step}: {kind:?}")]
pub struct TransportError {
    step: &'static str,
    kind: TransportErrorKind,
}

impl TransportError {
    pub fn new(step: &'static str, kind: TransportErrorKind) -> Self {
        Self { step, kind }
    }

    pub fn kind(&self) -> TransportErrorKind {
        self.kind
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
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, TransportError> {
        let client = reqwest::Client::builder()
            .cookie_store(true)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| {
                TransportError::new("building the HTTP client", TransportErrorKind::Other)
            })?;
        Ok(Self { client })
    }

    /// Uses an existing client. Enable its cookie store and disable automatic
    /// redirects; use [`Self::new`] for the default cookie-enabled client.
    pub fn from_client(client: reqwest::Client) -> Self {
        Self { client }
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
        } = request;
        let method = match method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Put => reqwest::Method::PUT,
            HttpMethod::Post => reqwest::Method::POST,
        };
        let has_accept = headers
            .iter()
            .any(|header| header.name.eq_ignore_ascii_case("accept"));
        let mut builder = self.client.request(method, url);
        if !has_accept {
            builder = builder.header(reqwest::header::ACCEPT, "application/json");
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
        let response = builder.send().await.map_err(|error| {
            let kind = if error.is_timeout() {
                TransportErrorKind::Timeout
            } else if error.is_connect() {
                TransportErrorKind::Connect
            } else {
                TransportErrorKind::Other
            };
            TransportError::new(step, kind)
        })?;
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
        let body = response.bytes().await.map_err(|error| {
            let kind = if error.is_timeout() {
                TransportErrorKind::Timeout
            } else {
                TransportErrorKind::Other
            };
            TransportError::new(step, kind)
        })?;
        Ok(HttpResponse {
            status,
            body: body.to_vec(),
            final_url,
            headers,
        })
    }
}
