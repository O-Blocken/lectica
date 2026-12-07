//! Offline tests for [`studica_core::TeamsSource`]: the DTO-to-domain mapping over the
//! anonymised Teams fixtures, served by `wiremock` exactly as the API returns them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use jiff::civil::Date;
use studica_api::session::Session;
use studica_api::teams::{TeamsClient, TeamsClientConfig};
use studica_core::model::{AssignmentStatus, WorkUpdate};
use studica_core::{SourceError, TeamsSource};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const STUDENT_ASSIGNMENTS: &str = include_str!("../../../fixtures/teams-student-assignments.json");
const CALENDARS: &str = include_str!("../../../fixtures/teams-calendars.json");
const STUDENT_OPERATION: &str = include_str!("../../../fixtures/teams-student-operation.json");

const INDEX_HTML: &str =
    r#"<html><script defer=defer src=main.db5b86ee53be1cdbd897.bundle.js></script></html>"#;
const BUNDLE_JS: &str = concat!(
    r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#,
    ";",
);

async fn mount_teams(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(INDEX_HTML.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/main.db5b86ee53be1cdbd897.bundle.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string(BUNDLE_JS.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/StudentOperation"))
        .and(body_string_contains("Studily.Schedule"))
        .respond_with(ResponseTemplate::new(200).set_body_string(STUDENT_OPERATION.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/StudentAssignments"))
        // The web app wraps the class ids in literal single quotes inside the params JSON.
        .and(body_string_contains("\"'"))
        .respond_with(ResponseTemplate::new(200).set_body_string(STUDENT_ASSIGNMENTS.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/CalandersFunction"))
        .and(body_string_contains("LessonsByPaging"))
        .respond_with(ResponseTemplate::new(200).set_body_string(CALENDARS.to_owned()))
        .mount(server)
        .await;
}

fn source(server: &MockServer) -> TeamsSource {
    let client = TeamsClient::new(
        TeamsClientConfig::build(&server.uri(), &server.uri())
            .expect("client config")
            .with_school_code("school-code"),
        Session::with_bearer("test-access-token"),
    )
    .expect("client");
    TeamsSource::new(client, "student-1")
}

fn date(value: &str) -> Date {
    value.parse().expect("date")
}

#[tokio::test]
async fn the_fixture_data_maps_into_the_domain_model() {
    let server = MockServer::start().await;
    mount_teams(&server).await;
    let WorkUpdate {
        assignments,
        homework,
    } = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");

    assert!(!assignments.is_empty());
    let mut graded = 0;
    let mut handed_in = 0;
    for assignment in &assignments {
        assert!(!assignment.id.0.is_empty());
        assert!(!assignment.title.is_empty());
        assert!(!assignment.class_name.is_empty());
        assert!(assignment.due > jiff::civil::datetime(2026, 1, 1, 0, 0, 0, 0));
        match assignment.status {
            AssignmentStatus::Graded => {
                graded += 1;
                assert!(assignment.grade.is_some(), "graded work carries the grade");
            }
            AssignmentStatus::HandedIn | AssignmentStatus::Late => handed_in += 1,
            AssignmentStatus::NotHandedIn => {}
        }
    }
    assert!(graded > 0, "the fixture contains graded groups");
    assert!(handed_in > 0, "the fixture contains handed-in groups");

    assert!(!homework.is_empty());
    let linked = homework
        .iter()
        .filter(|entry| entry.lesson_id.is_some())
        .count();
    assert!(
        linked > 0,
        "homework links to lessons through LessonEventId"
    );
    let with_text = homework
        .iter()
        .filter(|entry| !entry.text.is_empty())
        .count();
    assert!(with_text > 0, "homework keeps its text");
    for entry in &homework {
        assert!(!entry.id.0.is_empty());
        assert!(!entry.class_name.is_empty());
    }
}

#[tokio::test]
async fn a_microsoft_unauthorized_maps_to_its_own_source_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(INDEX_HTML.to_owned()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/main.db5b86ee53be1cdbd897.bundle.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string(BUNDLE_JS.to_owned()))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/StudentOperation"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let error = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect_err("unauthorized");
    assert!(
        matches!(error, SourceError::MicrosoftUnauthorized),
        "got {error:?}"
    );
}
