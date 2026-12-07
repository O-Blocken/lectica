//! Pure-HTTP MitID login (SRP-6a + alternating QR codes) and the Unilogin broker handshake.
//!
//! No UI: callers receive QR frames as bit matrices and render them themselves.

mod api;
pub mod broker;
pub mod crypto;
mod error;
pub mod flow;
pub mod qr;
pub mod srp;
pub mod transport;

pub use error::MitIdError;
pub use flow::{AppChallenge, AuthResult, MitIdClient, PollOutcome};
pub use transport::ReqwestTransport;
