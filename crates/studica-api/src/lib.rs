//! Unofficial async client and typed models for the Studica API (`app.studica.dk`).
//!
//! Endpoint URLs and JSON field names live only in [`models`]. The endpoints have not been
//! mapped yet (see `docs/research/STUDICA_API.md`), so this crate provides the request
//! plumbing — [`StudicaClient`], [`ClientConfig`], [`Session`], [`ApiError`] — and no Studica
//! endpoints. Requests never retry: `studica-core`'s poller owns backoff.

pub mod client;
pub mod error;
pub mod models;
pub mod session;

pub use client::{ClientConfig, StudicaClient};
pub use error::{ApiError, DecodeError, NetworkErrorKind};
pub use session::Session;

#[cfg(test)]
mod tests;
