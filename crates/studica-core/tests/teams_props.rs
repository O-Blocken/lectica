#![allow(clippy::expect_used, clippy::unwrap_used)]

use proptest::prelude::*;
use serde_json::{Value, json};
use studica_api::session::Session;
use studica_api::teams::{TeamsClient, TeamsClientConfig};
use studica_core::{AssignmentStatus, TeamsSource};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ASSIGNMENTS: &str = include_str!("../../../fixtures/teams-student-assignments.json");
const CALENDARS: &str = include_str!("../../../fixtures/teams-calendars.json");
const OPERATION: &str = include_str!("../../../fixtures/teams-student-operation.json");
const STATISTICS: &str = include_str!("../../../fixtures/teams-statistics.json");
const INDEX_HTML: &str =
    r#"<html><script defer=defer src=main.synthetic.bundle.js></script></html>"#;
const BUNDLE: &str =
    r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#;

async fn setup(server: &MockServer) {
    setup_with(server, ASSIGNMENTS, CALENDARS, STATISTICS).await;
}

async fn setup_with(server: &MockServer, assignments: &str, calendars: &str, statistics: &str) {
    for (url, body) in [
        ("/index.html", INDEX_HTML),
        ("/main.synthetic.bundle.js", BUNDLE),
        ("/api/StudentOperation", OPERATION),
        ("/api/StudentAssignments", assignments),
        ("/api/CalandersFunction", calendars),
        ("/api/StudentStatisticalAnalytics", statistics),
    ] {
        Mock::given(if url.starts_with("/index") || url.starts_with("/main") {
            method("GET")
        } else {
            method("POST")
        })
        .and(path(url))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(server)
        .await;
    }
}

fn source(server: &MockServer) -> TeamsSource {
    let client = TeamsClient::new(
        TeamsClientConfig::build(&server.uri(), &server.uri())
            .unwrap()
            .with_school_code("school-code"),
        Session::with_bearer("offline-test-token"),
    )
    .unwrap();
    TeamsSource::new(client, "student-1")
}

fn fixed_date() -> jiff::civil::Date {
    "2026-12-07".parse().unwrap()
}

type WorkOrderSignature = (Vec<(String, String, String)>, Vec<(String, String, String)>);

fn ordered_signature(update: &studica_core::WorkUpdate) -> WorkOrderSignature {
    let mut assignments: Vec<_> = update
        .assignments
        .iter()
        .map(|a| (a.id.0.clone(), a.class_name.clone(), a.title.clone()))
        .collect();
    assignments.sort();
    let mut homework: Vec<_> = update
        .homework
        .iter()
        .map(|h| (h.id.0.clone(), h.class_name.clone(), h.text.clone()))
        .collect();
    homework.sort();
    (assignments, homework)
}

#[tokio::test]
async fn teams_source_is_deterministic_for_fixture_input_and_output_order_is_canonicalizable() {
    let server = MockServer::start().await;
    setup(&server).await;
    let src = source(&server);
    let first = src.fetch_work(fixed_date(), fixed_date()).await.unwrap();
    let second = src.fetch_work(fixed_date(), fixed_date()).await.unwrap();
    assert_eq!(first, second);

    let mut assignment_json: Value = serde_json::from_str(ASSIGNMENTS).unwrap();
    let mut homework_json: Value = serde_json::from_str(CALENDARS).unwrap();
    assignment_json["Classwithassignments"]
        .as_array_mut()
        .unwrap()
        .reverse();
    for class in homework_json["ClassesWithHomeWorks"]
        .as_array_mut()
        .unwrap()
    {
        if let Some(items) = class["HomeWorks"].as_array_mut() {
            items.reverse();
        }
    }
    let permuted_server = MockServer::start().await;
    setup_with(
        &permuted_server,
        &assignment_json.to_string(),
        &homework_json.to_string(),
        STATISTICS,
    )
    .await;
    let permuted = source(&permuted_server)
        .fetch_work(fixed_date(), fixed_date())
        .await
        .unwrap();
    assert_eq!(ordered_signature(&first), ordered_signature(&permuted));
}

#[tokio::test]
async fn assignment_status_mapping_matches_the_precedence_reference_model() {
    let server = MockServer::start().await;
    setup(&server).await;
    let actual = source(&server)
        .fetch_work(fixed_date(), fixed_date())
        .await
        .unwrap();
    let wire: Value = serde_json::from_str(ASSIGNMENTS).unwrap();
    let mut expected = std::collections::BTreeMap::new();
    for class in wire["Classwithassignments"].as_array().unwrap() {
        for assignment in class["Assignment"].as_array().unwrap() {
            let Some(due_text) = assignment["dueDate"].as_str() else {
                continue;
            };
            let due = parse_wire_time(due_text);
            let matching_groups: Vec<_> = assignment["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|group| {
                    group["students"].as_array().is_some_and(|students| {
                        students.iter().any(|student| student["id"] == "student-1")
                    })
                })
                .collect();
            let group = (matching_groups.len() == 1).then(|| matching_groups[0]);
            let status = if group.is_some_and(|g| !g["gradeAssigned"].is_null()) {
                AssignmentStatus::Graded
            } else if let Some(handin) = group.and_then(|g| g["studentHandin"].as_object()) {
                let late = handin
                    .get("dateTime")
                    .and_then(Value::as_str)
                    .is_some_and(|time| parse_wire_time(time) > due);
                if late {
                    AssignmentStatus::Late
                } else {
                    AssignmentStatus::HandedIn
                }
            } else {
                AssignmentStatus::NotHandedIn
            };
            if let Some(id) = assignment["id"].as_str() {
                expected.insert(id.to_owned(), status);
            }
        }
    }
    for mapped in actual.assignments {
        assert_eq!(
            Some(&mapped.status),
            expected.get(&mapped.id.0),
            "assignment {}",
            mapped.id.0
        );
    }
}

