//! Pure-HTTP MitID login (SRP-6a + alternating QR codes) and the Unilogin broker handshake.
//!
//! No UI: callers receive QR frames as bit matrices and render them themselves.

mod api;
pub mod broker;
pub mod crypto;
mod error;
pub mod flow;
mod html;
pub mod qr;
pub mod srp;
pub mod studica;
pub mod transport;

#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzzing;

pub use api::{AppSwitchLink, RiskData, RiskDataEntry};
pub use error::{MitIdError, SchemaError};
pub use flow::{AppChallenge, AuthResult, MitIdClient, PollOutcome};
pub use studica::{AuthorizationResponse, StudicaLogin, StudicaLoginState};
pub use transport::ReqwestTransport;
