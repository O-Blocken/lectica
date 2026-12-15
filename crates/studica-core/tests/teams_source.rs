//! Offline tests for [`studica_core::TeamsSource`]: the DTO-to-domain mapping over the
//! anonymised Teams fixtures, served by `wiremock` exactly as the API returns them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use jiff::civil::Date;
use studica_api::session::Session;
use studica_api::teams::{TeamsClient, TeamsClientConfig};
use studica_core::model::{AssignmentStatus, GradeKind, SubjectLevel, WorkUpdate};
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
    mount_teams_core_with_calendars(server, CALENDARS).await;
}

/// The same surface with a synthetic CalandersFunction body, for mapping edge cases.
async fn mount_teams_core_with_calendars(server: &MockServer, calendars: &str) {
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
        .respond_with(ResponseTemplate::new(200).set_body_string(calendars.to_owned()))
        .mount(server)
        .await;
}

fn source(server: &MockServer) -> TeamsSource {
    source_for_student(server, "student-1")
}

fn source_for_student(server: &MockServer, student_id: &str) -> TeamsSource {
    let client = TeamsClient::new(
        TeamsClientConfig::build(&server.uri(), &server.uri())
            .expect("client config")
            .with_school_code("school-code"),
        Session::with_bearer("test-access-token"),
    )
    .expect("client");
    TeamsSource::new(client, student_id)
}

fn fixture_student_id() -> String {
    serde_json::from_str::<serde_json::Value>(STATISTICS)
        .expect("statistics fixture")
        ["studentStatsticalModels"][0]["absences"][0]["studentId"]
        .as_str()
        .expect("fixture student id")
        .to_owned()
}

fn date(value: &str) -> Date {
    value.parse().expect("date")
}

async fn mount_custom_statistics(
    server: &MockServer,
    assignment_response: serde_json::Value,
    statistics: serde_json::Value,
) {
    mount_teams_core(server).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentAssignments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(assignment_response))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .respond_with(ResponseTemplate::new(200).set_body_json(statistics))
        .mount(server)
        .await;
}

fn statistics_with_absences(absences: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "studentStatsticalModels": [{
            "className": "Synthetic class", "subject": "Synthetic subject", "absences": absences
        }],
        "studentGradeDetails": []
    })
}

fn empty_assignment_response() -> serde_json::Value {
    serde_json::json!({"Classwithassignments": []})
}

#[tokio::test]
async fn absence_maps_only_a_unique_row_with_the_signed_in_student_id() {
    for (absences, expected) in [
        (
            serde_json::json!([
                {"studentId":"other-student", "absenceInPercent":"88", "absenceInHours":"8:00", "absenceRegistrations":9},
                {"studentId":"student-1", "absenceInPercent":"12.5", "absenceInHours":"1:30", "absenceRegistrations":2}
            ]),
            Some(12.5),
        ),
        (
            serde_json::json!([{"absenceInPercent":"88", "absenceInHours":"8:00", "absenceRegistrations":9}]),
            None,
        ),
        (
            serde_json::json!([
                {"studentId":"student-1", "absenceInPercent":"12", "absenceRegistrations":2},
                {"studentId":"student-1", "absenceInPercent":"88", "absenceRegistrations":9}
            ]),
            None,
        ),
    ] {
        let server = MockServer::start().await;
        mount_custom_statistics(
            &server,
            empty_assignment_response(),
            statistics_with_absences(absences),
        )
        .await;
        let update = source(&server)
            .fetch_work(date("2026-12-07"), date("2026-12-20"))
            .await
            .expect("work update");
        let absence = &update.statistics.expect("statistics").absence.per_subject[0];
        assert_eq!(absence.percent, expected);
        if expected.is_none() {
            assert_eq!(absence.hours, None);
            assert_eq!(absence.registrations, 0);
            assert_eq!(absence.partial_registrations, 0);
        }
    }
}

