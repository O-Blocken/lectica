//! Shared in-memory state for the fake Studica + MitID server.
//!
//! No secrets (tokens, codes, usernames, signatures) are logged or exposed in `Debug`.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::http::header::HOST;
use base64::{Engine as _, engine::general_purpose};
use jiff::civil::Date;
use serde_json::{Value, json};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::srp::ServerSrpSession;

const ALT_ROOM_ID: &str = "11111111-2222-4333-8444-555555555555";
const ALT_ROOM_DESIGNATION: &str = "Room B204";

/// Configuration for the fake server.
#[derive(Clone, Debug)]
pub struct FakeConfig {
    /// When `Some(d)`, pending MitID app challenges automatically advance from TQR to
    /// `channel_verified` and then `OK` (approved) after `d`. When `Some(Duration::ZERO)`,
    /// each poll advances one stage immediately. When `None`, approval waits for
    /// `POST /_fake/approve` or a keypress.
    pub auto_approve_after: Option<Duration>,
    /// When `true`, shifts fixture schedule dates so the first session falls in the current
    /// ISO week (useful when running the desktop app interactively).
    pub shift_dates_to_today: bool,
    /// When `true`, the login chain redirects to `https://security-check.stil.dk/challenge`.
    pub bot_check_armed: bool,
    /// Access token lifetime in seconds reported in OAuth2 token responses.
    pub access_token_ttl_secs: u64,
    /// Refresh token lifetime in seconds reported in OAuth2 token responses.
    pub refresh_token_ttl_secs: u64,
}

impl Default for FakeConfig {
    fn default() -> Self {
        Self {
            auto_approve_after: Some(Duration::from_secs(2)),
            shift_dates_to_today: false,
            bot_check_armed: false,
            access_token_ttl_secs: 3600,
            refresh_token_ttl_secs: 86400,
        }
    }
}

/// Shared handle passed to all Axum handlers and control routines.
#[derive(Clone)]
pub struct SharedState {
    pub inner: Arc<Mutex<FakeState>>,
    pub poll_notify: Arc<Notify>,
}

impl SharedState {
    pub fn new(config: FakeConfig) -> Result<Self, serde_json::Error> {
        let studica = StudicaData::from_fixtures(config.shift_dates_to_today)?;
        Ok(Self {
            inner: Arc::new(Mutex::new(FakeState {
                config,
                bot_check_armed: false,
                flows: HashMap::new(),
                latest_flow_id: None,
                auth_codes: HashMap::new(),
                access_tokens: HashSet::new(),
                refresh_tokens: HashMap::new(),
                microsoft_device_codes: HashMap::new(),
                latest_microsoft_device_code: None,
                microsoft_access_tokens: HashSet::new(),
                microsoft_refresh_tokens: HashMap::new(),
                teams_function_key: "fake-teams-function-key-0123456789abcdef".to_owned(),
                mitid_sessions: HashMap::new(),
                authenticators: HashMap::new(),
                ticket_to_authenticator: HashMap::new(),
                finalization_to_session: HashMap::new(),
                latest_ticket: None,
                studica,
            })),
            poll_notify: Arc::new(Notify::new()),
        })
    }

    pub fn with_initial_bot_check(self) -> Self {
        if let Ok(mut guard) = self.inner.lock() {
            guard.bot_check_armed = guard.config.bot_check_armed;
        }
        self
    }
}

pub struct FakeState {
    pub config: FakeConfig,
    pub bot_check_armed: bool,
    pub flows: HashMap<String, LoginFlow>,
    pub latest_flow_id: Option<String>,
    pub auth_codes: HashMap<String, AuthCodeRecord>,
    pub access_tokens: HashSet<String>,
    pub refresh_tokens: HashMap<String, RefreshTokenRecord>,
    pub microsoft_device_codes: HashMap<String, MicrosoftDeviceCodeRecord>,
    pub latest_microsoft_device_code: Option<String>,
    pub microsoft_access_tokens: HashSet<String>,
    pub microsoft_refresh_tokens: HashMap<String, bool>,
    pub teams_function_key: String,
    pub mitid_sessions: HashMap<String, MitIdSession>,
    pub authenticators: HashMap<String, AuthenticatorSession>,
    pub ticket_to_authenticator: HashMap<String, String>,
    pub finalization_to_session: HashMap<String, String>,
    pub latest_ticket: Option<String>,
    pub studica: StudicaData,
}

#[derive(Clone)]
pub struct LoginFlow {
    pub flow_id: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub state: String,
    pub nonce: String,
    pub code_challenge: String,
    pub verification_token: String,
    pub session_uuid: String,
    pub challenge: String,
    pub mitid_auth_code: Option<String>,
}

#[derive(Clone)]
pub struct AuthCodeRecord {
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub used: bool,
}

