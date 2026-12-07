//! MitID core-client-backend, code-app-auth, and code-app-state-notifier endpoints
//! (hops 11 and 13–21 of the Studica MitID login chain).

use std::time::{Duration, Instant};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose};
use mitid_auth::crypto::FlowValues;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    srp::ServerSrpSession,
    state::{AppStage, AuthenticatorSession, RequestOrigin, SharedState, random_hex, random_token},
};

const LONG_POLL_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityRequest {
    pub identity_claim: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextRequest {
    #[serde(default)]
    pub combination_id: String,
}

#[derive(Deserialize)]
pub struct InitAuthRequest {
    #[serde(default)]
    pub riskdata: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollRequest {
    pub ticket: String,
    #[serde(default)]
    pub update_count: u64,
}

#[derive(Deserialize)]
pub struct ValueWrapper {
    pub value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SrpInitRequest {
    pub random_a: ValueWrapper,
    #[serde(default)]
    pub riskdata: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProveRequest {
    pub m1: ValueWrapper,
    /// Real MitID and the reference clients wrap `flowValueProof` in `{"value": "..."}`.
    pub flow_value_proof: ValueWrapper,
    #[serde(default)]
    pub riskdata: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyRequest {
    pub enc_auth: String,
    #[serde(default)]
    pub front_end_processing_time: u64,
    #[serde(default)]
    pub riskdata: Vec<Value>,
}

fn mitid_error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "errorCode": code }))).into_response()
}

/// Hop 11: `GET /mitid-core-client-backend/v1/authentication-sessions/{auth_session_id}`
pub async fn get_session(
    State(state): State<SharedState>,
    Path(auth_session_id): Path<String>,
) -> Response {
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(session) = guard.mitid_sessions.get(&auth_session_id) else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    Json(json!({
        "brokerSecurityContext": session.broker_security_context,
        "serviceProviderName": session.service_provider_name,
        "referenceTextHeader": session.reference_text_header,
        "referenceTextBody": session.reference_text_body,
        "userIdentificationStep": true,
    }))
    .into_response()
}

/// Hop 13: `PUT /mitid-core-client-backend/v1/authentication-sessions/{auth_session_id}`
pub async fn identify_user(
    State(state): State<SharedState>,
    Path(auth_session_id): Path<String>,
    Json(req): Json<IdentityRequest>,
) -> Response {
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(session) = guard.mitid_sessions.get_mut(&auth_session_id) else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    let trimmed = req.identity_claim.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unknown") {
        return mitid_error(StatusCode::BAD_REQUEST, "control.identity_not_found");
    }
    session.identified = true;
    StatusCode::OK.into_response()
}

