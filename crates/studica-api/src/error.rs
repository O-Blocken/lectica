//! Typed errors for the Studica client.
//!
//! Error values never carry credentials or response contents: sessions, tokens, cookie values
//! and body bytes are absent from both [`Display`](std::fmt::Display) and
//! [`Debug`](std::fmt::Debug). JSON decode failures are summarised by class and position only,
//! because `serde_json` messages can quote the offending (potentially secret) value.

use std::fmt;

use thiserror::Error;

/// Errors returned by the Studica client.
#[derive(Debug, Error)]
pub enum ApiError {
    /// The session is missing or expired, or Studica bounced us to a login page where JSON was
    /// expected (HTTP 401/403, an auth redirect, or an HTML login page).
    /// Callers pause polling and re-authenticate.
    #[error("session expired or not authorised")]
    Unauthorized,
    /// Studica asked us to slow down (HTTP 429).
    #[error("rate limited by Studica")]
    RateLimited {
        /// Seconds to wait, parsed from `Retry-After` (delta-seconds or HTTP-date).
        /// `None` when the header is absent or unparseable.
        retry_after_secs: Option<u64>,
    },
    /// A response no longer matches the models; Studica probably changed its schema.
    #[error("response from {endpoint} no longer matches the expected schema: {source}")]
    SchemaChanged {
        /// Path template of the endpoint (see [`models`](crate::models)), e.g. `"/things/{id}"`.
        endpoint: &'static str,
        /// Redacted decode failure: error class and position only.
        #[source]
        source: DecodeError,
    },
    /// A success response exceeded the client's bounded body buffer.
    #[error("response from {endpoint} exceeded the {limit}-byte limit")]
    ResponseTooLarge {
        /// Path template of the endpoint (see [`models`](crate::models)).
        endpoint: &'static str,
        /// Maximum accepted body size in bytes.
        limit: usize,
    },
    /// Any other non-success HTTP status (including redirects without a `Location` header).
    #[error("Studica returned HTTP {status} for {endpoint}")]
    Http {
        /// Path template of the endpoint (see [`models`](crate::models)).
        endpoint: &'static str,
        /// HTTP status code.
        status: u16,
    },
    /// The request never produced a usable HTTP response (DNS, connect, timeout, redirect loop,
    /// body read failure, ...).
    #[error("network failure calling {endpoint} ({kind})")]
    Network {
        /// Path template of the endpoint, or `"(client build)"` when the underlying HTTP client
        /// could not be constructed.
        endpoint: &'static str,
        /// Coarse failure class; the transport error itself is deliberately not kept.
        kind: NetworkErrorKind,
    },
}

/// Coarse transport failure class.
///
/// The underlying `reqwest::Error` is deliberately not kept: its `Display`/`Debug` include the
/// request URL, which can carry secret query values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkErrorKind {
    /// DNS resolution failed.
    Dns,
    /// Could not connect to the server.
    Connect,
    /// The request or response timed out.
    Timeout,
    /// Redirect handling failed (e.g. a redirect loop).
    Redirect,
    /// Sending the request or reading the response body failed.
    Request,
    /// The request URL could not be built from the base URL and endpoint path.
    Url,
    /// HTTP client or request construction failed (e.g. an invalid header value).
    Build,
    /// Any other transport failure.
    Other,
}

impl fmt::Display for NetworkErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Dns => "dns",
            Self::Connect => "connect",
            Self::Timeout => "timeout",
            Self::Redirect => "redirect",
            Self::Request => "request",
            Self::Url => "url",
            Self::Build => "build",
            Self::Other => "other",
        };
        f.write_str(name)
    }
}

/// A JSON decode failure summarised without its message.
///
/// `serde_json::Error` messages can quote the value that failed to parse (e.g.
/// `invalid type: string "…"`), which may be a secret, so only the error class and the
/// line/column position are kept. There is no `source()` chain either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeError {
    class: &'static str,
    line: usize,
    column: usize,
}

impl DecodeError {
    pub(crate) fn from_json(err: &serde_json::Error) -> Self {
        let class = match err.classify() {
            serde_json::error::Category::Io => "io",
            serde_json::error::Category::Data => "data",
            serde_json::error::Category::Syntax => "syntax",
            serde_json::error::Category::Eof => "eof",
        };
        Self {
            class,
            line: err.line(),
            column: err.column(),
        }
    }

    /// `"io"`, `"data"`, `"syntax"` or `"eof"`.
    pub fn class(&self) -> &'static str {
        self.class
    }

    /// 1-based line of the failure, or 0 when unknown.
    pub fn line(&self) -> usize {
        self.line
    }

    /// 1-based column of the failure, or 0 when unknown.
    pub fn column(&self) -> usize {
        self.column
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} error at line {} column {}",
            self.class, self.line, self.column
        )
    }
}

impl std::error::Error for DecodeError {
    // Deliberately no `source()`: the inner serde error must not become printable again.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_error_redacts_serde_message() {
        let err =
            serde_json::from_str::<u64>("\"SENTINEL-SECRET\"").expect_err("string is not a u64");
        let decoded = DecodeError::from_json(&err);
        assert_eq!(decoded.class(), "data");
        assert!(decoded.line() >= 1);
        assert!(!decoded.to_string().contains("SENTINEL-SECRET"));
        assert!(!format!("{decoded:?}").contains("SENTINEL-SECRET"));
    }

    #[test]
    fn decode_error_keeps_the_failure_position() {
        let err = serde_json::from_str::<serde_json::Value>("{\n  \"a\": x}")
            .expect_err("bare identifier is not JSON");
        let decoded = DecodeError::from_json(&err);
        assert_eq!(decoded.class(), "syntax");
        assert_eq!((decoded.line(), decoded.column()), (2, 8));
        assert_eq!(decoded.to_string(), "syntax error at line 2 column 8");
    }

    #[test]
    fn network_error_kind_displays_name() {
        assert_eq!(NetworkErrorKind::Timeout.to_string(), "timeout");
        assert_eq!(NetworkErrorKind::Other.to_string(), "other");
    }
}
