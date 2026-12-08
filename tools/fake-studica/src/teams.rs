//! Fake Entra device-code flow and Studica Teams web/API hosts.

use std::collections::HashMap;

use axum::{
    Form, Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use crate::state::{MicrosoftDeviceCodeRecord, MicrosoftDeviceStatus, SharedState, random_token};

const SCHOOL_CODE: &str = "<school-code>";
const OLD_FUNCTION_KEY: &str = "fake-teams-function-key-0123456789abcdef";
const NEW_FUNCTION_KEY: &str = "fake-teams-function-key-fedcba9876543210";

/// `POST /{tenant}/oauth2/v2.0/devicecode`.
pub async fn device_code(
    Path(_tenant): Path<String>,
    State(state): State<SharedState>,
    Form(_form): Form<HashMap<String, String>>,
) -> Response {
    let device_code = random_token("device");
    let user_code = format!("{}-{}", &device_code[7..11], &device_code[11..15]).to_uppercase();
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    guard.microsoft_device_codes.insert(
        device_code.clone(),
        MicrosoftDeviceCodeRecord {
            status: MicrosoftDeviceStatus::Pending,
            token_polls: 0,
        },
    );
    guard.latest_microsoft_device_code = Some(device_code.clone());
    Json(json!({
        "device_code": device_code,
        "user_code": user_code,
        "verification_uri": "https://microsoft.com/devicelogin",
        "expires_in": 900,
        "interval": 1,
        "message": "Use the code to sign in to the local fake service."
    }))
    .into_response()
}

/// `POST /{tenant}/oauth2/v2.0/token` for device-code and refresh grants.
pub async fn token(
    Path(_tenant): Path<String>,
    State(state): State<SharedState>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    match form.get("grant_type").map(String::as_str) {
        Some("urn:ietf:params:oauth:grant-type:device_code") => device_token(&state, &form),
        Some("refresh_token") => refresh_token(&state, &form),
        _ => oauth_error(StatusCode::BAD_REQUEST, "unsupported_grant_type"),
    }
}

fn device_token(state: &SharedState, form: &HashMap<String, String>) -> Response {
    let Some(code) = form.get("device_code") else {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_request");
    };
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(record) = guard.microsoft_device_codes.get_mut(code) else {
        return oauth_error(StatusCode::BAD_REQUEST, "expired_token");
    };
    record.token_polls += 1;
    let status = record.status;
    let poll_count = record.token_polls;
    match status {
        MicrosoftDeviceStatus::Declined => oauth_error(StatusCode::BAD_REQUEST, "authorization_declined"),
        MicrosoftDeviceStatus::Blocked => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "invalid_request",
                "error_description": "AADSTS53003: Access has been blocked by Conditional Access policies.",
                "error_codes": [53003]
            })),
        )
            .into_response(),
        MicrosoftDeviceStatus::Expired => oauth_error(StatusCode::BAD_REQUEST, "expired_token"),
        MicrosoftDeviceStatus::Pending if poll_count == 1 => {
            oauth_error(StatusCode::BAD_REQUEST, "authorization_pending")
        }
        MicrosoftDeviceStatus::Pending if poll_count == 2 => {
            oauth_error(StatusCode::BAD_REQUEST, "slow_down")
        }
        MicrosoftDeviceStatus::Pending => oauth_error(StatusCode::BAD_REQUEST, "authorization_pending"),
        MicrosoftDeviceStatus::Approved => issue_tokens(&mut guard),
    }
}

fn refresh_token(state: &SharedState, form: &HashMap<String, String>) -> Response {
    let Some(refresh) = form.get("refresh_token") else {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant");
    };
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    match guard.microsoft_refresh_tokens.remove(refresh) {
        Some(true) => issue_tokens(&mut guard),
        _ => oauth_error(StatusCode::BAD_REQUEST, "invalid_grant"),
    }
}

fn issue_tokens(state: &mut crate::state::FakeState) -> Response {
    let access_token = random_token("ms-access");
    let refresh_token = random_token("ms-refresh");
    state.microsoft_access_tokens.insert(access_token.clone());
    state
        .microsoft_refresh_tokens
        .insert(refresh_token.clone(), true);
    Json(json!({
        "token_type": "Bearer",
        "expires_in": 3600,
        "access_token": access_token,
        "refresh_token": refresh_token,
        "scope": "offline_access"
    }))
    .into_response()
}

fn oauth_error(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({ "error": error }))).into_response()
}

/// `GET /index.html`; its script attributes intentionally remain unquoted.
pub async fn app_index() -> &'static str {
    "<!doctype html><html><head><script defer=defer src=main.fake123.bundle.js></script></head><body></body></html>"
}

/// `GET /main.*.bundle.js`; includes the same CopyTopic constant pattern the client scrapes.
pub async fn app_bundle(State(state): State<SharedState>) -> Response {
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    format!(
        "(()=>{{const a=\"{}\",l=\"fake-copytopic-key-0123456789abcdef\",s=250,d=Z(\"CopyTopic\");}})();",
        guard.teams_function_key
    )
    .into_response()
}

/// `POST /api/{function_name}`; fixture responses are only available with all expected headers.
pub async fn api(
    Path(function_name): Path<String>,
    State(state): State<SharedState>,
    headers: HeaderMap,
    _body: Bytes,
) -> Response {
    let bearer = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if bearer.is_none_or(|token| !guard.microsoft_access_tokens.contains(token)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let key = headers
        .get("x-functions-key")
        .and_then(|value| value.to_str().ok());
    if key != Some(guard.teams_function_key.as_str()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if headers
        .get("schoolcode")
        .and_then(|value| value.to_str().ok())
        != Some(SCHOOL_CODE)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let body = match function_name.as_str() {
        "StudentOperation" => include_str!("../../../fixtures/teams-student-operation.json"),
        "StudentAssignments" => include_str!("../../../fixtures/teams-student-assignments.json"),
        "CalandersFunction" => include_str!("../../../fixtures/teams-calendars.json"),
        "Topic" => include_str!("../../../fixtures/teams-topics.json"),
        "StudentStatisticalAnalytics" => include_str!("../../../fixtures/teams-statistics.json"),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match serde_json::from_str::<Value>(body) {
        Ok(value) => Json(value).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `POST /_fake/microsoft/{action}` control endpoint.
pub async fn control(Path(action): Path<String>, State(state): State<SharedState>) -> Response {
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    match action.as_str() {
        "approve" | "decline" | "block" | "expire" => {
            let Some(device_code) = guard.latest_microsoft_device_code.clone() else {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": "no pending device code" })),
                )
                    .into_response();
            };
            let status = match action.as_str() {
                "approve" => MicrosoftDeviceStatus::Approved,
                "decline" => MicrosoftDeviceStatus::Declined,
                "block" => MicrosoftDeviceStatus::Blocked,
                _ => MicrosoftDeviceStatus::Expired,
            };
            if let Some(record) = guard.microsoft_device_codes.get_mut(&device_code) {
                record.status = status;
            }
            Json(json!({ "status": action })).into_response()
        }
        "rotate-key" => {
            guard.teams_function_key = if guard.teams_function_key == OLD_FUNCTION_KEY {
                NEW_FUNCTION_KEY.to_owned()
            } else {
                OLD_FUNCTION_KEY.to_owned()
            };
            Json(json!({ "status": "rotated" })).into_response()
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "unknown control" })),
        )
            .into_response(),
    }
}
