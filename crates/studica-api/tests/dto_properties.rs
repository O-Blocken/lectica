#![allow(clippy::expect_used)]

use proptest::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use studica_api::models::{
    administration::{CalendarEvent, EmployeeName, RoomDesignation, SchoolHourEntryTime},
    exams::PublishedExam,
    permission::{AuthorizationClaims, AvailableSchool},
    schedule::SessionPlan,
    student::StudentProfile,
    teams::{
        analytics::AnalyticsResponse,
        assignments::StudentAssignmentsResponse,
        auth::DeviceCodeResponse,
        classes::{ClassFunctionResponse, StudentOperationResponse},
        homework::CalendarsResponse,
        topics::TopicResponse,
    },
};

#[derive(Clone, Copy, Debug)]
enum Drift {
    Missing,
    Null,
    Extra,
    WrongType,
}

fn mutate(value: &mut Value, selector: usize, depth: usize, drift: Drift) {
    match value {
        Value::Array(items) if !items.is_empty() => {
            let len = items.len();
            mutate(&mut items[selector % len], selector / len, depth, drift);
        }
        Value::Object(fields) if drift_is_extra(drift) && (depth == 0 || fields.is_empty()) => {
            fields.insert(
                "futureSyntheticField".into(),
                json!([null, {"nested": true}]),
            );
        }
        Value::Object(fields) if !fields.is_empty() => {
            let index = selector % fields.len();
            let key = fields.keys().nth(index).expect("existing field").clone();
            if depth > 0 && matches!(fields[&key], Value::Array(_) | Value::Object(_)) {
                let remaining_selector = selector / fields.len();
                mutate(&mut fields[&key], remaining_selector, depth - 1, drift);
            } else {
                match drift {
                    Drift::Missing => {
                        fields.remove(&key);
                    }
                    Drift::Null => fields[&key] = Value::Null,
                    Drift::Extra => {
                        fields.insert(
                            "futureSyntheticField".into(),
                            json!([null, {"nested": true}]),
                        );
                    }
                    Drift::WrongType => {
                        fields[&key] = if fields[&key].is_object() {
                            json!(false)
                        } else {
                            json!({"syntheticWrongType": true})
                        };
                    }
                }
            }
        }
        _ => {}
    }
}

fn drift_is_extra(drift: Drift) -> bool {
    matches!(drift, Drift::Extra)
}

fn check<T: DeserializeOwned>(fixture: &str, selector: usize, depth: usize) {
    let original: Value = serde_json::from_str(fixture).expect("fixture JSON");
    serde_json::from_str::<T>(fixture).expect("unmodified fixture matches its DTO");
    for drift in [Drift::Missing, Drift::Null, Drift::Extra, Drift::WrongType] {
        let mut mutated = original.clone();
        mutate(&mut mutated, selector, depth, drift);
        // Use the same byte deserializer as the client so custom visitors see wire JSON.
        let bytes = serde_json::to_vec(&mutated).expect("JSON mutation");
        let result: Result<T, serde_json::Error> = serde_json::from_slice(&bytes);
        if drift_is_extra(drift) {
            assert!(
                result.is_ok(),
                "{} rejected an unknown field",
                std::any::type_name::<T>()
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn response_dtos_accept_extra_fields_and_handle_field_drift(
        selector in any::<usize>(),
        depth in 0..5usize,
    ) {
        macro_rules! fixture {
            ($dto:ty, $file:literal) => {
                check::<$dto>(include_str!(concat!("../../../fixtures/", $file, ".json")), selector, depth)
            };
        }
        fixture!(SessionPlan, "session-plan");
        fixture!(SessionPlan, "session-plan-custom-title");
        fixture!(Vec<EmployeeName>, "employee-names");
        fixture!(Vec<RoomDesignation>, "room-designations");
        fixture!(Vec<SchoolHourEntryTime>, "school-hour-entry-times");
        fixture!(AuthorizationClaims, "authorization-claims");
        fixture!(Vec<AvailableSchool>, "available-schools");
        fixture!(StudentProfile, "student-profile");
        fixture!(Vec<CalendarEvent>, "calendar-events-plan");
        fixture!(Vec<PublishedExam>, "published-exams-for-student");
        fixture!(Vec<PublishedExam>, "published-exams-for-room");
        fixture!(StudentAssignmentsResponse, "teams-student-assignments");
        fixture!(CalendarsResponse, "teams-calendars");
        fixture!(TopicResponse, "teams-topics");
        fixture!(TopicResponse, "teams-topics-list");
        fixture!(StudentOperationResponse, "teams-student-operation");
        fixture!(ClassFunctionResponse, "teams-class-function");
        fixture!(AnalyticsResponse, "teams-statistics");
    }
}

#[test]
fn invalid_wire_json_reports_syntax_or_eof_and_deep_json_reports_an_error() {
    for input in [
        b"{\"sessions\":".as_slice(),
        b"{\"sessions\": [],}",
        b"{\"\xff\":null}",
    ] {
        let error = serde_json::from_slice::<SessionPlan>(input).expect_err("invalid JSON");
        assert!(error.is_syntax() || error.is_eof());
    }
    let nested = format!("{}null{}", "[".repeat(256), "]".repeat(256));
    assert!(serde_json::from_str::<TopicResponse>(&nested).is_err());
}

#[test]
fn device_code_dto_handles_wrong_types_in_required_fields() {
    for input in ["{}", "null", r#"{"device_code":false}"#] {
        assert!(serde_json::from_str::<DeviceCodeResponse>(input).is_err());
    }
}
