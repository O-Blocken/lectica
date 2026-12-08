#![allow(clippy::expect_used)]

use proptest::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::panic::{AssertUnwindSafe, catch_unwind};
use studica_api::models::teams::{
    analytics::AnalyticsResponse,
    assignments::StudentAssignmentsResponse,
    classes::{ClassFunctionResponse, StudentOperationResponse},
    homework::CalendarsResponse,
    topics::TopicResponse,
};

const FIXTURES: [(&str, &str); 7] = [
    (
        "teams-student-operation",
        include_str!("../../../fixtures/teams-student-operation.json"),
    ),
    (
        "teams-class-function",
        include_str!("../../../fixtures/teams-class-function.json"),
    ),
    (
        "teams-student-assignments",
        include_str!("../../../fixtures/teams-student-assignments.json"),
    ),
    (
        "teams-calendars",
        include_str!("../../../fixtures/teams-calendars.json"),
    ),
    (
        "teams-statistics",
        include_str!("../../../fixtures/teams-statistics.json"),
    ),
    (
        "teams-topics",
        include_str!("../../../fixtures/teams-topics.json"),
    ),
    (
        "teams-topics-list",
        include_str!("../../../fixtures/teams-topics-list.json"),
    ),
];

fn assert_no_unwind<T: DeserializeOwned>(value: Value) {
    let outcome = catch_unwind(AssertUnwindSafe(|| serde_json::from_value::<T>(value)));
    assert!(outcome.is_ok(), "deserialization panicked");
}

fn apply_drift(value: &mut Value, mode: usize) {
    match value {
        Value::Object(object) => {
            let old = std::mem::take(object);
            let mut changed = Map::new();
            for (index, (key, mut child)) in old.into_iter().enumerate() {
                if mode == 0 && index % 3 == 0 {
                    continue;
                }
                apply_drift(&mut child, mode);
                if mode == 1 {
                    child = Value::Null;
                }
                if mode == 2 && !child.is_object() && !child.is_array() {
                    child = json!({"syntheticTypeSwap": true});
                }
                if mode == 4 {
                    child = json!("synthetic-container-type-swap");
                }
                changed.insert(key, child);
            }
            if mode == 3 {
                changed.insert(
                    "futureSyntheticField".into(),
                    json!({"nested": [null, true, 3]}),
                );
            }
            *object = changed;
        }
        Value::Array(items) => {
            for item in items {
                apply_drift(item, mode);
                if mode == 4 {
                    *item = json!("synthetic-container-type-swap");
                }
            }
        }
        _ => {}
    }
}

fn deserialize_any_fixture(name: &str, value: Value) {
    match name {
        "teams-student-operation" => assert_no_unwind::<StudentOperationResponse>(value),
        "teams-class-function" => assert_no_unwind::<ClassFunctionResponse>(value),
        "teams-student-assignments" => assert_no_unwind::<StudentAssignmentsResponse>(value),
        "teams-calendars" => assert_no_unwind::<CalendarsResponse>(value),
        "teams-statistics" => assert_no_unwind::<AnalyticsResponse>(value),
        "teams-topics" | "teams-topics-list" => assert_no_unwind::<TopicResponse>(value),
        _ => unreachable!("all fixture names are listed"),
    }
}

#[test]
fn every_teams_fixture_parses_and_schema_drift_at_each_level_never_panics() {
    for (name, fixture) in FIXTURES {
        let base: Value = serde_json::from_str(fixture).expect("valid anonymised fixture");
        deserialize_any_fixture(name, base.clone());
        for mode in 0..5 {
            let mut drifted = base.clone();
            apply_drift(&mut drifted, mode);
            deserialize_any_fixture(name, drifted);
        }
    }
}

fn arb_drift_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        (-1000i32..=1000).prop_map(|n| json!(n)),
        "[a-zA-Z0-9 _-]{0,20}".prop_map(Value::String),
        prop::collection::vec(any::<i16>(), 0..=4).prop_map(|v| json!(v)),
        prop::collection::btree_map("[a-z]{1,6}", any::<bool>(), 0..=4).prop_map(|m| {
            Value::Object(
                m.into_iter()
                    .map(|(k, v)| (k, Value::Bool(v)))
                    .collect::<Map<_, _>>(),
            )
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn generated_top_level_type_swaps_never_panic(index in 0usize..FIXTURES.len(), replacement in arb_drift_value()) {
        let (name, fixture) = FIXTURES[index];
        let mut value: Value = serde_json::from_str(fixture).expect("fixture JSON");
        match &mut value {
            Value::Object(map) => { map.insert("syntheticDriftField".to_owned(), replacement); }
            Value::Array(items) => items.push(replacement),
            _ => unreachable!("all fixtures are objects or arrays"),
        }
        deserialize_any_fixture(name, value);
    }
}
