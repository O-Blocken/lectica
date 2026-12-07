//! Test-only model and endpoint used to exercise the client plumbing.
//!
//! This is **not** a Studica endpoint: the whole module is compiled under `#[cfg(test)]` only,
//! so nothing ships as if it were real.

use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::endpoint::{Endpoint, render_path};

/// Path template of the test double (`GET /test-double/{id}`).
pub const PATH_TEMPLATE: &str = "/test-double/{id}";

/// Test-only response model with the defensive shape every real DTO will use:
/// unknown fields ignored, volatile fields defaulted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TestDouble {
    pub id: u64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Test-only typed query parameters.
#[derive(Debug, Clone, Serialize)]
pub struct TestDoubleQuery {
    pub verbose: bool,
}

/// `GET /test-double/{id}?verbose=true`.
pub fn endpoint(id: u64) -> Endpoint<'static, TestDoubleQuery> {
    Endpoint::new(
        "test-double/{id}",
        Method::GET,
        render_path(PATH_TEMPLATE, &[("id", &id.to_string())]),
    )
    .with_query(TestDoubleQuery { verbose: true })
}

/// `GET /test-double/{id}` without query parameters.
pub fn endpoint_no_query(id: u64) -> Endpoint<'static> {
    Endpoint::new(
        "test-double/{id}",
        Method::GET,
        render_path(PATH_TEMPLATE, &[("id", &id.to_string())]),
    )
}
