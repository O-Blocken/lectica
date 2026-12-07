//! Entry points for `cargo-fuzz` targets under `crates/mitid-auth/fuzz/`.
//!
//! Only compiled when the `fuzzing` feature is enabled.

use crate::{api, broker::BrokerParameters, html, studica};

/// Exercises HTML form extraction and inline JS string assignment parsing.
pub fn fuzz_html(input: &str) {
    let forms = html::parse_forms(input);
    for form in &forms {
        let _ = form.hidden_value("SAMLResponse");
        let _ = form.hidden_value("__RequestVerificationToken");
        let _ = form.button_value("selectedIdp", "nemlogin3");
    }
    let _ = html::extract_js_string_assignment(input, "uuid");
    let _ = html::extract_js_string_assignment(input, "challenge");
}

/// Exercises NemLog-in `/login/mitid/initialize` parsing and `BrokerParameters::from_aux`.
pub fn fuzz_broker_aux(data: &[u8]) {
    let _ = studica::parse_initialize(data);
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) {
        let _ = BrokerParameters::from_aux(value);
    }
}

/// Exercises deserialization of every MitID JSON response DTO and error-code extraction.
pub fn fuzz_mitid_dtos(data: &[u8]) {
    let _ = serde_json::from_slice::<api::AuthSessionResponse>(data);
    let _ = serde_json::from_slice::<api::NextResponse>(data);
    let _ = serde_json::from_slice::<api::AppInitResponse>(data);
    let _ = serde_json::from_slice::<api::PollResponse>(data);
    let _ = serde_json::from_slice::<api::SrpInitResponse>(data);
    let _ = serde_json::from_slice::<api::ProveResponse>(data);
    let _ = serde_json::from_slice::<api::FinalizationResponse>(data);
    let _ = serde_json::from_slice::<api::AuxResponse>(data);
    let _ = api::error_code(data);
}