#[tokio::test]
async fn assignment_without_a_group_for_the_current_student_has_no_other_groups_data() {
    let server = MockServer::start().await;
    let assignments = serde_json::json!({"Classwithassignments": [{
        "id":"class-1", "displayName":"Synthetic class", "Assignment": [{
            "id":"assignment-1", "title":"Synthetic assignment", "dueDate":"2026-12-10T12:00:00Z",
            "groups": [{
                "groupId":"other-group", "gradeAssigned":{"grade":12},
                "studentHandin":{"dateTime":"2026-12-10T10:00:00Z"},
                "students":[{"id":"other-student"}]
            }]
        }]
    }]});
    mount_custom_statistics(
        &server,
        assignments,
        statistics_with_absences(serde_json::json!([])),
    )
    .await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");
    let assignment = &update.assignments[0];
    assert_eq!(assignment.status, AssignmentStatus::NotHandedIn);
    assert_eq!(assignment.grade, None);
}

#[tokio::test]
async fn the_fixture_data_maps_into_the_domain_model() {
    let server = MockServer::start().await;
    mount_teams(&server).await;
    let WorkUpdate {
        assignments,
        homework,
        statistics,
    } = source_for_student(&server, &fixture_student_id())
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");
    let requests = server.received_requests().await.expect("recorded requests");
    let homework_body: serde_json::Value = serde_json::from_slice(
        &requests
            .iter()
            .find(|request| request.url.path() == "/api/CalandersFunction")
            .expect("homework request")
            .body,
    )
    .expect("homework request JSON");
    let class_ids = homework_body["ClassIds"].as_array().expect("class list");
    assert!(!class_ids.is_empty());
    assert!(
        class_ids
            .iter()
            .all(|class| !class.as_object().unwrap().contains_key("students"))
    );
    assert!(
        class_ids
            .iter()
            .all(|class| !class.as_object().unwrap().contains_key("teachers"))
    );
    assert!(
        class_ids[0].get("displayName").is_some(),
        "non-personal class shape is retained"
    );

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
async fn a_persistent_teams_forbidden_is_not_mapped_to_expired_session() {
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
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let error = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect_err("forbidden response");
    assert_eq!(error, SourceError::Other);
}

#[tokio::test]
async fn the_statistics_fixture_maps_into_absence_and_grades() {
    let server = MockServer::start().await;
    mount_teams(&server).await;
    let update = source_for_student(&server, &fixture_student_id())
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
                        "studentId": "student-1",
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
                "subjectLevel": "A-niveau",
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
    assert!(
        statistics
            .grades
            .iter()
            .all(|g| g.level == Some(SubjectLevel::A)),
        "'A-niveau' is level A on every grade of the subject"
    );
}

/// A synthetic CalandersFunction body with one plain-language or HTML description per entry.
fn calendars_with_descriptions(descriptions: &[&str]) -> String {
    let homeworks: Vec<serde_json::Value> = descriptions
        .iter()
        .enumerate()
        .map(|(index, description)| {
            serde_json::json!({
                "id": format!("homework-{index}"),
                "LessonEventId": format!("lesson-{index}"),
                "lessonDue": "2026-12-10T08:00:00Z",
                "isCompletedHomework": false,
                "description": description
            })
        })
        .collect();
    serde_json::json!({
        "ClassesWithHomeWorks": [{
            "id": "class-1",
            "displayName": "Synthetic class",
            "HomeWorks": homeworks
        }],
        "EventCount": []
    })
    .to_string()
}

/// Issue #15: Teams sends homework descriptions as HTML. The mapping boundary must hand the
/// domain (and therefore the cache and every view) readable plain text, never markup.
#[tokio::test]
async fn homework_descriptions_are_mapped_to_readable_plain_text() {
    let cases: &[(&str, &str)] = &[
        (
            "<p>Læs <strong>kapitel 3</strong> og svar på &oslash;velserne.</p>",
            "Læs kapitel 3 og svar på øvelserne.",
        ),
        (
            "<p>Første afsnit</p>\n<p>Andet afsnit</p>",
            "Første afsnit\nAndet afsnit",
        ),
        (
            "<ul><li>Første punkt</li><li>Andet punkt</li></ul>",
            "- Første punkt\n- Andet punkt",
        ),
        (
            "Se <a href=\"https://example.invalid/side\">denne side</a> for &aelig;ldre noter.",
            "Se denne side (https://example.invalid/side) for ældre noter.",
        ),
        (
            "<p>Linje et<br>Linje to</p><script>var skjult = \"<b>hemmelig</b>\";</script><style>p { color: red }</style>",
            "Linje et\nLinje to",
        ),
        (
            "<p>Uafsluttet <b>fed tekst<p>Nyt afsnit",
            "Uafsluttet fed tekst\nNyt afsnit",
        ),
        (
            "Læs kapitel 3 og lav opgave 4.",
            "Læs kapitel 3 og lav opgave 4.",
        ),
    ];
    let server = MockServer::start().await;
    let descriptions: Vec<&str> = cases.iter().map(|(html, _)| *html).collect();
    mount_teams_core_with_calendars(&server, &calendars_with_descriptions(&descriptions)).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(statistics_with_absences(serde_json::json!([]))),
        )
        .mount(&server)
        .await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");
    assert_eq!(update.homework.len(), cases.len());
    for ((html, expected), mapped) in cases.iter().zip(&update.homework) {
        assert_eq!(mapped.text, *expected, "input: {html}");
        assert!(
            !mapped.text.contains('<') && !mapped.text.contains('>'),
            "markup reached the domain text: {:?}",
            mapped.text
        );
        assert!(
            !mapped.text.contains("href")
                && !mapped.text.contains("hemmelig")
                && !mapped.text.contains("color"),
            "attributes or script/style content reached the domain text: {:?}",
            mapped.text
        );
    }
}

