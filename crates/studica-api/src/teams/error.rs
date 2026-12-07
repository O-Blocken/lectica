//! Typed errors for the Microsoft/Teams side: device-code sign-in, function-key discovery and
//! the Teams API client.
//!
//! Error values never carry tokens, the function key, OAuth error descriptions or response
//! contents: only categories, endpoint path templates and HTTP statuses appear in either
//! [`Display`](std::fmt::Display) or [`Debug`](std::fmt::Debug).

use thiserror::Error;

use crate::ApiError;
use crate::error::{DecodeError, NetworkErrorKind};

/// Errors returned by the Teams auth flow, function-key discovery and Teams API client.
#[derive(Debug, Error)]
pub enum TeamsError {
    /// The Microsoft session is missing or expired (HTTP 401/403 that a function-key refresh did
    /// not repair, or `invalid_grant` on refresh). Callers pause Teams syncing and re-authenticate.
    #[error("the Microsoft session is unauthorized")]
    Unauthorized,
    /// The device code expired before the user finished signing in.
    #[error("the device code expired before sign-in completed")]
    DeviceCodeExpired,
    /// The user declined the sign-in (`access_denied` / `authorization_declined`).
    #[error("the sign-in was declined")]
    Declined,
    /// Entra ID refused the flow outright (Conditional Access or similar policy), or reported an
    /// unclassifiable AADSTS failure. Only the numeric code category is kept.
    #[error("the sign-in was blocked by a sign-in policy")]
    Blocked,
    /// The refresh token is no longer valid (`invalid_grant`).
    #[error("the refresh token expired")]
    RefreshTokenExpired,
    /// The public function key could not be located in the app bundle.
    #[error("the Teams function key could not be found")]
    FunctionKeyNotFound,
    /// A response no longer matches the models.
    #[error("response from {endpoint} no longer matches the expected schema: {source}")]
    SchemaChanged {
        /// Path template of the endpoint (see [`models`](crate::models)), e.g. `"/api/Topic"`.
        endpoint: &'static str,
        /// Redacted decode failure: error class and position only.
        #[source]
        source: DecodeError,
    },
    /// The service asked us to slow down (HTTP 429).
    #[error("rate limited by the Teams service")]
    RateLimited {
        /// Seconds to wait, parsed from `Retry-After`, when present.
        retry_after_secs: Option<u64>,
    },
    /// A success response exceeded the bounded body buffer.
    #[error("response from {endpoint} exceeded the {limit}-byte limit")]
    ResponseTooLarge {
        /// Path template of the endpoint.
        endpoint: &'static str,
        /// Maximum accepted body size in bytes.
        limit: usize,
    },
    /// Any other non-success HTTP status.
    #[error("the Teams service returned HTTP {status} for {endpoint}")]
    Http {
        /// Path template of the endpoint.
        endpoint: &'static str,
        /// HTTP status code.
        status: u16,
    },
    /// The request never produced a usable HTTP response.
    #[error("network failure calling {endpoint} ({kind})")]
    Network {
        /// Path template of the endpoint.
        endpoint: &'static str,
        /// Coarse failure class; the transport error itself is deliberately not kept.
        kind: NetworkErrorKind,
    },
}

impl From<ApiError> for TeamsError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Unauthorized => Self::Unauthorized,
            ApiError::RateLimited { retry_after_secs } => Self::RateLimited { retry_after_secs },
            ApiError::SchemaChanged { endpoint, source } => {
                Self::SchemaChanged { endpoint, source }
            }
            ApiError::ResponseTooLarge { endpoint, limit } => {
                Self::ResponseTooLarge { endpoint, limit }
            }
            ApiError::Http { endpoint, status } => Self::Http { endpoint, status },
            ApiError::Network { endpoint, kind } => Self::Network { endpoint, kind },
        }
    }
}

impl TeamsError {
    /// Value-free category for diagnostics: no token, key, description or body text.
    pub fn diagnostic(&self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::DeviceCodeExpired => "device-code-expired",
            Self::Declined => "declined",
            Self::Blocked => "blocked",
            Self::RefreshTokenExpired => "refresh-token-expired",
            Self::FunctionKeyNotFound => "function-key-not-found",
            Self::SchemaChanged { .. } => "schema-changed",
            Self::RateLimited { .. } => "rate-limited",
            Self::ResponseTooLarge { .. } => "response-too-large",
            Self::Http { .. } => "http",
            Self::Network { kind, .. } => match kind {
                NetworkErrorKind::Dns => "network/dns",
                NetworkErrorKind::Connect => "network/connect",
                NetworkErrorKind::Timeout => "network/timeout",
                NetworkErrorKind::Redirect => "network/redirect",
                NetworkErrorKind::Request => "network/request",
                NetworkErrorKind::Url => "network/url",
                NetworkErrorKind::Build => "network/build",
                NetworkErrorKind::Other => "network/other",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_are_categories_only() {
        let error = TeamsError::SchemaChanged {
            endpoint: "/api/Topic",
            source: serde_json::from_str::<u64>("\"SENTINEL-SECRET\"")
                .err()
                .map(|err| DecodeError::from_json(&err))
                .expect("string is not a u64"),
        };
        assert_eq!(error.diagnostic(), "schema-changed");
        let rendered = format!("{error}");
        assert!(!rendered.contains("SENTINEL-SECRET"));
    }
}
