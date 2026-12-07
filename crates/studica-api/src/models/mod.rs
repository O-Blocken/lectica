//! Studica endpoint URLs and DTOs. Everything that names a Studica URL or JSON field lives
//! under this module. Optional or volatile fields use `#[serde(default)]` so minor KMD schema
//! tweaks do not crash deserialization.
//!
//! Mapped resources are KMD OAuth (`auth`), permissions/schools (`permission`), student profiles
//! (`student`), SessionPlan (`schedule`) and school-administration lookups (`administration`).
//! `test_double` exists only under `cfg(test)` and is not a real Studica endpoint.

pub mod administration;
pub mod auth;
pub mod endpoint;
pub mod permission;
pub mod schedule;
pub mod student;
pub(crate) mod temporal;

#[cfg(test)]
pub(crate) mod test_double;

pub use endpoint::{Endpoint, render_path};

pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(<Option<T> as serde::Deserialize<'de>>::deserialize(deserializer)?.unwrap_or_default())
}
