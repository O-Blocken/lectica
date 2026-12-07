//! Local control endpoints (`/_fake/...`) for approving/rejecting MitID sessions,
//! mutating the schedule, arming STIL bot checks, and expiring tokens.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use crate::state::{AppStage, SharedState};

/// Approves the specified ticket or the most recent pending MitID app session.
pub fn set_app_stage(
    state: &SharedState,
    ticket: Option<&str>,
    stage: AppStage,
) -> Result<(), &'static str> {
    let Ok(mut guard) = state.inner.lock() else {
        return Err("state lock poisoned");
    };
    let ticket_key = ticket
        .map(str::to_owned)
        .or_else(|| guard.latest_ticket.clone())
        .ok_or("no pending MitID app session")?;
    let auth_id = guard
        .ticket_to_authenticator
        .get(&ticket_key)
        .cloned()
        .ok_or("unknown MitID ticket")?;
    let auth = guard
        .authenticators
        .get_mut(&auth_id)
        .ok_or("unknown authenticator session")?;
    auth.stage = stage;
    auth.manual_override = true;
    drop(guard);
    state.poll_notify.notify_waiters();
    Ok(())
}

/// `POST /_fake/approve` (optional `?ticket=...`)
pub async fn approve(
    State(state): State<SharedState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    match set_app_stage(
        &state,
        params.get("ticket").map(String::as_str),
        AppStage::Approved,
    ) {
        Ok(()) => Json(json!({ "status": "approved" })).into_response(),
        Err(msg) => (StatusCode::NOT_FOUND, Json(json!({ "error": msg }))).into_response(),
    }
}

/// `POST /_fake/reject` (optional `?ticket=...&kind=reject|cancel|expire`)
pub async fn reject(
    State(state): State<SharedState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let stage = match params.get("kind").map(String::as_str) {
        Some("cancel") => AppStage::Cancelled,
        Some("expire") => AppStage::Expired,
        _ => AppStage::Rejected,
    };
    match set_app_stage(&state, params.get("ticket").map(String::as_str), stage) {
        Ok(()) => Json(json!({ "status": format!("{stage:?}").to_lowercase() })).into_response(),
        Err(msg) => (StatusCode::NOT_FOUND, Json(json!({ "error": msg }))).into_response(),
    }
}

/// `POST /_fake/mutate?kind=cancel|room|time|add`
pub async fn mutate(
    State(state): State<SharedState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let kind = params.get("kind").map(String::as_str).unwrap_or("");
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    match guard.studica.mutate(kind) {
        Ok(report) => Json(report).into_response(),
        Err(msg) => (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response(),
    }
}

/// `POST /_fake/bot-check` (optional `?enabled=true|false`; toggles if omitted)
pub async fn bot_check(
    State(state): State<SharedState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let next = match params.get("enabled").map(String::as_str) {
        Some("true" | "1") => true,
        Some("false" | "0") => false,
        _ => !guard.bot_check_armed,
    };
    guard.bot_check_armed = next;
    Json(json!({ "botCheckArmed": next })).into_response()
}

/// `POST /_fake/expire-tokens` (expires access tokens; `?refresh=true` also expires refresh tokens)
pub async fn expire_tokens(
    State(state): State<SharedState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let expire_refresh = matches!(
        params.get("refresh").map(String::as_str),
        Some("true" | "1")
    );
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    guard.access_tokens.clear();
    if expire_refresh {
        for record in guard.refresh_tokens.values_mut() {
            record.valid = false;
        }
    }
    let body: Value = json!({
        "accessTokensCleared": true,
        "refreshTokensExpired": expire_refresh,
    });
    Json(body).into_response()
}