/// The Teams surface with synthetic assignment and homework bodies and empty statistics.
async fn mount_teams_with(server: &MockServer, assignments: serde_json::Value, calendars: &str) {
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
        .respond_with(ResponseTemplate::new(200).set_body_string(STUDENT_OPERATION.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/StudentAssignments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(assignments))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/CalandersFunction"))
        .respond_with(ResponseTemplate::new(200).set_body_string(calendars.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(statistics_with_absences(serde_json::json!([]))),
        )
        .mount(server)
        .await;
}

/// One assignment due 2026-12-10 12:00 UTC whose only group is the signed-in student's.
fn own_assignment(id: &str, group: serde_json::Value) -> serde_json::Value {
    let mut group = group;
    group["students"] = serde_json::json!([{"id": "student-1"}]);
    serde_json::json!({
        "id": id, "title": format!("Synthetic {id}"), "dueDate": "2026-12-10T12:00:00Z",
        "groups": [group]
    })
}

#[tokio::test]
async fn hand_ins_after_the_deadline_are_late_and_on_time_ones_are_handed_in() {
    let server = MockServer::start().await;
    let mut with_attachment = own_assignment("with-attachment", serde_json::json!({}));
    with_attachment["attachments"] =
        serde_json::json!([{"id": "file-1", "fileName": "opgave.pdf"}]);
    let handin = |at: &str| serde_json::json!({"studentHandin": {"dateTime": at}});
    let assignments = serde_json::json!({"Classwithassignments": [{
        "id": "class-1", "displayName": "Synthetic class", "Assignment": [
            own_assignment("early", handin("2026-12-09T12:00:00Z")),
            own_assignment("on-the-dot", handin("2026-12-10T12:00:00Z")),
            own_assignment("late", handin("2026-12-10T12:00:01Z")),
            own_assignment("undated", serde_json::json!({"studentHandin": {}})),
            own_assignment("graded", serde_json::json!({
                "gradeAssigned": {"grade": 10},
                "studentHandin": {"dateTime": "2026-12-11T12:00:00Z"}
            })),
            with_attachment,
        ]
    }]});
    mount_teams_with(&server, assignments, &calendars_with_descriptions(&[])).await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");

    let statuses: Vec<(&str, AssignmentStatus, bool)> = update
        .assignments
        .iter()
        .map(|a| (a.id.0.as_str(), a.status, a.has_attachments()))
        .collect();
    assert_eq!(
        statuses,
        [
            ("early", AssignmentStatus::HandedIn, false),
            ("on-the-dot", AssignmentStatus::HandedIn, false),
            ("late", AssignmentStatus::Late, false),
            ("undated", AssignmentStatus::HandedIn, false),
            ("graded", AssignmentStatus::Graded, false),
            ("with-attachment", AssignmentStatus::NotHandedIn, true),
        ]
    );
}

#[tokio::test]
async fn homework_ids_prefer_the_wire_id_then_the_lesson_then_the_class_position() {
    let server = MockServer::start().await;
    let calendars = serde_json::json!({
        "ClassesWithHomeWorks": [{
            "id": "class-1",
            "displayName": "Synthetic class",
            "HomeWorks": [
                {"id": "homework-a", "LessonEventId": "lesson-a", "description": "a"},
                {"id": "", "LessonEventId": "lesson-b", "description": "b"},
                {"LessonEventId": "", "description": "c"},
            ]
        }],
        "EventCount": []
    })
    .to_string();
    mount_teams_with(&server, empty_assignment_response(), &calendars).await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");

    let ids: Vec<&str> = update.homework.iter().map(|h| h.id.0.as_str()).collect();
    assert_eq!(ids, ["homework-a", "lesson-b", "homework:class-1:2"]);
}

#[tokio::test]
async fn absence_durations_with_out_of_range_parts_are_not_guessed() {
    for (duration, expected) in [
        ("0:59", Some(59.0 / 60.0)),
        ("1:60", None),
        ("1:75", None),
        ("-1:30", None),
        ("inf:00", None),
        ("1:NaN", None),
    ] {
        let server = MockServer::start().await;
        mount_custom_statistics(
            &server,
            empty_assignment_response(),
            statistics_with_absences(serde_json::json!([
                {"studentId": "student-1", "absenceInPercent": "5", "absenceInHours": duration}
            ])),
        )
        .await;
        let update = source(&server)
            .fetch_work(date("2026-12-07"), date("2026-12-20"))
            .await
            .expect("work update");
        let absence = &update.statistics.expect("statistics").absence.per_subject[0];
        assert_eq!(absence.hours, expected, "duration {duration:?}");
    }
}

/// Homework attachments reach the domain with their file names; only `https://` addresses are
/// kept as links, and an attachment without an id gets one derived from its homework.
#[tokio::test]
async fn homework_attachments_keep_names_and_only_https_links() {
    let server = MockServer::start().await;
    let calendars = serde_json::json!({
        "ClassesWithHomeWorks": [{
            "id": "class-1",
            "displayName": "Synthetic class",
            "HomeWorks": [{
                "id": "homework-a",
                "LessonEventId": "lesson-a",
                "description": "Læs teksten",
                "attachments": [
                    {"id": "file-1", "fileName": " tekst.pdf ", "url": "https://files.example.org/tekst.pdf"},
                    {"id": "file-2", "fileName": "noter.docx", "url": "http://files.example.org/noter.docx"},
                    {"id": "file-3", "fileName": "script.txt", "url": "javascript:alert(1)"},
                    {"fileName": "", "url": "HTTPS://files.example.org/x"},
                    {"id": "file-5", "fileName": "tom.pdf", "url": null}
                ]
            }, {
                "id": "homework-b",
                "LessonEventId": "lesson-b",
                "description": "Ingen filer",
                "attachments": null
            }]
        }],
        "EventCount": []
    })
    .to_string();
    mount_teams_with(&server, empty_assignment_response(), &calendars).await;
    let update = source(&server)
        .fetch_work(date("2026-12-07"), date("2026-12-20"))
        .await
        .expect("work update");

    let files: Vec<(&str, &str, Option<&str>)> = update.homework[0]
        .attachments
        .iter()
        .map(|a| (a.id.as_str(), a.name.as_str(), a.url.as_deref()))
        .collect();
    assert_eq!(
        files,
        [
            (
                "file-1",
                "tekst.pdf",
                Some("https://files.example.org/tekst.pdf")
            ),
            ("file-2", "noter.docx", None),
            ("file-3", "script.txt", None),
            ("homework-a#3", "", Some("HTTPS://files.example.org/x")),
            ("file-5", "tom.pdf", None),
        ]
    );
    assert!(update.homework[1].attachments.is_empty());
    // The address never shows up in debug output.
    let debug = format!("{:?}", update.homework[0].attachments);
    assert!(!debug.contains("files.example.org"), "{debug}");
}

/// The anonymised capture carries homework with attachments; their (pseudonymised) addresses
/// are not `https://`, so the files map with names and without links.
#[tokio::test]
async fn the_fixture_homework_attachments_map_without_unsafe_links() {
    let server = MockServer::start().await;
    mount_teams(&server).await;
    let update = source(&server)
        .fetch_work(date("2026-07-01"), date("2026-12-31"))
        .await
        .expect("work update");
    let attachments: Vec<_> = update
        .homework
        .iter()
        .flat_map(|homework| &homework.attachments)
        .collect();
    assert!(!attachments.is_empty());
    assert!(attachments.iter().all(|a| !a.id.is_empty()));
    assert!(attachments.iter().all(|a| a.url.is_none()));
}
