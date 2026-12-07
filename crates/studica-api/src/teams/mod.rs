//! Microsoft Teams Studica surface: Entra ID device-code sign-in, the public function key and
//! the typed `studicamsteamapi` client.
//!
//! Endpoint URLs and JSON field names live under [`models::teams`](crate::models::teams); this
//! module holds only behaviour. Nothing here logs or persists tokens or the function key.

pub mod auth;
pub mod client;
pub mod error;
pub mod function_key;

pub use auth::{DeviceCode, DeviceCodePoll, MicrosoftTokens, TeamsAuthClient, TeamsAuthConfig};
pub use client::{TeamsClient, TeamsClientConfig};
pub use error::TeamsError;
pub use function_key::FunctionKey;
