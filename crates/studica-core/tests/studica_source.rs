#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use studica_api::models::administration::{EmployeeName, RoomDesignation, SchoolHourEntryTime};
use studica_api::models::exams::PublishedExam;
use studica_api::models::schedule::SessionPlan;
use studica_api::{ClientConfig, Session, StudicaClient};
use studica_core::model::{EvaluationForm, ExamActivityKind, ExamType};
use studica_core::{Cache, LessonStatus, ScheduleSource, SourceError, StudicaSource};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

static NEXT_DB: AtomicU64 = AtomicU64::new(0);

const SESSION_PLAN: &str = include_str!("../../../fixtures/session-plan.json");
const CUSTOM_TITLE_PLAN: &str = include_str!("../../../fixtures/session-plan-custom-title.json");
const EMPLOYEE_NAMES: &str = include_str!("../../../fixtures/employee-names.json");
const ROOM_DESIGNATIONS: &str = include_str!("../../../fixtures/room-designations.json");
const SCHOOL_HOUR_TIMES: &str = include_str!("../../../fixtures/school-hour-entry-times.json");
const CALENDAR_EVENTS: &str = include_str!("../../../fixtures/calendar-events-plan.json");
const PUBLISHED_EXAMS: &str = include_str!("../../../fixtures/published-exams-for-student.json");

