#![allow(clippy::expect_used)]

use jiff::civil::{Date, time};
use studica_api::models::administration::{
    CalendarEvent, CalendarEventsPlanQuery, EmployeeName, RoomDesignation, SchoolHourEntryTime,
};
use studica_api::models::exams::{
    PublishedExam, PublishedExamsForRoomQuery, PublishedExamsForStudentQuery,
};
use studica_api::models::permission::{AuthorizationClaims, AvailableSchool};
use studica_api::models::schedule::{EntityType, SessionPlan, SessionPlanQuery};
use studica_api::models::student::StudentProfile;
use studica_api::{ClientConfig, Session, StudicaClient};
use wiremock::matchers::{body_json, header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION_PLAN: &str = include_str!("../../../fixtures/session-plan.json");
const CUSTOM_TITLE_PLAN: &str = include_str!("../../../fixtures/session-plan-custom-title.json");
const EMPLOYEE_NAMES: &str = include_str!("../../../fixtures/employee-names.json");
const ROOM_DESIGNATIONS: &str = include_str!("../../../fixtures/room-designations.json");
const SCHOOL_HOUR_TIMES: &str = include_str!("../../../fixtures/school-hour-entry-times.json");
const AUTHORIZATION_CLAIMS: &str = include_str!("../../../fixtures/authorization-claims.json");
const AVAILABLE_SCHOOLS: &str = include_str!("../../../fixtures/available-schools.json");
const STUDENT_PROFILE: &str = include_str!("../../../fixtures/student-profile.json");
const CALENDAR_EVENTS: &str = include_str!("../../../fixtures/calendar-events-plan.json");
const PUBLISHED_EXAMS: &str = include_str!("../../../fixtures/published-exams-for-student.json");
const PUBLISHED_EXAMS_FOR_ROOM: &str =
    include_str!("../../../fixtures/published-exams-for-room.json");

fn date(value: &str) -> Date {
    value.parse().expect("fixture date")
}

fn client(server: &MockServer) -> StudicaClient {
    StudicaClient::new(
        ClientConfig::new(server.uri().parse().expect("mock URL"))
            .with_school_code("<school-code>"),
        Session::with_bearer("test-access-token"),
    )
    .expect("client builds")
}

#[test]
fn captured_fixtures_deserialize_with_typed_dates_times_and_defaults() {
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("SessionPlan fixture");
    assert_eq!(plan.sessions.len(), 3);
    assert!(plan.sessions[0].start_time.is_none());
    assert!(plan.sessions[0].school_hour_entry_id.is_some());
    assert_eq!(plan.sessions[1].start_time, Some(time(8, 0, 0, 0)));
    assert_eq!(plan.sessions[1].end_time, Some(time(16, 0, 0, 0)));
    assert!(plan.sessions[1].school_hour_entry_id.is_none());
    assert!(plan.sessions[2].is_cancelled);
    assert_eq!(plan.subject_courses.len(), 2);
    assert!(
        plan.sessions
            .iter()
            .all(|session| !session.session_id.is_empty())
    );
    assert!(
        plan.sessions
            .iter()
            .all(|session| session.session_entity_type == "Session")
    );

    let custom: SessionPlan =
        serde_json::from_str(CUSTOM_TITLE_PLAN).expect("custom title fixture");
    assert!(
        custom.sessions[0]
            .custom_title
            .as_deref()
            .is_some_and(|title| !title.is_empty())
    );

    let employees: Vec<EmployeeName> = serde_json::from_str(EMPLOYEE_NAMES).expect("employees");
    let rooms: Vec<RoomDesignation> = serde_json::from_str(ROOM_DESIGNATIONS).expect("rooms");
    let hours: Vec<SchoolHourEntryTime> = serde_json::from_str(SCHOOL_HOUR_TIMES).expect("hours");
    assert_eq!(employees.len(), 2);
    assert_eq!(rooms.len(), 1);
    assert_eq!(hours.len(), 2);
    assert_eq!(
        (hours[0].start_time, hours[0].end_time),
        (time(13, 30, 0, 0), time(14, 15, 0, 0))
    );

    let claims: AuthorizationClaims = serde_json::from_str(AUTHORIZATION_CLAIMS).expect("claims");
    assert_eq!(claims.school_code, "<school-code>");
    let schools: Vec<AvailableSchool> = serde_json::from_str(AVAILABLE_SCHOOLS).expect("schools");
    assert_eq!(schools[0].school_name, "School Example");
    let profile: StudentProfile = serde_json::from_str(STUDENT_PROFILE).expect("profile");
    assert!(!profile.id.is_empty());
    assert_eq!(profile.school_code, "<school-code>");
}

#[test]
fn volatile_fields_default_but_required_session_identity_is_enforced() {
    let plan: SessionPlan = serde_json::from_str(
        r#"{"sessions":[{"sessionId":"session-1","date":"2026-11-16"}],"futureField":true}"#,
    )
    .expect("optional fields default");
    let session = &plan.sessions[0];
    assert_eq!(session.title, "");
    assert!(session.teacher_ids.is_empty());
    assert!(!session.is_cancelled);
    assert_eq!(session.start_time, None);

    // A full `HH:MM:SS` time is accepted as well as the observed `HH:MM`.
    let plan: SessionPlan = serde_json::from_str(
        r#"{"sessions":[{"sessionId":"session-1","date":"2026-11-16","startTime":"08:15:30"}]}"#,
    )
    .expect("seconds-precision time");
    assert_eq!(plan.sessions[0].start_time, Some(time(8, 15, 30, 0)));

    let error = serde_json::from_str::<SessionPlan>(r#"{"sessions":[{"date":"2026-11-16"}]}"#)
        .expect_err("sessionId is required");
    assert!(!error.to_string().contains("session-1"));
}

#[tokio::test]
async fn typed_calls_use_observed_paths_queries_bodies_and_headers() {
    let server = MockServer::start().await;
    let plan: SessionPlan = serde_json::from_str(SESSION_PLAN).expect("plan");
    let teacher_ids: Vec<String> = plan
        .sessions
        .iter()
        .flat_map(|session| session.teacher_ids.iter().cloned())
        .collect();
    let hour_ids: Vec<String> = plan
        .sessions
        .iter()
        .filter_map(|session| session.school_hour_entry_id.clone())
        .collect();

    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(AVAILABLE_SCHOOLS, "application/json"),
        )
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AuthorizationClaims"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(AUTHORIZATION_CLAIMS, "application/json"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-students/StudentProfileForStudent"))
        .and(query_param("studentId", "student-entity-id"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(STUDENT_PROFILE, "application/json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .and(query_param("startDate", "2026-11-16"))
        .and(query_param("endDate", "2026-11-22"))
        .and(query_param("entityId", "student-entity-id"))
        .and(query_param("entityType", "Student"))
        .and(header(
            "authorization",
            format!("Bearer {}", "test-access-token"),
        ))
        .and(header("x-selected-schoolcode", "<school-code>"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SESSION_PLAN, "application/json"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api-school-administration/EmployeeNames"))
        .and(body_json(
            serde_json::json!({"employeeIds": teacher_ids.clone()}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(EMPLOYEE_NAMES, "application/json"))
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
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-school-administration/RoomDesignations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(ROOM_DESIGNATIONS, "application/json"),
        )
        .mount(&server)
        .await;

    let client = client(&server);
    let schools = client.available_schools().await.expect("schools");
    assert_eq!(schools.len(), 1);
    client.available_schools().await.expect("schools again");
    assert_eq!(
        client
            .authorization_claims()
            .await
            .expect("claims")
            .school_code,
        "<school-code>"
    );
    let profile = client
        .student_profile_for_student("student-entity-id")
        .await
        .expect("profile");
    assert!(!profile.id.is_empty());

    let fetched = client
        .session_plan(SessionPlanQuery::new(
            date("2026-11-16"),
            date("2026-11-22"),
            "student-entity-id",
            EntityType::Student,
        ))
        .await
        .expect("session plan");
    assert_eq!(fetched.sessions.len(), 3);
    assert_eq!(
        client
            .employee_names(&teacher_ids)
            .await
            .expect("employees")
            .len(),
        2
    );
    assert_eq!(
        client
            .school_hour_entry_times(&hour_ids)
            .await
            .expect("hours")
            .len(),
        2
    );
    assert_eq!(client.room_designations().await.expect("rooms").len(), 1);

    let requests = server.received_requests().await.expect("requests");
    let correlation_ids: Vec<String> = requests
        .iter()
        .filter(|request| request.url.path() == "/api-permission-management/AvailableSchools")
        .map(|request| {
            request
                .headers
                .get("x-correlation-id")
                .expect("correlation header")
                .to_str()
                .expect("UUID header")
                .to_owned()
        })
        .collect();
    assert_eq!(correlation_ids.len(), 2);
    assert_ne!(correlation_ids[0], correlation_ids[1]);
    assert!(
        correlation_ids
            .iter()
            .all(|value| uuid::Uuid::parse_str(value).is_ok())
    );
    server.verify().await;
}

#[test]
fn calendar_and_exam_fixtures_deserialize_with_typed_dates_and_timestamps() {
    let events: Vec<CalendarEvent> = serde_json::from_str(CALENDAR_EVENTS).expect("calendar");
    assert_eq!(events.len(), 6);
    assert!(
        events
            .iter()
            .all(|event| !event.calendar_event_id.is_empty())
    );
    assert!(
        events
            .iter()
            .all(|event| event.start_date <= event.end_date)
    );
    assert!(events.iter().any(|event| !event.title.is_empty()));
    assert!(events.iter().all(|event| !event.entity_id.is_empty()));

    let exams: Vec<PublishedExam> = serde_json::from_str(PUBLISHED_EXAMS).expect("exams");
    assert_eq!(exams.len(), 4);
    for exam in &exams {
        assert!(!exam.exam_team_id.is_empty());
        assert!(!exam.activities.is_empty());
        for activity in &exam.activities {
            assert!(activity.start_time < activity.end_time);
        }
    }
    assert!(exams.iter().any(|exam| exam.evaluation_form == "Oral"));
    assert!(exams.iter().any(|exam| exam.evaluation_form == "Written"));
    assert!(exams.iter().any(|exam| exam.exam_type == "Exam"));
    assert!(exams.iter().any(|exam| exam.exam_type == "InternalTest"));

    // The captured room query only ever returned an empty array.
    let room_exams: Vec<PublishedExam> =
        serde_json::from_str(PUBLISHED_EXAMS_FOR_ROOM).expect("room exams");
    assert!(room_exams.is_empty());
}

#[tokio::test]
async fn calendar_and_exam_calls_use_observed_paths_queries_and_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api-school-administration/CalendarEventsPlan"))
        .and(query_param("startDate", "2026-12-07"))
        .and(query_param("endDate", "2026-12-13"))
        .and(query_param("entityId", "student-entity-id"))
        .and(query_param("entityType", "Student"))
        .and(header(
            "authorization",
            format!("Bearer {}", "test-access-token"),
        ))
        .and(header("x-selected-schoolcode", "<school-code>"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(CALENDAR_EVENTS, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForStudent"))
        .and(query_param("studentId", "student-entity-id"))
        .and(query_param("fromDate", "2026-12-07"))
        .and(query_param("toDate", "2026-12-13"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PUBLISHED_EXAMS, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    // The un-windowed form observed in the capture sends the student id only.
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForStudent"))
        .and(query_param("studentId", "student-entity-id"))
        .and(query_param_is_missing("fromDate"))
        .and(query_param_is_missing("toDate"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(PUBLISHED_EXAMS_FOR_ROOM, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForRoom"))
        .and(query_param("roomId", "room-entity-id"))
        .and(query_param("fromDate", "2026-12-07"))
        .and(query_param("toDate", "2026-12-13"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(PUBLISHED_EXAMS_FOR_ROOM, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = client(&server);
    let events = client
        .calendar_events_plan(CalendarEventsPlanQuery::new(
            date("2026-12-07"),
            date("2026-12-13"),
            "student-entity-id",
            EntityType::Student,
        ))
        .await
        .expect("calendar events");
    assert_eq!(events.len(), 6);

    let exams = client
        .published_exams_for_student(
            PublishedExamsForStudentQuery::new("student-entity-id")
                .within(date("2026-12-07"), date("2026-12-13")),
        )
        .await
        .expect("exams for student");
    assert_eq!(exams.len(), 4);

    let all = client
        .published_exams_for_student(PublishedExamsForStudentQuery::new("student-entity-id"))
        .await
        .expect("exams without window");
    assert!(all.is_empty());

    let room = client
        .published_exams_for_room(
            PublishedExamsForRoomQuery::new("room-entity-id")
                .within(date("2026-12-07"), date("2026-12-13")),
        )
        .await
        .expect("exams for room");
    assert!(room.is_empty());

    server.verify().await;
}