#[derive(Clone)]
pub struct RefreshTokenRecord {
    pub client_id: String,
    pub valid: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MicrosoftDeviceStatus {
    Pending,
    Approved,
    Declined,
    Blocked,
    Expired,
}

pub struct MicrosoftDeviceCodeRecord {
    pub status: MicrosoftDeviceStatus,
    pub token_polls: usize,
}

#[derive(Clone)]
pub struct MitIdSession {
    pub auth_session_id: String,
    pub flow_id: String,
    pub correlation_id: String,
    pub client_hash_hex: String,
    pub broker_security_context: String,
    pub service_provider_name: String,
    pub reference_text_header: String,
    pub reference_text_body: String,
    pub identified: bool,
    pub authenticator_session_id: Option<String>,
    pub finalization_session_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppStage {
    Tqr,
    Verified,
    Approved,
    Rejected,
    Cancelled,
    Expired,
}

#[derive(Clone)]
pub struct AuthenticatorSession {
    pub authenticator_session_id: String,
    pub auth_session_id: String,
    pub flow_key: String,
    pub eafe_hash: String,
    pub ticket: Option<String>,
    pub channel_binding_value: Option<String>,
    pub response_b64: String,
    pub response_signature_b64: String,
    pub init_auth_at: Option<Instant>,
    pub stage: AppStage,
    pub manual_override: bool,
    pub srp: Option<ServerSrpSession>,
    pub srp_proven: bool,
    pub verified: bool,
}

/// Determines how redirects and form actions are formatted based on the incoming `Host` header
/// (HTTP/1.1) or `:authority` pseudo-header (HTTP/2).
///
/// When the request arrives with one of the real hostnames (e.g. via TLS with `--tls` or a
/// host-resolving client), redirects use `https://<real-host>/...`. When it arrives on a
/// loopback address (`127.0.0.1:<port>` or `localhost:<port>`), redirects stay on plain
/// `http://<host>/...`.
#[derive(Clone, Debug)]
pub struct RequestOrigin {
    multi_host_https: bool,
    incoming_host: String,
}

impl RequestOrigin {
    pub fn from_host(host: &str) -> Self {
        let host_without_port = host.split(':').next().unwrap_or(host);
        let multi_host_https = matches!(
            host_without_port,
            "identity.kmd.dk"
                | "idpproxy.identity.kmd.dk"
                | "broker.unilogin.dk"
                | "login.nemlog-in.dk"
                | "nemlog-in.mitid.dk"
                | "www.mitid.dk"
                | "app.studica.dk"
        );
        Self {
            multi_host_https,
            incoming_host: host.to_owned(),
        }
    }

    pub fn is_multi_host_https(&self) -> bool {
        self.multi_host_https
    }

    pub fn origin_for(&self, real_host: &str) -> String {
        if self.multi_host_https {
            format!("https://{real_host}")
        } else {
            format!("http://{}", self.incoming_host)
        }
    }

