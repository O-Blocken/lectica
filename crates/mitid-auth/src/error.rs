use thiserror::Error;

use crate::{
    broker::BrokerError, crypto::CryptoError, qr::QrError, srp::SrpError, transport::TransportError,
};

/// Errors from the MitID protocol core. Response bodies, credentials, cookies,
/// session identifiers, and authorization codes are never included in messages.
#[derive(Debug, Error)]
pub enum MitIdError {
    #[error(transparent)]
    Transport(#[from] TransportError),
    #[error("MitID returned HTTP {status} during {step}; error code: {error_code:?}")]
    HttpStatus {
        step: &'static str,
        status: u16,
        error_code: Option<String>,
    },
    #[error("MitID returned an invalid JSON response during {step}")]
    Schema {
        step: &'static str,
        #[source]
        source: serde_json::Error,
    },
    #[error("MitID omitted {field} during {step}")]
    MissingField {
        step: &'static str,
        field: &'static str,
    },
    #[error("a request could not be serialised during {step}")]
    RequestSerialization {
        step: &'static str,
        #[source]
        source: serde_json::Error,
    },
    #[error("the configured MitID endpoint is invalid")]
    InvalidEndpoint,
    #[error("the KMD authorize URL is invalid for the Studica MitID route")]
    InvalidAuthorizeUrl,
    #[error("the expected Studica redirect prefix is invalid")]
    InvalidRedirectPrefix,
    #[error("NemLog-in returned an invalid bootstrap response during {step}")]
    InvalidBootstrap { step: &'static str },
    #[error("the login reached an unexpected page during {step}")]
    UnexpectedPage { step: &'static str },
    #[error("too many redirects or form hops during {step}")]
    HopLimit { step: &'static str },
    #[error("the user cancelled during {step}")]
    UserCancelled { step: &'static str },
    #[error("MitID rejected the app approval during {step}")]
    AuthenticationRejected { step: &'static str },
    #[error("the MitID app challenge expired during {step}")]
    AuthenticationExpired { step: &'static str },
    #[error("NemLog-in reported an error during {step}")]
    NemLoginFailed { step: &'static str },
    #[error("MitID returned an invalid or insecure poll URL")]
    InvalidPollUrl,
    #[error("the operation is invalid in the current login state: {0}")]
    InvalidState(&'static str),
    #[error("the account does not offer a supported MitID app authenticator")]
    AppAuthenticatorUnavailable,
    #[error("MitID reported a parallel app login session")]
    ParallelSessions,
    #[error("MitID did not recognise the user ID")]
    IdentityNotFound,
    #[error("the MitID authentication session was not found")]
    AuthenticationSessionNotFound,
    #[error("MitID could not start the requested authenticator; error code: {0:?}")]
    AuthenticatorCannotStart(Option<String>),
    #[error("MitID rejected the protocol step {step}; error code: {error_code:?}")]
    Protocol {
        step: &'static str,
        error_code: Option<String>,
    },
    #[error("the STIL security check requires an interactive bot challenge")]
    BotChallenge,
    #[error("the MitID server proof did not match the SRP session")]
    ServerProofMismatch,
    #[error(transparent)]
    Broker(#[from] BrokerError),
    #[error(transparent)]
    Srp(#[from] SrpError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Qr(#[from] QrError),
    #[error("a URL could not be parsed")]
    Url(#[from] url::ParseError),
}
