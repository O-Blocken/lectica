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

/// A JSON HTTP request. `step` is a static diagnostic label, never user data.
#[derive(Clone)]
pub struct HttpRequest {
    pub step: &'static str,
    pub method: HttpMethod,
    pub url: Url,
    pub body: Option<Value>,
}

/// Owned response bytes; no network or response-body data is logged by this crate.
#[derive(Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub final_url: Option<Url>,
}

impl HttpResponse {
    pub fn new(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            body,
            final_url: None,
        }
    }

    pub fn with_final_url(mut self, final_url: Url) -> Self {
        self.final_url = Some(final_url);
        self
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
            .build()
            .map_err(|_| {
                TransportError::new("building the HTTP client", TransportErrorKind::Other)
            })?;
        Ok(Self { client })
    }

    /// Uses an existing client. Enable its cookie store when it also carries
    /// broker cookies; use [`Self::new`] for the default cookie-enabled client.
    pub fn from_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl HttpTransport for ReqwestTransport {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let step = request.step;
        let method = match request.method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Put => reqwest::Method::PUT,
            HttpMethod::Post => reqwest::Method::POST,
        };
        let mut builder = self
            .client
            .request(method, request.url)
            .header(reqwest::header::ACCEPT, "application/json");
        if let Some(body) = request.body {
            builder = builder.json(&body);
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
        })
    }
}