    pub fn incoming_host_name(&self) -> &str {
        self.incoming_host
            .split(':')
            .next()
            .unwrap_or(&self.incoming_host)
    }
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for RequestOrigin {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let host = parts
            .headers
            .get(HOST)
            .and_then(|v| v.to_str().ok())
            .or_else(|| {
                parts
                    .uri
                    .authority()
                    .map(axum::http::uri::Authority::as_str)
            })
            .unwrap_or("127.0.0.1");
        Ok(Self::from_host(host))
    }
}

pub fn random_token(prefix: &str) -> String {
    let mut bytes = [0u8; 24];
    rand::fill(&mut bytes);
    format!(
        "{prefix}-{}",
        general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

pub fn random_hex(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::fill(bytes.as_mut_slice());
    hex::encode(bytes)
}

/// Mutable Studica API data initialized from the anonymised JSON in `fixtures/`.
pub struct StudicaData {
    pub available_schools: Value,
    pub authorization_claims: Value,
    pub student_profile: Value,
    pub session_plan: Value,
    pub published_exams: Vec<Value>,
    pub employee_names: Value,
    pub room_designations: Value,
    pub school_hour_entry_times: Value,
    pub added_count: usize,
}

impl StudicaData {
    pub fn from_fixtures(shift_dates_to_today: bool) -> Result<Self, serde_json::Error> {
        let available_schools: Value =
            serde_json::from_str(include_str!("../../../fixtures/available-schools.json"))?;
        let authorization_claims: Value =
            serde_json::from_str(include_str!("../../../fixtures/authorization-claims.json"))?;
        let student_profile: Value =
            serde_json::from_str(include_str!("../../../fixtures/student-profile.json"))?;
        let mut session_plan: Value =
            serde_json::from_str(include_str!("../../../fixtures/session-plan.json"))?;
        let published_exams = serde_json::from_str(include_str!(
            "../../../fixtures/published-exams-for-student.json"
        ))?;
        let employee_names: Value =
            serde_json::from_str(include_str!("../../../fixtures/employee-names.json"))?;
        let mut room_designations: Value =
            serde_json::from_str(include_str!("../../../fixtures/room-designations.json"))?;
        let school_hour_entry_times: Value = serde_json::from_str(include_str!(
            "../../../fixtures/school-hour-entry-times.json"
        ))?;

        // Ensure an alternate room exists so `POST /_fake/mutate?kind=room` resolves cleanly.
        if let Some(rooms) = room_designations.as_array_mut() {
            rooms.push(json!({
                "id": ALT_ROOM_ID,
                "designation": ALT_ROOM_DESIGNATION,
                "departmentIds": ["45382b30-7b40-866e-2f45-c600758c4849"]
            }));
        }

        if shift_dates_to_today {
            shift_session_plan_to_current_week(&mut session_plan);
        }

        Ok(Self {
            available_schools,
            authorization_claims,
            student_profile,
            session_plan,
            published_exams,
            employee_names,
            room_designations,
            school_hour_entry_times,
            added_count: 0,
        })
    }

    /// Applies a schedule mutation (`cancel`, `room`, `time`, or `add`) and returns a short
    /// description of the change.
    pub fn mutate(&mut self, kind: &str) -> Result<Value, &'static str> {
        let sessions = self
            .session_plan
            .get_mut("sessions")
            .and_then(Value::as_array_mut)
            .ok_or("session plan has no sessions array")?;

        match kind {
            "cancel" => {
                let target = sessions
                    .iter_mut()
                    .find(|s| {
                        !s.get("isCancelled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    })
                    .ok_or("no active session left to cancel")?;
                if let Some(obj) = target.as_object_mut() {
                    obj.insert("isCancelled".to_owned(), Value::Bool(true));
                }
                let id = target
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                Ok(json!({"mutated": "cancel", "sessionId": id}))
            }
            "room" => {
                let idx = sessions
                    .iter()
                    .position(|s| {
                        !s.get("isCancelled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    })
                    .unwrap_or(0);
                let target = sessions
                    .get_mut(idx)
                    .ok_or("no session available for room change")?;
                if let Some(obj) = target.as_object_mut() {
                    obj.insert("roomIds".to_owned(), json!([ALT_ROOM_ID]));
                }
                let id = target
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                Ok(json!({
                    "mutated": "room",
                    "sessionId": id,
                    "roomId": ALT_ROOM_ID,
                    "designation": ALT_ROOM_DESIGNATION
                }))
            }
            "time" => {
                let idx = sessions
                    .iter()
                    .position(|s| s.get("startTime").is_some())
                    .unwrap_or(0);
                let target = sessions
                    .get_mut(idx)
                    .ok_or("no session available for time shift")?;
                if let Some(obj) = target.as_object_mut() {
                    let current = obj
                        .get("startTime")
                        .and_then(Value::as_str)
                        .unwrap_or("08:00");
                    let (new_start, new_end) = if current == "09:15" {
                        ("10:00", "11:30")
                    } else {
                        ("09:15", "10:45")
                    };
                    obj.remove("schoolHourEntryId");
                    obj.insert("startTime".to_owned(), Value::String(new_start.to_owned()));
                    obj.insert("endTime".to_owned(), Value::String(new_end.to_owned()));
                }
                let id = target
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                Ok(json!({"mutated": "time", "sessionId": id}))
            }
            "add" => {
                self.added_count += 1;
                let date = sessions
                    .first()
                    .and_then(|s| s.get("date"))
                    .and_then(Value::as_str)
                    .unwrap_or("2026-11-10")
                    .to_owned();
                let new_id = format!("session-added-{}", Uuid::new_v4());
                sessions.push(json!({
                    "sessionId": new_id,
                    "sessionEntityType": "Session",
                    "date": date,
                    "startTime": "14:30",
                    "endTime": "15:15",
                    "subjectCourseIds": [],
                    "educationalProgrammeIds": [],
                    "studentEducationalProgrammeIds": [],
                    "groupIds": [],
                    "roomIds": [ALT_ROOM_ID],
                    "teacherIds": ["40f39afd-32ac-7bd9-dc71-a0e7bb9ceae9"],
                    "individualStudentIds": [],
                    "absenceRegistered": false,
                    "title": format!("Fysik B ({})", self.added_count),
                    "description": "Added via fake control endpoint",
                    "isPrivate": false,
                    "isMandatory": true,
                    "isCancelled": false,
                    "sessionNorm": "Normal"
                }));
                Ok(json!({"mutated": "add", "sessionId": new_id, "date": date}))
            }
            _ => Err("unknown mutation kind; expected cancel, room, time, or add"),
        }
    }
}

fn shift_session_plan_to_current_week(session_plan: &mut Value) {
    let today = jiff::ZonedDateTime::now().date();
    let Some(sessions) = session_plan
        .get_mut("sessions")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let anchor = sessions
        .first()
        .and_then(|s| s.get("date"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<Date>().ok());
    let Some(anchor) = anchor else {
        return;
    };
    let Ok(delta) = anchor.until(today) else {
        return;
    };
    for session in sessions {
        if let Some(date_str) = session.get("date").and_then(Value::as_str)
            && let Ok(parsed) = date_str.parse::<Date>()
            && let Ok(shifted) = parsed.checked_add(delta)
            && let Some(obj) = session.as_object_mut()
        {
            obj.insert("date".to_owned(), Value::String(shifted.to_string()));
        }
    }
}
