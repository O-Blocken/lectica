//! Unofficial async client and typed models for the Studica API (`app.studica.dk`).
//!
//! Endpoint URLs and JSON field names live only in [`models`]. The crate includes KMD OAuth2
//! authorization-code + PKCE authentication, bearer sessions, permission/profile calls, and the
//! SessionPlan plus lookup calls needed to build a schedule, plus the Microsoft Teams Studica
//! surface ([`teams`]: Entra ID device-code sign-in and the typed Teams API client). Requests
//! never retry: `studica-core`'s poller owns backoff.

pub mod auth;
pub mod client;
pub mod error;
pub mod models;
pub mod session;
pub mod teams;

pub use client::{ClientConfig, StudicaClient};
pub use error::{ApiError, DecodeError, NetworkErrorKind};
pub use session::Session;

#[cfg(test)]
mod tests;
