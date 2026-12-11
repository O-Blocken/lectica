//! Fake Studica API endpoints backed by the anonymised JSON in `fixtures/`.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;
use serde_json::Value;

use crate::state::SharedState;

fn require_bearer(state: &SharedState, headers: &HeaderMap) -> Result<(), Response> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|t| !t.is_empty());
    let Some(token) = token else {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    };
    let Ok(guard) = state.inner.lock() else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR.into_response());
    };
    if !guard.access_tokens.contains(token) {
        return Err(StatusCode::UNAUTHORIZED.into_response());
    }
    Ok(())
}

/// `GET /api-permission-management/AvailableSchools`
pub async fn available_schools(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    Json(guard.studica.available_schools.clone()).into_response()
}

/// `GET /api-permission-management/AuthorizationClaims`
pub async fn authorization_claims(
    State(state): State<SharedState>,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    Json(guard.studica.authorization_claims.clone()).into_response()
}

/// `GET /api-students/StudentProfileForStudent?studentId=...`
pub async fn student_profile(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let profile = &guard.studica.student_profile;
    let expected_id = profile.get("id").and_then(Value::as_str);
    if let Some(requested) = params.get("studentId").map(String::as_str)
        && expected_id != Some(requested)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    Json(profile.clone()).into_response()
}

/// `GET /api-programmes/SessionPlan?startDate=...&endDate=...&entityId=...&entityType=Student`
pub async fn session_plan(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut plan = guard.studica.session_plan.clone();
    let start = params.get("startDate").map(String::as_str);
    let end = params.get("endDate").map(String::as_str);
    if (start.is_some() || end.is_some())
        && let Some(sessions) = plan.get_mut("sessions").and_then(Value::as_array_mut)
    {
        sessions.retain(|session| {
            let Some(date) = session.get("date").and_then(Value::as_str) else {
                return true;
            };
            let after_start = start.is_none_or(|s| date >= s);
            let before_end = end.is_none_or(|e| date <= e);
            after_start && before_end
        });
    }
    Json(plan).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmployeeNamesRequest {
    #[serde(default)]
    pub employee_ids: Vec<String>,
}

/// `POST /api-school-administration/EmployeeNames`
pub async fn employee_names(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<EmployeeNamesRequest>,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let wanted: HashSet<&str> = req.employee_ids.iter().map(String::as_str).collect();
    let filtered: Vec<Value> = guard
        .studica
        .employee_names
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    wanted.is_empty()
                        || item
                            .get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| wanted.contains(id))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Json(Value::Array(filtered)).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchoolHourEntryTimesRequest {
    #[serde(default)]
    pub school_hour_entry_ids: Vec<String>,
}

/// `POST /api-school-administration/MultipleSchoolHourEntryStartAndEndTimes`
pub async fn school_hour_entry_times(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(req): Json<SchoolHourEntryTimesRequest>,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let wanted: HashSet<&str> = req
        .school_hour_entry_ids
        .iter()
        .map(String::as_str)
        .collect();
    let filtered: Vec<Value> = guard
        .studica
        .school_hour_entry_times
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    wanted.is_empty()
                        || item
                            .get("schoolHourEntryId")
                            .and_then(Value::as_str)
                            .is_some_and(|id| wanted.contains(id))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Json(Value::Array(filtered)).into_response()
}

/// `GET /api-school-administration/RoomDesignations`
pub async fn room_designations(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    Json(guard.studica.room_designations.clone()).into_response()
}

/// `CalendarEventsPlan`: the fake school has no calendar events, so it answers with an empty
/// list (the shape `StudicaSource` expects on every window fetch).
pub async fn calendar_events_plan(
    State(state): State<SharedState>,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    Json(Vec::<serde_json::Value>::new()).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedExamParams {
    student_id: String,
    from_date: Option<Date>,
    to_date: Option<Date>,
}

/// Replay the exam fixture with inclusive activity-date filtering.
pub async fn published_exams_for_student(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Query(params): Query<PublishedExamParams>,
) -> Response {
    if let Err(resp) = require_bearer(&state, &headers) {
        return resp;
    }
    let Ok(guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if guard.studica.student_profile["id"].as_str() != Some(&params.student_id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(zone) = TimeZone::get("Europe/Copenhagen") else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let exams: Vec<&Value> = guard
        .studica
        .published_exams
        .iter()
        .filter(|exam| {
            exam["activities"].as_array().is_some_and(|activities| {
                activities.iter().any(|activity| {
                    let start = activity["startTime"]
                        .as_str()
                        .and_then(|value| value.parse::<Timestamp>().ok())
                        .map(|timestamp| timestamp.to_zoned_datetime(zone.clone()).date());
                    let end = activity["endTime"]
                        .as_str()
                        .and_then(|value| value.parse::<Timestamp>().ok())
                        .map(|timestamp| timestamp.to_zoned_datetime(zone.clone()).date());
                    start.zip(end).is_some_and(|(start, end)| {
                        params.from_date.is_none_or(|from| end >= from)
                            && params.to_date.is_none_or(|to| start <= to)
                    })
                })
            })
        })
        .collect();
    Json(exams).into_response()
}
