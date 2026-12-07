//! Studica endpoint URLs and DTOs. Everything that names a Studica URL or JSON field lives
//! under this module. Optional or volatile fields use `#[serde(default)]` so minor KMD schema
//! tweaks do not crash deserialization.
//!
//! ## What is mapped
//!
//! Nothing yet: the Studica API is undocumented and waits for the live capture described in
//! `docs/research/STUDICA_API.md`. Once mapped, endpoints land here as one module per resource
//! (e.g. `schedule`, `assignments`, `absence`), each exposing its DTOs and an `endpoint(...)`
//! function returning an [`Endpoint`].
//!
//! The only model defined today is [`test_double`], used by this crate's unit tests to prove
//! the request plumbing works. It compiles under `#[cfg(test)]` only and is **not** a real
//! Studica endpoint.

pub mod endpoint;

#[cfg(test)]
pub(crate) mod test_double;

pub use endpoint::{Endpoint, render_path};
