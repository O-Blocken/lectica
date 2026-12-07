//! Unofficial async client and typed models for the Studica API (`app.studica.dk`).
//!
//! Endpoint URLs and JSON field names live only in [`models`]. The endpoints have not been
//! mapped yet, so this crate currently holds only the error type.

pub mod error;
pub mod models;

pub use error::ApiError;