/// Hop 14 and Hop 20: `POST /mitid-core-client-backend/v2/authentication-sessions/{auth_session_id}/next`
pub async fn next_step(
    State(state): State<SharedState>,
    Path(auth_session_id): Path<String>,
    Json(req): Json<NextRequest>,
) -> Response {
    let _ = &req.combination_id;
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(session) = guard.mitid_sessions.get(&auth_session_id).cloned() else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    if !session.identified {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "control.authenticator_cannot_be_started",
        );
    }

    // Check whether an authenticator session already completed verification (Hop 20).
    let already_verified = session
        .authenticator_session_id
        .as_ref()
        .and_then(|id| guard.authenticators.get(id))
        .is_some_and(|auth| auth.verified);

    if already_verified {
        let finalization_id = session
            .finalization_session_id
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        if let Some(sess) = guard.mitid_sessions.get_mut(&auth_session_id) {
            sess.finalization_session_id = Some(finalization_id.clone());
        }
        guard
            .finalization_to_session
            .insert(finalization_id.clone(), auth_session_id);
        return Json(json!({
            "combinations": [{
                "combinationItems": [{"name": "MitID app"}],
                "id": "L2"
            }],
            "defaultCombinationId": "L2",
            "errors": null,
            "flowCancelled": false,
            "nextAuthenticator": null,
            "nextSessionId": finalization_id,
            "selectCombination": false,
            "terms": null,
        }))
        .into_response();
    }

    // Hop 14: start APP authenticator session.
    let authenticator_session_id = Uuid::new_v4().to_string();
    let flow_key = random_token("flowkey");
    let eafe_hash = random_hex(32);
    let mut raw_response = [0u8; 32];
    rand::fill(&mut raw_response);
    let mut raw_signature = [0u8; 64];
    rand::fill(&mut raw_signature);
    let response_b64 = general_purpose::STANDARD.encode(raw_response);
    let response_signature_b64 = general_purpose::STANDARD.encode(raw_signature);

    guard.authenticators.insert(
        authenticator_session_id.clone(),
        AuthenticatorSession {
            authenticator_session_id: authenticator_session_id.clone(),
            auth_session_id: auth_session_id.clone(),
            flow_key: flow_key.clone(),
            eafe_hash: eafe_hash.clone(),
            ticket: None,
            channel_binding_value: None,
            response_b64,
            response_signature_b64,
            init_auth_at: None,
            stage: AppStage::Tqr,
            manual_override: false,
            srp: None,
            srp_proven: false,
            verified: false,
        },
    );
    if let Some(sess) = guard.mitid_sessions.get_mut(&auth_session_id) {
        sess.authenticator_session_id = Some(authenticator_session_id.clone());
    }

    Json(json!({
        "combinations": [{
            "combinationItems": [{"iconURL": "fake-icon", "name": "MitID app"}],
            "id": "L2"
        }],
        "defaultCombinationId": "L2",
        "errors": null,
        "flowCancelled": false,
        "nextAuthenticator": {
            "additionalParameters": {
                "X_Correlation_ID": session.correlation_id,
            },
            "authenticatorSessionFlowKey": flow_key,
            "authenticatorSessionId": authenticator_session_id,
            "authenticatorType": "APP",
            "eafeHash": eafe_hash,
        },
        "nextSessionId": Uuid::new_v4().to_string(),
        "selectCombination": false,
        "terms": null,
    }))
    .into_response()
}

/// Hop 15: `POST /mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/init-auth`
pub async fn init_auth(
    State(state): State<SharedState>,
    origin: RequestOrigin,
    Path(authenticator_session_id): Path<String>,
    Json(req): Json<InitAuthRequest>,
) -> Response {
    let _ = &req.riskdata;
    let ticket = random_token("ticket");
    let binding = random_hex(16);

    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(auth) = guard.authenticators.get_mut(&authenticator_session_id) else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    auth.ticket = Some(ticket.clone());
    auth.channel_binding_value = Some(binding);
    auth.init_auth_at = Some(Instant::now());
    guard
        .ticket_to_authenticator
        .insert(ticket.clone(), authenticator_session_id);
    guard.latest_ticket = Some(ticket.clone());
    drop(guard);

    let mitid_base = origin.origin_for("www.mitid.dk");
    Json(json!({
        "channelBindingValueAppSwitch": random_hex(16),
        "pollUrl": format!("{mitid_base}/mitid-code-app-state-notifier/poll"),
        "ticket": ticket,
    }))
    .into_response()
}

/// Hop 16: `POST /mitid-code-app-state-notifier/poll`
pub async fn poll(State(state): State<SharedState>, Json(req): Json<PollRequest>) -> Response {
    // Allow a brief long-poll wait if the current state has not advanced past `req.update_count`.
    let notified = state.poll_notify.notified();
    tokio::pin!(notified);

    let wait_budget = {
        let Ok(mut guard) = state.inner.lock() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        if let Some(resp) = try_build_poll_response(&mut guard, &req) {
            return resp;
        }
        next_auto_transition_delay(&guard, &req).unwrap_or(LONG_POLL_TIMEOUT)
    };

    let sleep_for = wait_budget.min(LONG_POLL_TIMEOUT);
    tokio::select! {
        () = &mut notified => {}
        () = tokio::time::sleep(sleep_for) => {}
    }

    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if let Some(resp) = try_build_poll_response(&mut guard, &req) {
        return resp;
    }

    Json(json!({
        "status": "timeout",
        "ticket": req.ticket,
        "updateCount": req.update_count,
    }))
    .into_response()
}