fn parse_wire_time(value: &str) -> jiff::civil::DateTime {
    let timestamp = value.parse::<jiff::Timestamp>().ok().or_else(|| {
        let dot = value.find('.')?;
        format!("{}Z", &value[..dot])
            .parse::<jiff::Timestamp>()
            .ok()
    });
    if let Some(timestamp) = timestamp {
        timestamp
            .to_zoned_datetime(jiff::tz::TimeZone::get("Europe/Copenhagen").unwrap())
            .datetime()
    } else {
        value.parse().unwrap()
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4))]

    #[test]
    fn copenhagen_edge_instants_map_to_valid_civil_times(index in 0usize..4) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let server = MockServer::start().await;
            setup(&server).await;
            let mut assignment_json: Value = serde_json::from_str(ASSIGNMENTS).unwrap();
            let mut homework_json: Value = serde_json::from_str(CALENDARS).unwrap();
            let instant = ["0001-01-01T00:00:00", "9999-12-31T23:59:59Z", "2026-03-29T01:00:00Z", "2026-10-25T01:00:00Z"][index];
            // Exercise public DTO -> domain mapping with the edge value in both timestamp paths.
            if let Some(classes) = assignment_json["Classwithassignments"].as_array_mut() {
                for class in classes {
                    if let Some(assignments) = class["Assignment"].as_array_mut() {
                        for assignment in assignments { assignment["dueDate"] = json!(instant); }
                    }
                }
            }
            if let Some(classes) = homework_json["ClassesWithHomeWorks"].as_array_mut() {
                for class in classes {
                    if let Some(homeworks) = class["HomeWorks"].as_array_mut() {
                        for homework in homeworks { homework["lessonDue"] = json!(instant); }
                    }
                }
            }
            let assignment_body = assignment_json.to_string();
            let calendar_body = homework_json.to_string();
            setup_with(&server, &assignment_body, &calendar_body, STATISTICS).await;
            let update = source(&server).fetch_work(fixed_date(), fixed_date()).await.unwrap();
            for assignment in update.assignments {
                assert!(assignment.due.hour() < 24 && assignment.due.minute() < 60);
            }
            for homework in update.homework.into_iter().filter(|h| h.due.is_some()) {
                let time = homework.due.unwrap().time();
                assert!(time.hour() < 24 && time.minute() < 60);
            }
        });
    }
}

/// One synthetic fragment of the descriptions Teams sends: readable words, markup and entities.
fn description_chunk() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("<p>"),
        Just("</p>"),
        Just("<br>"),
        Just("<br/>"),
        Just("<ul>"),
        Just("</ul>"),
        Just("<li>"),
        Just("</li>"),
        Just("<strong>"),
        Just("</strong>"),
        Just("<em>"),
        Just("</em>"),
        Just("<a href=\"https://example.invalid/x\">"),
        Just("</a>"),
        Just("<script>hemmelig()</script>"),
        Just("<style>.x { color: red }</style>"),
        Just("<!-- skjult -->"),
        Just("&amp;"),
        Just("&oslash;"),
        Just("&nbsp;"),
        Just("Første"),
        Just("Andet"),
        Just(" tekst "),
        Just("Læs"),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Issue #15: whatever mix of tags, attributes, entities and dropped content the wire
    /// carries, the converted description is readable text with no markup left in it.
    #[test]
    fn plain_text_conversion_never_lets_markup_through(chunks in prop::collection::vec(description_chunk(), 0..32)) {
        let html = chunks.concat();
        let text = studica_core::html::to_plain_text(&html);
        prop_assert!(!text.contains('<'), "markup in {:?} from {:?}", text, html);
        prop_assert!(!text.contains('>'), "markup in {:?} from {:?}", text, html);
        prop_assert!(!text.contains("href"), "attribute in {:?} from {:?}", text, html);
        prop_assert!(!text.contains("hemmelig"), "script content in {:?} from {:?}", text, html);
        prop_assert!(!text.contains("color"), "style content in {:?} from {:?}", text, html);
    }

    /// Whatever the converter emits is whitespace-normalised: single spaces, no blank lines and
    /// no surrounding whitespace, so views and the cache see one stable shape.
    #[test]
    fn plain_text_conversion_normalises_whitespace(body in "[a-zA-Z0-9 .,;:!?<>&=/\n\tæøåÆØÅ-]{0,160}") {
        let text = studica_core::html::to_plain_text(&body);
        prop_assert!(!text.contains("  "), "double space in {:?} from {:?}", text, body);
        prop_assert!(!text.contains(char::from(13u8)), "carriage return in {:?} from {:?}", text, body);
        prop_assert!(!text.contains("\n\n"), "blank line in {:?} from {:?}", text, body);
        prop_assert!(text == text.trim(), "untrimmed {:?} from {:?}", text, body);
    }
}
