//! Studica Teams (Microsoft Teams app) endpoint URLs and DTOs.
//!
//! Everything that names a `studicamsteamapp` / `studicamsteamapi` / Entra ID URL, form field or
//! JSON field lives under this module. The shapes come from sanitized captures of the web app
//! (see `docs/research/STUDICA_API.md`); optional or volatile fields use `#[serde(default)]` (and
//! [`null_default`](super::null_default) / [`string_or_number`](super::string_or_number)) so minor
//! backend schema tweaks do not crash deserialization. Unknown fields are ignored.
//!
//! The wire mixes PascalCase, camelCase and lower-case field names per endpoint; every field
//! carries the exact `rename` observed on the wire.

pub mod analytics;
pub mod assignments;
pub mod auth;
pub mod classes;
pub mod common;
pub mod function_key;
pub mod homework;
pub mod topics;

/// Origin of the Teams single-page app that hosts the public function key.
pub const TEAMS_APP_ORIGIN: &str = "https://studicamsteamapp.azurewebsites.net";
/// Origin of the Azure Functions API the app calls.
pub const TEAMS_API_ORIGIN: &str = "https://studicamsteamapi.azurewebsites.net";