fn next_auto_transition_delay(
    guard: &crate::state::FakeState,
    req: &PollRequest,
) -> Option<Duration> {
    let delay = guard.config.auto_approve_after?;
    let auth_id = guard.ticket_to_authenticator.get(&req.ticket)?;
    let auth = guard.authenticators.get(auth_id)?;
    if auth.manual_override {
        return None;
    }
    let started = auth.init_auth_at?;
    let elapsed = started.elapsed();
    let half = delay / 2;
    if req.update_count == 1 && elapsed < half {
        Some(half.saturating_sub(elapsed))
    } else if req.update_count <= 2 && elapsed < delay {
        Some(delay.saturating_sub(elapsed))
    } else {
        Some(Duration::ZERO)
    }
}

fn try_build_poll_response(
    guard: &mut crate::state::FakeState,
    req: &PollRequest,
) -> Option<Response> {
    let auto_approve = guard.config.auto_approve_after;
    let auth_id = guard.ticket_to_authenticator.get(&req.ticket)?.clone();
    let auth = guard.authenticators.get_mut(&auth_id)?;

    // Advance stage automatically if configured and not manually overridden.
    if !auth.manual_override
        && let Some(delay) = auto_approve
    {
        if delay.is_zero() {
            // Instant mode: advance one stage per poll so all three states are exercised.
            auth.stage = match req.update_count {
                0 => AppStage::Tqr,
                1 => AppStage::Verified,
                _ => AppStage::Approved,
            };
        } else if let Some(started) = auth.init_auth_at {
            let elapsed = started.elapsed();
            if elapsed >= delay {
                auth.stage = AppStage::Approved;
            } else if elapsed >= delay / 2 {
                auth.stage = AppStage::Verified;
            }
        }
    }

    let (update_count, body) = match auth.stage {
        AppStage::Tqr => (
            1u64,
            json!({
                "channelBindingType": "TQR",
                "channelBindingValue": auth.channel_binding_value.clone().unwrap_or_default(),
                "status": "channel_validation_tqr",
                "ticket": req.ticket,
                "updateCount": 1,
            }),
        ),
        AppStage::Verified => (
            2u64,
            json!({
                "status": "channel_verified",
                "ticket": req.ticket,
                "updateCount": 2,
            }),
        ),
        AppStage::Approved => (
            3u64,
            json!({
                "codeAppSerialNumber": "fake-code-app-serial",
                "confirmation": true,
                "payload": {
                    "response": auth.response_b64,
                    "responseSignature": auth.response_signature_b64,
                },
                "status": "OK",
                "ticket": req.ticket,
                "updateCount": 3,
            }),
        ),
        AppStage::Rejected => (
            3u64,
            json!({
                "confirmation": false,
                "status": "OK",
                "ticket": req.ticket,
                "updateCount": 3,
            }),
        ),
        AppStage::Cancelled => (
            3u64,
            json!({
                "status": "cancelled",
                "ticket": req.ticket,
                "updateCount": 3,
            }),
        ),
        AppStage::Expired => (
            3u64,
            json!({
                "status": "expired",
                "ticket": req.ticket,
                "updateCount": 3,
            }),
        ),
    };

    let is_terminal = matches!(
        auth.stage,
        AppStage::Approved | AppStage::Rejected | AppStage::Cancelled | AppStage::Expired
    );
    if is_terminal || update_count > req.update_count {
        Some(Json(body).into_response())
    } else {
        None
    }
}

/// Hop 17: `POST /mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/init`
pub async fn srp_init(
    State(state): State<SharedState>,
    Path(authenticator_session_id): Path<String>,
    Json(req): Json<SrpInitRequest>,
) -> Response {
    let _ = &req.riskdata;
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(auth) = guard.authenticators.get_mut(&authenticator_session_id) else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    if auth.stage != AppStage::Approved {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "auth.codeapp.authentication.not_approved",
        );
    }

    let srp_salt = random_hex(16);
    let mut server_random = [0u8; 32];
    rand::fill(&mut server_random);
    let srp = match ServerSrpSession::initiate(
        &req.random_a.value,
        srp_salt.clone(),
        &auth.response_b64,
        &auth.flow_key,
        &authenticator_session_id,
        server_random,
    ) {
        Ok(srp) => srp,
        Err(_) => {
            return mitid_error(
                StatusCode::BAD_REQUEST,
                "auth.codeapp.authentication.invalid_srp_init",
            );
        }
    };
    let random_b_hex = srp.random_b_hex.clone();
    auth.srp = Some(srp);

    // Real MitID and the reference clients wrap `srpSalt` in `{"value": "..."}`.
    Json(json!({
        "pbkdf2Salt": random_hex(16),
        "randomB": { "value": random_b_hex },
        "srpSalt": { "value": srp_salt },
    }))
    .into_response()
}