/// Every successful fetch also reads the school calendar and the published exams; tests that do
/// not exercise them serve empty arrays for `times` fetches.
async fn mount_empty_calendar_and_exams(server: &MockServer, times: u64) {
    Mock::given(method("GET"))
        .and(path("/api-school-administration/CalendarEventsPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("[]", "application/json"))
        .expect(times)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForStudent"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("[]", "application/json"))
        .expect(times)
        .mount(server)
        .await;
}

/// A file-backed cache the test can reopen, standing in for an app restart.
struct TestDb {
    path: PathBuf,
}

impl TestDb {
    fn new() -> Self {
        let sequence = NEXT_DB.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lectica-source-test-{}-{sequence}.db",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        for suffix in ["-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", self.path.display()));
        }
    }
}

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
    mount_empty_calendar_and_exams(&server, 2).await;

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
    assert!(
        first
            .lessons
            .iter()
            .any(|lesson| lesson.note.as_deref() == Some("Lorem ipsum & dolor")),
        "an HTML description loses its markup"
    );
    for (lesson, session) in first.lessons.iter().zip(&plan.sessions) {
        assert_eq!(lesson.id.0, session.session_id);
        assert_eq!(lesson.subject, session.title);
        assert_eq!(lesson.time.date(), session.date);
        assert_eq!(
            lesson.note,
            session
                .description
                .as_deref()
                .map(studica_core::html::note_text),
            "descriptions become notes, as plain text"
        );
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
    mount_empty_calendar_and_exams(&server, 1).await;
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
    mount_empty_calendar_and_exams(&server, 1).await;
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

fn plan_ids(plan: &SessionPlan) -> (Vec<String>, Vec<String>) {
    let teachers = unique_ids(
        plan.sessions
            .iter()
            .flat_map(|session| session.teacher_ids.iter().cloned()),
    );
    let hours = unique_ids(
        plan.sessions
            .iter()
            .filter_map(|session| session.school_hour_entry_id.clone()),
    );
    (teachers, hours)
}

fn employee_entries() -> Vec<(String, String)> {
    serde_json::from_str::<Vec<EmployeeName>>(EMPLOYEE_NAMES)
        .expect("employees")
        .into_iter()
        .map(|employee| (employee.id, employee.initials))
        .collect()
}

fn room_entries() -> Vec<(String, String)> {
    serde_json::from_str::<Vec<RoomDesignation>>(ROOM_DESIGNATIONS)
        .expect("rooms")
        .into_iter()
        .map(|room| (room.id, room.designation))
        .collect()
}

fn hour_entries() -> Vec<(String, Time, Time)> {
    serde_json::from_str::<Vec<SchoolHourEntryTime>>(SCHOOL_HOUR_TIMES)
        .expect("hours")
        .into_iter()
        .map(|hour| (hour.school_hour_entry_id, hour.start_time, hour.end_time))
        .collect()
}

#[tokio::test]
async fn persisted_lookups_are_reused_after_a_restart_without_lookup_requests() {
    let server = MockServer::start().await;
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("plan");
    let (teacher_ids, hour_ids) = plan_ids(&plan);

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SESSION_PLAN, "application/json"))
        .expect(2)
        .mount(&server)
        .await;
    // One request each in total: the cold run resolves the lookups, the warm run must not.
    Mock::given(method("POST"))
        .and(path("/api-school-administration/EmployeeNames"))
        .and(body_json(serde_json::json!({"employeeIds": teacher_ids})))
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
        .and(body_json(serde_json::json!(
            {"schoolHourEntryIds": hour_ids}
        )))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(SCHOOL_HOUR_TIMES, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    mount_empty_calendar_and_exams(&server, 2).await;

    let database = TestDb::new();
    let first = {
        let client = StudicaClient::new(config(&server), Session::with_bearer("test-token"))
            .expect("client");
        let cache = Cache::open(database.path()).expect("cache");
        StudicaSource::with_cache(client, "student-entity-id", cache)
            .fetch(date("2026-11-16"), date("2026-11-22"))
            .await
            .expect("cold snapshot")
    };
    let second = {
        let client = StudicaClient::new(config(&server), Session::with_bearer("test-token"))
            .expect("client");
        let cache = Cache::open(database.path()).expect("cache");
        StudicaSource::with_cache(client, "student-entity-id", cache)
            .fetch(date("2026-11-16"), date("2026-11-22"))
            .await
            .expect("warm snapshot")
    };

    assert_eq!(first, second, "the restart maps the same lessons");
    assert_eq!(first.lessons.len(), 3);
    assert!(
        !first.lessons[0].teachers.is_empty(),
        "teacher initials came from the cache, not the network"
    );
    assert!(!first.lessons[0].rooms.is_empty());
    server.verify().await;
}

#[tokio::test]
async fn stale_persisted_lookups_are_refetched_from_the_api() {
    let server = MockServer::start().await;
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("plan");
    let (teacher_ids, hour_ids) = plan_ids(&plan);

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SESSION_PLAN, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api-school-administration/EmployeeNames"))
        .and(body_json(serde_json::json!({"employeeIds": teacher_ids})))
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
        .and(body_json(serde_json::json!(
            {"schoolHourEntryIds": hour_ids}
        )))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(SCHOOL_HOUR_TIMES, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    mount_empty_calendar_and_exams(&server, 1).await;

    let database = TestDb::new();
    // A cache written long before the TTL: every lookup must be refreshed from the API once.
    let seeded_at = "2020-01-01T00:00:00"
        .parse::<DateTime>()
        .expect("seed time");
    {
        let cache = Cache::open(database.path()).expect("cache");
        cache
            .store_employees(&employee_entries(), seeded_at)
            .expect("seed employees");
        cache
            .store_rooms(&room_entries(), seeded_at)
            .expect("seed rooms");
        cache
            .store_school_hours(&hour_entries(), seeded_at)
            .expect("seed hours");
        assert_eq!(
            cache.rooms_fetched_at().expect("rooms marker"),
            Some(seeded_at)
        );
    }

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let cache = Cache::open(database.path()).expect("cache");
    let snapshot = StudicaSource::with_cache(client, "student-entity-id", cache)
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("snapshot");

    assert_eq!(snapshot.lessons.len(), 3);
    let employees: Vec<EmployeeName> = serde_json::from_str(EMPLOYEE_NAMES).expect("employees");
    let expected = unique_ids(plan.sessions[0].teacher_ids.clone())
        .iter()
        .filter_map(|id| employees.iter().find(|employee| &employee.id == id))
        .map(|employee| employee.initials.clone())
        .collect::<Vec<_>>();
    assert_eq!(snapshot.lessons[0].teachers, expected);
    server.verify().await;
}

/// A minimal session plan with one lesson in a single room.
fn single_room_plan(session_id: &str, date: &str, room_id: &str) -> String {
    serde_json::json!({
        "sessions": [{
            "sessionId": session_id,
            "date": date,
            "startTime": "08:15",
            "endTime": "09:45",
            "title": "Matematik A",
            "roomIds": [room_id],
        }],
    })
    .to_string()
}

#[tokio::test]
async fn warm_room_cache_keeps_rooms_that_enter_the_schedule_later() {
    // Poll 1 only sees room-a; a later lesson moves to room-b. Room-b is already in SQLite, so
    // it must be restored on the second poll instead of being dropped to "no room".
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .and(query_param("startDate", "2026-11-16"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            single_room_plan("session-a", "2026-11-17", "room-a"),
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .and(query_param("startDate", "2026-11-23"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            single_room_plan("session-b", "2026-11-24", "room-b"),
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    mount_empty_calendar_and_exams(&server, 2).await;

    let database = TestDb::new();
    {
        let cache = Cache::open(database.path()).expect("cache");
        cache
            .store_rooms(
                &[
                    ("room-a".to_owned(), "A101".to_owned()),
                    ("room-b".to_owned(), "B202".to_owned()),
                ],
                jiff::ZonedDateTime::now().datetime(),
            )
            .expect("seed rooms");
    }

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let cache = Cache::open(database.path()).expect("cache");
    let source = StudicaSource::with_cache(client, "student-entity-id", cache);
    let first = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("first snapshot");
    let second = source
        .fetch(date("2026-11-23"), date("2026-11-29"))
        .await
        .expect("second snapshot");

    assert_eq!(first.lessons[0].rooms, vec!["A101".to_owned()]);
    assert_eq!(
        second.lessons[0].rooms,
        vec!["B202".to_owned()],
        "a room cached before the first poll is restored on later polls"
    );
    server.verify().await;
}

#[tokio::test]
async fn malformed_sessions_are_skipped_without_failing_the_snapshot() {
    let server = MockServer::start().await;
    let plan = serde_json::json!({
        "sessions": [
            {
                "sessionId": "good-session",
                "date": "2026-11-17",
                "startTime": "08:15",
                "endTime": "09:45",
                "title": "Matematik A",
                "roomIds": [],
            },
            {
                "sessionId": "broken-session",
                "date": "2026-11-17",
                "title": "Dansk A",
                "roomIds": [],
            },
        ],
    })
    .to_string();
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(plan, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    mount_empty_calendar_and_exams(&server, 1).await;

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let snapshot = StudicaSource::new(client, "student-entity-id")
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("the malformed session must not abort the fetch");

    assert_eq!(snapshot.lessons.len(), 1);
    assert_eq!(snapshot.lessons[0].id.0, "good-session");
    server.verify().await;
}

#[tokio::test]
async fn captured_calendar_and_exams_map_into_the_snapshot() {
    let server = MockServer::start().await;
    let zone = TimeZone::get("Europe/Copenhagen").expect("timezone database");
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(zone.clone())
        .date();
    let horizon = today.saturating_add(jiff::Span::new().months(12));
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("plan");
    let (teacher_ids, hour_ids) = plan_ids(&plan);

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SESSION_PLAN, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api-school-administration/EmployeeNames"))
        .and(body_json(serde_json::json!({"employeeIds": teacher_ids})))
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
            serde_json::json!({"schoolHourEntryIds": hour_ids}),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(SCHOOL_HOUR_TIMES, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-school-administration/CalendarEventsPlan"))
        .and(query_param("startDate", "2026-11-16"))
        .and(query_param("endDate", "2026-11-22"))
        .and(query_param("entityId", "student-entity-id"))
        .and(query_param("entityType", "Student"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(CALENDAR_EVENTS, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForStudent"))
        .and(query_param("studentId", "student-entity-id"))
        .and(query_param("fromDate", today.to_string()))
        .and(query_param("toDate", horizon.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PUBLISHED_EXAMS, "application/json"))
        .expect(1)
        .mount(&server)
        .await;

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    let snapshot = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("snapshot");

    let events: Vec<studica_api::models::administration::CalendarEvent> =
        serde_json::from_str(CALENDAR_EVENTS).expect("calendar fixture");
    assert_eq!(snapshot.calendar_events.len(), events.len());
    for (mapped, wire) in snapshot.calendar_events.iter().zip(&events) {
        assert_eq!(mapped.id.0, wire.calendar_event_id);
        assert_eq!(mapped.title, wire.title);
        assert_eq!(mapped.start_date, wire.start_date);
        assert_eq!(mapped.end_date, wire.end_date);
    }

    let exams: Vec<PublishedExam> = serde_json::from_str(PUBLISHED_EXAMS).expect("exam fixture");
    assert_eq!(snapshot.exams.len(), exams.len());
    for (mapped, wire) in snapshot.exams.iter().zip(&exams) {
        assert_eq!(mapped.id.0, wire.exam_team_id);
        assert_eq!(mapped.activities.len(), wire.activities.len());
        assert!(mapped.examination_rooms.is_empty());
        assert!(mapped.preparation_rooms.is_empty());
        for (activity, wire_activity) in mapped.activities.iter().zip(&wire.activities) {
            assert_eq!(
                activity.time.start,
                wire_activity
                    .start_time
                    .to_zoned_datetime(zone.clone())
                    .datetime()
            );
            assert_eq!(
                activity.time.end,
                wire_activity
                    .end_time
                    .to_zoned_datetime(zone.clone())
                    .datetime()
            );
        }
    }
    assert_eq!(snapshot.exams[0].subject, plan.subject_courses[1].name);
    // Unresolved subjects stay empty instead of showing their opaque IDs.
    assert_eq!(snapshot.exams[1].subject, "");
    assert_eq!(snapshot.exams[2].subject, "");
    assert_eq!(snapshot.exams[3].subject, "");
    server.verify().await;
}

#[tokio::test]
async fn exam_rooms_resolve_through_the_room_lookups_and_unknown_values_are_dropped() {
    let server = MockServer::start().await;
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("plan");
    let course = &plan.subject_courses[0];
    let subject_id = &course.external_subject_ids[0];
    let mut plan_value: serde_json::Value = serde_json::from_str(SESSION_PLAN).expect("plan JSON");
    plan_value["sessions"] = serde_json::json!([]);
    let rooms: Vec<RoomDesignation> = serde_json::from_str(ROOM_DESIGNATIONS).expect("rooms");
    let room_id = rooms[0].id.clone();
    let room_designation = rooms[0].designation.clone();

    // Synthetic exams: the capture only ever returned empty room id lists, so the join is
    // exercised here with ids taken from the captured lookup fixture.
    let exams_json = serde_json::json!([
        {
            "examTeamId": "exam-team-1",
            "subjectId": subject_id,
            "examType": "Exam",
            "evaluationForm": "Oral",
            "examinationRoomIds": [room_id, "unresolved-room"],
            "preparationRoomIds": [room_id],
            "activities": [
                {
                    "activityType": "Exam",
                    "startTime": "2026-11-18T08:00:00Z",
                    "endTime": "2026-11-18T09:00:00Z"
                },
                {
                    "activityType": "FromTheFuture",
                    "startTime": "2026-11-19T10:00:00Z",
                    "endTime": "2026-11-19T10:30:00Z"
                }
            ]
        },
        {
            "examTeamId": "exam-team-2",
            "examType": "Exam",
            "evaluationForm": "Written",
            "preparationRoomIds": [room_id],
            "activities": []
        },
        {
            "examTeamId": "exam-team-3",
            "examType": "FromTheFuture",
            "evaluationForm": "FromTheFuture",
            "activities": [
                {
                    "activityType": "Exam",
                    "startTime": "2026-11-20T08:00:00Z",
                    "endTime": "2026-11-20T09:00:00Z"
                }
            ]
        },
        {
            "examTeamId": "exam-team-4",
            "subjectCourseId": course.id,
            "examType": "InternalTest",
            "evaluationForm": "Written",
            "activities": [
                {
                    "activityType": "Exam",
                    "startTime": "2026-11-21T08:00:00Z",
                    "endTime": "2026-11-21T09:00:00Z"
                }
            ]
        }
    ]);

    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_json(plan_value))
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
    Mock::given(method("GET"))
        .and(path("/api-school-administration/CalendarEventsPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("[]", "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForStudent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(exams_json))
        .expect(1)
        .mount(&server)
        .await;

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    let snapshot = source
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("snapshot");

    assert_eq!(
        snapshot.exams.len(),
        3,
        "the exam without scheduled activities is dropped"
    );
    let exam = &snapshot.exams[0];
    assert_eq!(exam.id.0, "exam-team-1");
    assert_eq!(exam.subject, course.name);
    assert_eq!(exam.exam_type, ExamType::Exam);
    assert_eq!(exam.evaluation_form, EvaluationForm::Oral);
    assert_eq!(
        exam.examination_rooms,
        vec![room_designation.clone()],
        "an unresolved room id is dropped, not shown"
    );
    assert_eq!(exam.preparation_rooms, vec![room_designation]);
    assert_eq!(exam.activities.len(), 2);
    assert_eq!(exam.activities[0].kind, ExamActivityKind::Exam);
    assert_eq!(exam.activities[1].kind, ExamActivityKind::Unknown);

    let unknown = &snapshot.exams[1];
    assert_eq!(unknown.id.0, "exam-team-3");
    assert!(unknown.subject.is_empty());
    assert_eq!(unknown.exam_type, ExamType::Unknown);
    assert_eq!(unknown.evaluation_form, EvaluationForm::Unknown);
    assert!(unknown.examination_rooms.is_empty());
    assert!(unknown.preparation_rooms.is_empty());

    let internal = &snapshot.exams[2];
    assert_eq!(internal.id.0, "exam-team-4");
    assert_eq!(
        internal.subject, course.name,
        "the subject course id resolves to the course name"
    );
    assert_eq!(internal.exam_type, ExamType::InternalTest);
    assert_eq!(internal.evaluation_form, EvaluationForm::Written);
    server.verify().await;
}

#[tokio::test]
async fn an_unknown_room_does_not_refetch_the_room_table_within_one_process() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            single_room_plan("session-a", "2026-11-17", "room-missing-from-table"),
            "application/json",
        ))
        .expect(2)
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
    mount_empty_calendar_and_exams(&server, 2).await;

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let source = StudicaSource::new(client, "student-entity-id");
    for _ in 0..2 {
        let snapshot = source
            .fetch(date("2026-11-16"), date("2026-11-22"))
            .await
            .expect("snapshot");
        assert!(snapshot.lessons[0].rooms.is_empty());
    }
    server.verify().await;
}

#[tokio::test]
async fn a_recently_fetched_persisted_room_table_is_trusted_after_a_restart() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            single_room_plan("session-a", "2026-11-17", "room-missing-from-table"),
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-school-administration/RoomDesignations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(ROOM_DESIGNATIONS, "application/json"),
        )
        .expect(0)
        .mount(&server)
        .await;
    mount_empty_calendar_and_exams(&server, 1).await;

    let database = TestDb::new();
    {
        // An earlier run fetched the whole table moments ago; the room was not in it.
        let cache = Cache::open(database.path()).expect("cache");
        let now = jiff::ZonedDateTime::now()
            .with_time_zone(TimeZone::get("Europe/Copenhagen").expect("zone"))
            .datetime();
        cache.store_rooms(&room_entries(), now).expect("seed rooms");
    }

    let client =
        StudicaClient::new(config(&server), Session::with_bearer("test-token")).expect("client");
    let cache = Cache::open(database.path()).expect("cache");
    let snapshot = StudicaSource::with_cache(client, "student-entity-id", cache)
        .fetch(date("2026-11-16"), date("2026-11-22"))
        .await
        .expect("snapshot");
    assert!(snapshot.lessons[0].rooms.is_empty());
    server.verify().await;
}
