use thiserror::Error;

/// Errors returned by the Studica client.
#[derive(Debug, Error)]
pub enum ApiError {
    /// The session is missing or expired (HTTP 401). Callers pause polling and re-authenticate.
    #[error("session expired or not authorised")]
    Unauthorized,
    /// Studica asked us to slow down (HTTP 429).
    #[error("rate limited by Studica")]
    RateLimited { retry_after_secs: Option<u64> },
    /// A response no longer matches the models; Studica probably changed its schema.
    #[error("unexpected response shape from {endpoint}: {source}")]
    SchemaChanged {
        endpoint: &'static str,
        #[source]
        source: serde_json::Error,
    },
    /// Any other non-success HTTP status.
    #[error("Studica returned HTTP {status} for {endpoint}")]
    Http { endpoint: &'static str, status: u16 },
}
