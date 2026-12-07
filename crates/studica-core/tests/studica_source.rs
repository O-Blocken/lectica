#![allow(clippy::expect_used)]

use jiff::civil::Date;
use studica_api::models::schedule::SessionPlan;
use studica_api::{ClientConfig, Session, StudicaClient};
use studica_core::{LessonStatus, ScheduleSource, SourceError, StudicaSource};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION_PLAN: &str = include_str!("../../../fixtures/session-plan.json");
const CUSTOM_TITLE_PLAN: &str = include_str!("../../../fixtures/session-plan-custom-title.json");
const EMPLOYEE_NAMES: &str = include_str!("../../../fixtures/employee-names.json");
const ROOM_DESIGNATIONS: &str = include_str!("../../../fixtures/room-designations.json");
const SCHOOL_HOUR_TIMES: &str = include_str!("../../../fixtures/school-hour-entry-times.json");

fn date(value: &str) -> Date {
    value.parse().expect("date")
}

fn config(server: &MockServer) -> ClientConfig {
    ClientConfig::new(server.uri().parse().expect("mock URL")).with_school_code("<school-code>")
}

fn unique_ids(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut output = Vec::new();
    for value in values {
        if !output.contains(&value) {
            output.push(value);
        }
    }
    output
}

#[tokio::test]
async fn source_maps_captured_sessions_to_lessons_and_caches_lookups_across_polls() {
    let server = MockServer::start().await;
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("plan");
    let teacher_ids = unique_ids(
        plan.sessions
            .iter()
            .flat_map(|session| session.teacher_ids.iter().cloned()),
    );
    let hour_ids = unique_ids(
        plan.sessions
            .iter()
            .filter_map(|session| session.school_hour_entry_id.clone()),
    );

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .and(query_param("startDate", "2026-11-16"))
        .and(query_param("endDate", "2026-11-22"))
        .and(query_param("entityId", "student-entity-id"))
        .and(query_param("entityType", "Student"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SESSION_PLAN, "application/json"))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api-school-administration/EmployeeNames"))
        .and(body_json(
            serde_json::json!({"employeeIds": teacher_ids.clone()}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(EMPLOYEE_NAMES, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-school-administration/RoomDesignations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(ROOM_DESIGNATIONS, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(
            "/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes",
        ))
        .and(body_json(
            serde_json::json!({"schoolHourEntryIds": hour_ids.clone()}),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(SCHOOL_HOUR_TIMES, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    let first = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("first snapshot");
    let second = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("cached second snapshot");

    assert_eq!(first, second);
    assert_eq!(first.from, date("2026-11-16"));
    assert_eq!(first.to, date("2026-11-22"));
    assert_eq!(first.lessons.len(), 3);
    for (lesson, session) in first.lessons.iter().zip(&plan.sessions) {
        assert_eq!(lesson.id.0, session.session_id);
        assert_eq!(lesson.subject, session.title);
        assert_eq!(lesson.time.date(), session.date);
        assert!(!lesson.has_homework);
        if session.is_cancelled {
            assert_eq!(lesson.status, LessonStatus::Cancelled);
        }
        if let (Some(start), Some(end)) = (&session.start_time, &session.end_time) {
            assert_eq!(
                (lesson.time.start.hour(), lesson.time.start.minute()),
                (start.hour(), start.minute())
            );
            assert_eq!(
                (lesson.time.end.hour(), lesson.time.end.minute()),
                (end.hour(), end.minute())
            );
        }
    }

    let hours: Vec<studica_api::models::administration::SchoolHourEntryTime> =
        serde_json::from_str(SCHOOL_HOUR_TIMES).expect("hours");
    let first_hour = hours
        .iter()
        .find(|entry| {
            Some(&entry.school_hour_entry_id) == plan.sessions[0].school_hour_entry_id.as_ref()
        })
        .expect("first school hour");
    assert_eq!(
        first.lessons[0].time.start.hour(),
        first_hour.start_time.hour()
    );
    assert_eq!(
        first.lessons[0].time.end.minute(),
        first_hour.end_time.minute()
    );

    let rooms: Vec<studica_api::models::administration::RoomDesignation> =
        serde_json::from_str(ROOM_DESIGNATIONS).expect("rooms");
    assert_eq!(first.lessons[0].rooms, vec![rooms[0].designation.clone()]);
    let employees: Vec<studica_api::models::administration::EmployeeName> =
        serde_json::from_str(EMPLOYEE_NAMES).expect("employees");
    let expected_initials = unique_ids(plan.sessions[0].teacher_ids.clone())
        .iter()
        .filter_map(|id| employees.iter().find(|employee| &employee.id == id))
        .map(|employee| employee.initials.clone())
        .collect::<Vec<_>>();
    assert_eq!(first.lessons[0].teachers, expected_initials);
    assert!(first.lessons.iter().all(|lesson| !lesson.has_homework));
    server.verify().await;
}

#[tokio::test]
async fn custom_title_is_the_display_subject_when_present() {
    let server = MockServer::start().await;
    let mut plan: serde_json::Value = serde_json::from_str(CUSTOM_TITLE_PLAN).expect("custom plan");
    let session = &mut plan["sessions"][0];
    session["startTime"] = serde_json::Value::String("08:00".to_owned());
    session["endTime"] = serde_json::Value::String("09:00".to_owned());
    session["teacherIds"] = serde_json::json!([]);
    session["roomIds"] = serde_json::json!([]);
    session
        .as_object_mut()
        .expect("session object")
        .remove("schoolHourEntryId");
    session["title"] = serde_json::Value::String("Different subject".to_owned());
    let expected = session["customTitle"]
        .as_str()
        .expect("custom title")
        .to_owned();
    let unexpected = session["title"].as_str().expect("title").to_owned();

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_json(plan))
        .mount(&server)
        .await;
    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    let snapshot = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("snapshot");
    assert_eq!(snapshot.lessons[0].subject, expected);
    assert_ne!(snapshot.lessons[0].subject, unexpected);
    assert_eq!(
        (
            snapshot.lessons[0].time.start.hour(),
            snapshot.lessons[0].time.end.hour()
        ),
        (8, 9)
    );
}

#[tokio::test]
async fn embedded_course_name_is_the_fallback_when_session_titles_are_blank() {
    let server = MockServer::start().await;
    let mut plan: serde_json::Value = serde_json::from_str(CUSTOM_TITLE_PLAN).expect("course plan");
    let session = &mut plan["sessions"][0];
    session["startTime"] = serde_json::Value::String("08:00".to_owned());
    session["endTime"] = serde_json::Value::String("09:00".to_owned());
    session["title"] = serde_json::Value::String(String::new());
    session["teacherIds"] = serde_json::json!([]);
    session["roomIds"] = serde_json::json!([]);
    let course_id = session["subjectCourseIds"][0]
        .as_str()
        .expect("course id")
        .to_owned();
    session
        .as_object_mut()
        .expect("session object")
        .remove("schoolHourEntryId");
    session
        .as_object_mut()
        .expect("session object")
        .remove("customTitle");
    let expected = plan["subjectCourses"]
        .as_array()
        .expect("courses")
        .iter()
        .find(|course| course["id"].as_str() == Some(course_id.as_str()))
        .and_then(|course| course["name"].as_str())
        .expect("course name")
        .to_owned();

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_json(plan))
        .mount(&server)
        .await;
    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    let snapshot = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("snapshot");
    assert_eq!(snapshot.lessons[0].subject, expected);
}

#[tokio::test]
async fn api_failures_map_to_poller_source_errors() {
    for (status, expected) in [
        (401, SourceError::Unauthorized),
        (429, SourceError::RateLimited),
        (500, SourceError::Transient),
        (400, SourceError::Other),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api-programmes/SessionPlan"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        let client = StudicaClient::new(config(&server), Session::with_bearer("test-token"))
            .expect("client");
        let source = StudicaSource::new(client, "student-entity-id");
        let error = source
            .fetch(date("2026-11-16"), date("2026-11-22"))
            .await
            .expect_err("HTTP failure");
        assert_eq!(error, expected, "HTTP {status}");
    }

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("{", "application/json"))
        .mount(&server)
        .await;
    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    assert_eq!(
        source.fetch(date("2026-11-16"), date("2026-11-22")).await,
        Err(SourceError::Other)
    );
}

#[tokio::test]
async fn transport_failures_are_transient() {
    let config = ClientConfig::new("http://127.0.0.1:9/".parse().expect("URL"))
        .with_school_code("<school-code>")
        .with_timeouts(
            std::time::Duration::from_millis(100),
            std::time::Duration::from_millis(100),
        );
    let client = StudicaClient::new(config, Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    assert_eq!(
        source.fetch(date("2026-11-16"), date("2026-11-22")).await,
        Err(SourceError::Transient)
    );
}
