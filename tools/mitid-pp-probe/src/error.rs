//! Typed, redacted errors for the MitID pre-production probe.
//!
//! Error messages never include response bodies, usernames, identity UUIDs,
//! authenticator IDs, PINs, session IDs, cookies, or authorization codes.

use mitid_auth::{MitIdError, broker::BrokerError, transport::TransportError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("refused request to disallowed host or scheme (only {expected} is permitted)")]
    DisallowedOrigin { expected: &'static str },

    #[error("configuration error: {0}")]
    Config(&'static str),

    #[error("HTTP transport failed: {0}")]
    Transport(#[from] TransportError),

    #[error("bootstrap failed during {step}: HTTP {status}")]
    BootstrapHttp { step: &'static str, status: u16 },

    #[error("bootstrap redirect limit exceeded")]
    BootstrapRedirectLimit,

    #[error("bootstrap failed during {step}: invalid or missing {field}")]
    BootstrapSchema {
        step: &'static str,
        field: &'static str,
    },

    #[error("invalid broker aux payload: {0}")]
    Broker(#[from] BrokerError),

    #[error("MitID core client failed: {0}")]
    MitId(#[from] MitIdError),

    #[error("MitID app challenge was rejected")]
    Rejected,

    #[error("MitID app challenge expired")]
    Expired,

    #[error("timed out waiting for MitID app approval")]
    PollTimeout,

    #[error("MitID finalization returned an empty authorization code")]
    EmptyAuthorizationCode,

    #[error("simulator failed during {step}: HTTP {status}")]
    SimulatorHttp { step: &'static str, status: u16 },

    #[error("simulator failed during {step}: invalid or missing {field}")]
    SimulatorSchema {
        step: &'static str,
        field: &'static str,
    },

    #[error("timed out waiting for a pending transaction in the MitID test simulator")]
    SimulatorTimeout,
}
