//! Offline tests for [`studica_core::TeamsSource`]: the DTO-to-domain mapping over the
//! anonymised Teams fixtures, served by `wiremock` exactly as the API returns them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use jiff::civil::Date;
use studica_api::session::Session;
use studica_api::teams::{TeamsClient, TeamsClientConfig};
use studica_core::model::{AssignmentStatus, GradeKind, WorkUpdate};
use studica_core::{SourceError, TeamsSource};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const STUDENT_ASSIGNMENTS: &str = include_str!("../../../fixtures/teams-student-assignments.json");
const CALENDARS: &str = include_str!("../../../fixtures/teams-calendars.json");
const STUDENT_OPERATION: &str = include_str!("../../../fixtures/teams-student-operation.json");
const STATISTICS: &str = include_str!("../../../fixtures/teams-statistics.json");

const INDEX_HTML: &str =
    r#"<html><script defer=defer src=main.db5b86ee53be1cdbd897.bundle.js></script></html>"#;
const BUNDLE_JS: &str = concat!(
    r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#,
    ";",
);

async fn mount_teams(server: &MockServer) {
    mount_teams_core(server).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        // The request carries the web app's quoted, comma-separated class id string and the
        // school-year range the bootstrap reported.
        .and(body_string_contains("\"ActionType\":\"Get\""))
        .and(body_string_contains("\"classIds\":\"'"))
        .and(body_string_contains(
            "\"classStartDate\":\"2026-07-11T00:00:00Z\"",
        ))
        .and(body_string_contains(
            "\"classEndDate\":\"2027-07-10T23:59:59Z\"",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(STATISTICS.to_owned()))
        .mount(server)
        .await;
}

/// The assignment/homework half of the surface; tests supply their own statistics response.
async fn mount_teams_core(server: &MockServer) {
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
        statistics,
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
    assert!(
        statistics.is_some(),
        "statistics ride along with the same sync"
    );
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

#[tokio::test]
async fn the_statistics_fixture_maps_into_absence_and_grades() {
    let server = MockServer::start().await;
    mount_teams(&server).await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");
    let statistics = update.statistics.expect("statistics fetched");

    let absence = &statistics.absence;
    assert_eq!(absence.overall_percent, None, "the fixture's total is null");
    assert_eq!(
        absence.overall_hours, None,
        "the wire carries no total duration"
    );
    assert!(absence.overall_registrations > 0);
    assert_eq!(absence.per_subject.len(), 7, "one row per statistics model");
    let first = &absence.per_subject[0];
    assert!(!first.class_name.is_empty());
    assert!(!first.subject.is_empty());
    // The anonymiser replaced the percent strings with Lorem text, so the tolerant parser
    // yields None instead of a guessed number (the scale assumption is documented).
    assert_eq!(first.percent, None);
    assert_eq!(
        first.hours,
        Some(12.75),
        "'12:45' parses as fractional hours"
    );
    assert_eq!(first.registrations, 17);
    assert_eq!(first.partial_registrations, 0);
    // A model without an absence row still contributes a zero row.
    assert_eq!(absence.per_subject[6].registrations, 0);
    assert_eq!(absence.per_subject[6].hours, None);

    assert!(!statistics.grades.is_empty());
    let kinds: Vec<GradeKind> = statistics.grades.iter().map(|grade| grade.kind).collect();
    assert!(kinds.contains(&GradeKind::Exam), "EKS maps to Exam");
    assert!(kinds.contains(&GradeKind::Annual), "STA maps to Annual");
    assert!(kinds.contains(&GradeKind::Term), "GST maps to Term");
    assert!(kinds.contains(&GradeKind::Other), "IPR stays Other");
    for grade in &statistics.grades {
        assert!(!grade.subject.is_empty());
        assert_eq!(grade.class_name, grade.subject, "no class name on the wire");
        assert!(grade.given_at.is_some(), "fixture dates parse");
    }
    let with_comment = statistics
        .grades
        .iter()
        .filter(|grade| grade.comment.is_some())
        .count();
    assert!(with_comment > 0, "teacher comments survive the mapping");
    let history = statistics
        .grades
        .iter()
        .filter(|grade| matches!(grade.exam_type.as_deref(), Some("GST")))
        .count();
    assert!(history > 0, "grade history entries are mapped too");
}

#[tokio::test]
async fn a_statistics_failure_keeps_the_assignments_and_homework_sync() {
    let server = MockServer::start().await;
    mount_teams_core(&server).await;
    // The mounted statistics mock expects the web-app request shape; answer 500 for anything.
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update despite statistics failure");
    assert!(
        !update.assignments.is_empty(),
        "assignments are fetched even when statistics fail"
    );
    assert!(!update.homework.is_empty(), "homework likewise");
    assert_eq!(
        update.statistics, None,
        "a failed statistics call yields None so the cache keeps its copy"
    );
}

#[tokio::test]
async fn a_garbled_statistics_response_keeps_the_assignments_sync() {
    let server = MockServer::start().await;
    mount_teams_core(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
        .mount(&server)
        .await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update despite garbled statistics");
    assert!(!update.assignments.is_empty());
    assert_eq!(update.statistics, None);
}

#[tokio::test]
async fn statistics_response_tolerates_missing_null_and_unknown_fields() {
    let server = MockServer::start().await;
    mount_teams_core(&server).await;
    // Drifted shape: missing keys, explicit nulls and unknown keys everywhere, real percent
    // strings that must parse on the 0-100 scale, an unknown examType code and a missing date.
    let drifted = serde_json::json!({
        "totallyUnknown": {"nested": [1, 2, 3]},
        "avgGrades": null,
        "totalAbsensePercentage": 4.25,
        "totalAbsenseRegistrations": null,
        "studentStatsticalModels": [
            {
                "classId": "c1",
                "className": "1.x",
                "subject": "Matematik",
                "unknownModelKey": true,
                "absences": [
                    {
                        "absenceInPercent": "12,5 %",
                        "absenceInHours": "3:30",
                        "absenceRegistrations": 4,
                        "unknownAbsenceKey": null
                    }
                ]
            },
            {"className": null, "absences": null},
            {}
        ],
        "studentGradeDetails": [
            {
                "subjectName": "Dansk",
                "gradeDetails": [
                    {"grade": "02", "date": "2026-01-15", "examType": "XYZ", "comment": ""},
                    {"grade": null, "examType": "EKS"}
                ],
                "gradesHistory": null,
                "unknownDetailKey": 7
            }
        ]
    });
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .respond_with(ResponseTemplate::new(200).set_body_json(drifted))
        .mount(&server)
        .await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");
    let statistics = update.statistics.expect("statistics fetched");
    let absence = &statistics.absence;
    assert_eq!(absence.overall_percent, Some(4.25));
    assert_eq!(absence.overall_registrations, 0, "null falls back to zero");
    assert_eq!(absence.per_subject.len(), 3);
    assert_eq!(
        absence.per_subject[0].percent,
        Some(12.5),
        "'12,5 %' parses"
    );
    assert_eq!(absence.per_subject[0].hours, Some(3.5));
    assert_eq!(absence.per_subject[0].class_name, "1.x");
    assert_eq!(absence.per_subject[1].percent, None);
    assert_eq!(absence.per_subject[2].registrations, 0);

    assert_eq!(statistics.grades.len(), 2);
    assert_eq!(
        statistics.grades[0].grade_label, "02",
        "labels keep leading zeros"
    );
    assert_eq!(statistics.grades[0].kind, GradeKind::Other, "unknown code");
    assert_eq!(
        statistics.grades[0].comment, None,
        "empty comment becomes None"
    );
    assert_eq!(
        statistics.grades[1].given_at, None,
        "a missing date is not guessed"
    );
    assert_eq!(statistics.grades[1].kind, GradeKind::Exam);
    assert_eq!(
        statistics.grades[1].grade_label, "",
        "a missing label stays empty"
    );
}