/// Hop 18: `POST /mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/prove`
pub async fn srp_prove(
    State(state): State<SharedState>,
    Path(authenticator_session_id): Path<String>,
    Json(req): Json<ProveRequest>,
) -> Response {
    let _ = &req.riskdata;
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(auth) = guard.authenticators.get(&authenticator_session_id).cloned() else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    let Some(session) = guard.mitid_sessions.get(&auth.auth_session_id).cloned() else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    let Some(srp) = auth.srp.as_ref() else {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "auth.codeapp.authentication.srp_not_initialized",
        );
    };

    let flow_values = FlowValues {
        authenticator_session_id: &auth.authenticator_session_id,
        authenticator_session_flow_key: &auth.flow_key,
        client_hash: &session.client_hash_hex,
        eafe_hash: &auth.eafe_hash,
        broker_security_context: &session.broker_security_context,
        reference_text_header: &session.reference_text_header,
        reference_text_body: &session.reference_text_body,
        service_provider_name: &session.service_provider_name,
    };

    let verified = srp
        .verify_prove(&req.m1.value, &req.flow_value_proof.value, &flow_values)
        .unwrap_or(false);
    if !verified {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "auth.codeapp.authentication.proof_mismatch",
        );
    }

    let m2 = srp.m2_hex.clone();
    if let Some(auth_mut) = guard.authenticators.get_mut(&authenticator_session_id) {
        auth_mut.srp_proven = true;
    }

    Json(json!({ "m2": { "value": m2 } })).into_response()
}

/// Hop 19: `POST /mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/verify`
pub async fn srp_verify(
    State(state): State<SharedState>,
    Path(authenticator_session_id): Path<String>,
    Json(req): Json<VerifyRequest>,
) -> Response {
    let _ = (req.front_end_processing_time, &req.riskdata);
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(auth) = guard.authenticators.get_mut(&authenticator_session_id) else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    if !auth.srp_proven {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "auth.codeapp.authentication.srp_not_proven",
        );
    }
    let Some(srp) = auth.srp.as_ref() else {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "auth.codeapp.authentication.srp_not_initialized",
        );
    };
    let valid = srp
        .verify_enc_auth(&req.enc_auth, &auth.response_signature_b64)
        .unwrap_or(false);
    if !valid {
        return mitid_error(
            StatusCode::BAD_REQUEST,
            "auth.codeapp.authentication.signature_mismatch",
        );
    }
    auth.verified = true;
    StatusCode::NO_CONTENT.into_response()
}

/// Hop 21: `PUT /mitid-core-client-backend/v1/authentication-sessions/{finalization_id}/finalization`
pub async fn finalization(
    State(state): State<SharedState>,
    Path(finalization_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if !body.is_object() {
        return mitid_error(StatusCode::BAD_REQUEST, "control.invalid_finalization_body");
    }
    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(auth_session_id) = guard.finalization_to_session.get(&finalization_id).cloned() else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };
    let Some(flow_id) = guard
        .mitid_sessions
        .get(&auth_session_id)
        .map(|s| s.flow_id.clone())
    else {
        return mitid_error(
            StatusCode::NOT_FOUND,
            "control.authentication_session_not_found",
        );
    };

    let mitid_code = random_token("mitid-auth");
    if let Some(flow) = guard.flows.get_mut(&flow_id) {
        flow.mitid_auth_code = Some(mitid_code.clone());
    }

    Json(json!({ "authorizationCode": mitid_code })).into_response()
}
