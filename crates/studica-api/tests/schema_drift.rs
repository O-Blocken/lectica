#![allow(clippy::expect_used)]

use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use studica_api::models::administration::{
    CalendarEvent, EmployeeName, RoomDesignation, SchoolHourEntryTime,
};
use studica_api::models::exams::{ExamActivity, PublishedExam};
use studica_api::models::permission::{AuthorizationClaims, AvailableSchool, UserRole};
use studica_api::models::schedule::{
    EducationalProgramme, EntityType, Session, SessionPlan, SubjectCourse,
};
use studica_api::models::student::StudentProfile;
use studica_api::models::teams::analytics::AnalyticsResponse;
use studica_api::models::teams::assignments::StudentAssignmentsResponse;
use studica_api::models::teams::classes::{ClassFunctionResponse, StudentOperationResponse};
use studica_api::models::teams::homework::CalendarsResponse;
use studica_api::models::teams::topics::TopicResponse;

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

fn parse_fixture(raw: &str) -> Value {
    serde_json::from_str(raw).expect("valid fixture JSON")
}

fn strip_optional_keys(obj: &mut Map<String, Value>, required: &[&str]) {
    obj.retain(|key, _| required.contains(&key.as_str()));
}

fn nullify_optional_keys(obj: &mut Map<String, Value>, optional: &[&str]) {
    for &key in optional {
        obj.insert(key.to_owned(), Value::Null);
    }
}

fn inject_unknown_keys(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                inject_unknown_keys(child);
            }
            map.insert(
                "futureUnknownString".to_owned(),
                json!("synthetic-extra-value"),
            );
            map.insert("futureUnknownNull".to_owned(), Value::Null);
            map.insert(
                "futureUnknownObject".to_owned(),
                json!({"nested": [1, true, "extra"]}),
            );
        }
        Value::Array(items) => {
            for item in items {
                inject_unknown_keys(item);
            }
        }
        _ => {}
    }
}

fn assert_array_items_tolerate_drift<T: DeserializeOwned>(
    fixture: &str,
    required: &[&str],
    optional: &[&str],
) -> (Vec<T>, Vec<T>, Vec<T>) {
    let base = parse_fixture(fixture);

    let mut missing = base.clone();
    for item in missing.as_array_mut().expect("fixture array") {
        strip_optional_keys(item.as_object_mut().expect("item object"), required);
    }
    let parsed_missing: Vec<T> =
        serde_json::from_value(missing).expect("deserialize with optional fields missing");

    let mut nulled = base.clone();
    for item in nulled.as_array_mut().expect("fixture array") {
        nullify_optional_keys(item.as_object_mut().expect("item object"), optional);
    }
    let parsed_nulled: Vec<T> =
        serde_json::from_value(nulled).expect("deserialize with optional fields null");

    let mut extra = base;
    inject_unknown_keys(&mut extra);
    let parsed_extra: Vec<T> =
        serde_json::from_value(extra).expect("deserialize with extra unknown keys");

    (parsed_missing, parsed_nulled, parsed_extra)
}

#[test]
fn employee_name_tolerates_missing_null_and_unknown_fields() {
    let (missing, nulled, extra) = assert_array_items_tolerate_drift::<EmployeeName>(
        EMPLOYEE_NAMES,
        &["id"],
        &["givenName", "initials", "surname"],
    );
    assert_eq!(missing.len(), 2);
    assert!(
        missing
            .iter()
            .all(|e| e.given_name.is_empty() && e.initials.is_empty() && e.surname.is_empty())
    );
    assert_eq!(nulled, missing);
    assert_eq!(extra.len(), 2);
}

#[test]
fn room_designation_tolerates_missing_null_and_unknown_fields() {
    let (missing, nulled, extra) = assert_array_items_tolerate_drift::<RoomDesignation>(
        ROOM_DESIGNATIONS,
        &["id"],
        &["designation", "departmentIds"],
    );
    assert_eq!(missing.len(), 1);
    assert!(missing[0].designation.is_empty());
    assert!(missing[0].department_ids.is_empty());
    assert_eq!(nulled, missing);
    assert_eq!(extra.len(), 1);
}

#[test]
fn school_hour_entry_time_tolerates_missing_null_and_unknown_fields() {
    let (missing, nulled, extra) = assert_array_items_tolerate_drift::<SchoolHourEntryTime>(
        SCHOOL_HOUR_TIMES,
        &["schoolHourEntryId", "startTime", "endTime"],
        &["module"],
    );
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().all(|entry| entry.module == 0));
    assert_eq!(nulled, missing);
    assert_eq!(extra.len(), 2);
}

#[test]
fn available_school_tolerates_missing_null_and_unknown_fields() {
    let (missing, nulled, extra) = assert_array_items_tolerate_drift::<AvailableSchool>(
        AVAILABLE_SCHOOLS,
        &[],
        &["schoolCode", "schoolName"],
    );
    assert_eq!(missing.len(), 1);
    assert!(missing[0].school_code.is_empty());
    assert!(missing[0].school_name.is_empty());
    assert_eq!(nulled, missing);
    assert_eq!(extra.len(), 1);
}

#[test]
fn authorization_claims_and_user_role_tolerate_missing_null_and_unknown_fields() {
    let base = parse_fixture(AUTHORIZATION_CLAIMS);

    // Top-level missing optional fields -> empty object.
    let mut missing = base.clone();
    strip_optional_keys(missing.as_object_mut().expect("claims object"), &[]);
    let parsed_missing: AuthorizationClaims =
        serde_json::from_value(missing).expect("claims with missing fields");
    assert!(parsed_missing.permissions.is_empty());
    assert!(parsed_missing.roles.is_empty());
    assert!(parsed_missing.school_code.is_empty());
    assert!(parsed_missing.subject_id.is_empty());
    assert!(parsed_missing.user_roles.is_empty());

    // Top-level null optional fields.
    let mut nulled = base.clone();
    nullify_optional_keys(
        nulled.as_object_mut().expect("claims object"),
        &[
            "permissions",
            "roles",
            "schoolCode",
            "subjectId",
            "userRoles",
        ],
    );
    let parsed_nulled: AuthorizationClaims =
        serde_json::from_value(nulled).expect("claims with null fields");
    assert_eq!(parsed_nulled, parsed_missing);

    // Nested UserRole missing and null optional fields.
    let mut nested_missing = base.clone();
    for role in nested_missing["userRoles"]
        .as_array_mut()
        .expect("userRoles array")
    {
        strip_optional_keys(role.as_object_mut().expect("role object"), &[]);
    }
    let parsed_nested_missing: AuthorizationClaims =
        serde_json::from_value(nested_missing).expect("claims with empty userRoles");
    assert_eq!(parsed_nested_missing.user_roles.len(), 3);
    assert!(
        parsed_nested_missing
            .user_roles
            .iter()
            .all(|role| role.entity_id.is_empty() && role.role_name.is_empty())
    );

    let mut nested_nulled = base.clone();
    for role in nested_nulled["userRoles"]
        .as_array_mut()
        .expect("userRoles array")
    {
        nullify_optional_keys(
            role.as_object_mut().expect("role object"),
            &["entityId", "roleName"],
        );
    }
    let parsed_nested_nulled: AuthorizationClaims =
        serde_json::from_value(nested_nulled).expect("claims with nulled userRoles");
    assert_eq!(
        parsed_nested_nulled.user_roles,
        parsed_nested_missing.user_roles
    );

    // Direct UserRole with extra unknown keys.
    let mut role_extra = base["userRoles"][0].clone();
    inject_unknown_keys(&mut role_extra);
    let _: UserRole = serde_json::from_value(role_extra).expect("UserRole with extra keys");

    // Full claims with extra unknown keys everywhere.
    let mut extra = base;
    inject_unknown_keys(&mut extra);
    let parsed_extra: AuthorizationClaims =
        serde_json::from_value(extra).expect("claims with extra keys");
    assert_eq!(parsed_extra.user_roles.len(), 3);
}

#[test]
fn student_profile_tolerates_missing_null_and_unknown_fields() {
    let base = parse_fixture(STUDENT_PROFILE);

    let mut missing = base.clone();
    strip_optional_keys(missing.as_object_mut().expect("profile object"), &["id"]);
    let parsed_missing: StudentProfile =
        serde_json::from_value(missing).expect("profile with missing schoolCode");
    assert!(parsed_missing.school_code.is_empty());

    let mut nulled = base.clone();
    nullify_optional_keys(
        nulled.as_object_mut().expect("profile object"),
        &["schoolCode"],
    );
    let parsed_nulled: StudentProfile =
        serde_json::from_value(nulled).expect("profile with null schoolCode");
    assert_eq!(parsed_nulled, parsed_missing);

    let mut extra = base;
    inject_unknown_keys(&mut extra);
    let parsed_extra: StudentProfile =
        serde_json::from_value(extra).expect("profile with extra keys");
    assert_eq!(parsed_extra.id, parsed_missing.id);
}

fn assert_session_plan_tolerates_drift(fixture: &str) {
    let base = parse_fixture(fixture);

    // 1. Top-level SessionPlan optional fields missing and null.
    let mut top_missing = base.clone();
    strip_optional_keys(top_missing.as_object_mut().expect("plan object"), &[]);
    let parsed_top_missing: SessionPlan =
        serde_json::from_value(top_missing).expect("SessionPlan with missing top-level fields");
    assert!(parsed_top_missing.sessions.is_empty());
    assert!(parsed_top_missing.subject_courses.is_empty());
    assert!(parsed_top_missing.educational_programmes.is_empty());

    let mut top_nulled = base.clone();
    nullify_optional_keys(
        top_nulled.as_object_mut().expect("plan object"),
        &["educationalProgrammes", "sessions", "subjectCourses"],
    );
    let parsed_top_nulled: SessionPlan =
        serde_json::from_value(top_nulled).expect("SessionPlan with null top-level fields");
    assert_eq!(parsed_top_nulled, parsed_top_missing);

    // 2. Nested Session, SubjectCourse, EducationalProgramme with missing optional fields.
    let session_optional = [
        "absenceRegistered",
        "startTime",
        "endTime",
        "schoolHourEntryId",
        "title",
        "customTitle",
        "description",
        "isCancelled",
        "roomIds",
        "teacherIds",
        "subjectCourseIds",
        "educationalProgrammeIds",
        "sessionEntityType",
        "sessionNorm",
    ];
    let course_optional = [
        "name",
        "designation",
        "defaultEducationalProgrammeId",
        "externalSubjectIds",
    ];
    let programme_optional = ["name", "designation"];

    let mut nested_missing = base.clone();
    for session in nested_missing["sessions"].as_array_mut().expect("sessions") {
        strip_optional_keys(
            session.as_object_mut().expect("session"),
            &["sessionId", "date"],
        );
    }
    for course in nested_missing["subjectCourses"]
        .as_array_mut()
        .expect("subjectCourses")
    {
        strip_optional_keys(course.as_object_mut().expect("course"), &["id"]);
    }
    for programme in nested_missing["educationalProgrammes"]
        .as_array_mut()
        .expect("educationalProgrammes")
    {
        strip_optional_keys(programme.as_object_mut().expect("programme"), &["id"]);
    }
    let parsed_nested_missing: SessionPlan = serde_json::from_value(nested_missing)
        .expect("SessionPlan with missing nested optional fields");

    // 3. Nested Session, SubjectCourse, EducationalProgramme with explicit null optional fields.
    let mut nested_nulled = base.clone();
    for session in nested_nulled["sessions"].as_array_mut().expect("sessions") {
        nullify_optional_keys(session.as_object_mut().expect("session"), &session_optional);
    }
    for course in nested_nulled["subjectCourses"]
        .as_array_mut()
        .expect("subjectCourses")
    {
        nullify_optional_keys(course.as_object_mut().expect("course"), &course_optional);
    }
    for programme in nested_nulled["educationalProgrammes"]
        .as_array_mut()
        .expect("educationalProgrammes")
    {
        nullify_optional_keys(
            programme.as_object_mut().expect("programme"),
            &programme_optional,
        );
    }
    let parsed_nested_nulled: SessionPlan = serde_json::from_value(nested_nulled)
        .expect("SessionPlan with null nested optional fields");
    assert_eq!(parsed_nested_nulled, parsed_nested_missing);

    // 4. Extra unknown keys at every nesting level.
    let mut extra = base.clone();
    inject_unknown_keys(&mut extra);
    let parsed_extra: SessionPlan =
        serde_json::from_value(extra).expect("SessionPlan with extra unknown keys");
    let baseline: SessionPlan = serde_json::from_value(base).expect("baseline SessionPlan");
    assert_eq!(parsed_extra, baseline);

    // 5. Direct deserialization of nested DTOs with extra keys.
    let mut session_json = parse_fixture(fixture)["sessions"][0].clone();
    inject_unknown_keys(&mut session_json);
    let _: Session = serde_json::from_value(session_json).expect("Session with extra keys");

    let mut course_json = parse_fixture(fixture)["subjectCourses"][0].clone();
    inject_unknown_keys(&mut course_json);
    let _: SubjectCourse =
        serde_json::from_value(course_json).expect("SubjectCourse with extra keys");

    let mut programme_json = parse_fixture(fixture)["educationalProgrammes"][0].clone();
    inject_unknown_keys(&mut programme_json);
    let _: EducationalProgramme =
        serde_json::from_value(programme_json).expect("EducationalProgramme with extra keys");
}

#[test]
fn session_plan_fixtures_tolerate_missing_null_and_unknown_fields() {
    assert_session_plan_tolerates_drift(SESSION_PLAN);
    assert_session_plan_tolerates_drift(CUSTOM_TITLE_PLAN);
}

#[test]
fn entity_type_deserializes_known_variants() {
    assert_eq!(
        serde_json::from_str::<EntityType>(r#""Student""#).expect("Student"),
        EntityType::Student
    );
    assert_eq!(
        serde_json::from_str::<EntityType>(r#""Room""#).expect("Room"),
        EntityType::Room
    );
}

#[test]
fn session_tolerates_numeric_session_norm() {
    for (raw, expected) in [
        (json!(1), "1"),
        (json!(-2), "-2"),
        (json!(1.5), "1.5"),
        (json!("0.75"), "0.75"),
        (Value::Null, ""),
    ] {
        let mut session = parse_fixture(SESSION_PLAN)["sessions"][0].clone();
        session["sessionNorm"] = raw;
        let parsed: Session =
            serde_json::from_value(session).expect("Session with numeric or null sessionNorm");
        assert_eq!(parsed.session_norm, expected);
    }
}

#[test]
fn calendar_event_tolerates_missing_null_and_unknown_fields() {
    let (missing, nulled, extra) = assert_array_items_tolerate_drift::<CalendarEvent>(
        CALENDAR_EVENTS,
        &["calendarEventId", "startDate", "endDate"],
        &["title", "entityId"],
    );
    assert_eq!(missing.len(), 6);
    assert!(
        missing
            .iter()
            .all(|event| event.title.is_empty() && event.entity_id.is_empty())
    );
    assert_eq!(nulled, missing);
    assert_eq!(extra.len(), 6);
}

#[test]
fn published_exam_tolerates_missing_null_and_unknown_fields() {
    let (missing, nulled, extra) = assert_array_items_tolerate_drift::<PublishedExam>(
        PUBLISHED_EXAMS,
        &["examTeamId", "activities"],
        &[
            "subjectId",
            "subjectCourseId",
            "examType",
            "evaluationForm",
            "examinationRoomIds",
            "preparationRoomIds",
        ],
    );
    assert_eq!(missing.len(), 4);
    assert!(missing.iter().all(|exam| {
        exam.subject_id.is_empty()
            && exam.subject_course_id.is_empty()
            && exam.exam_type.is_empty()
            && exam.evaluation_form.is_empty()
            && exam.examination_room_ids.is_empty()
            && exam.preparation_room_ids.is_empty()
    }));
    assert_eq!(nulled, missing);
    assert_eq!(extra.len(), 4);

    // A missing activities list defaults to no scheduled slots instead of failing.
    let base = parse_fixture(PUBLISHED_EXAMS);
    let mut no_activities = base.clone();
    for exam in no_activities.as_array_mut().expect("exam array") {
        strip_optional_keys(exam.as_object_mut().expect("exam object"), &["examTeamId"]);
    }
    let parsed_no_activities: Vec<PublishedExam> =
        serde_json::from_value(no_activities).expect("exams without activities");
    assert!(
        parsed_no_activities
            .iter()
            .all(|exam| exam.activities.is_empty())
    );

    // Nested activities tolerate missing/null optional keys and extra unknown keys.
    let mut nested_missing = base.clone();
    for exam in nested_missing.as_array_mut().expect("exam array") {
        for activity in exam["activities"].as_array_mut().expect("activities array") {
            strip_optional_keys(
                activity.as_object_mut().expect("activity object"),
                &["startTime", "endTime"],
            );
        }
    }
    let parsed_nested_missing: Vec<PublishedExam> =
        serde_json::from_value(nested_missing).expect("activities without optional fields");
    assert!(
        parsed_nested_missing
            .iter()
            .flat_map(|exam| &exam.activities)
            .all(|activity: &ExamActivity| activity.activity_type.is_empty())
    );

    let mut nested_nulled = base.clone();
    for exam in nested_nulled.as_array_mut().expect("exam array") {
        for activity in exam["activities"].as_array_mut().expect("activities array") {
            nullify_optional_keys(
                activity.as_object_mut().expect("activity object"),
                &["activityType"],
            );
        }
    }
    let parsed_nested_nulled: Vec<PublishedExam> =
        serde_json::from_value(nested_nulled).expect("activities with null activityType");
    assert_eq!(
        parsed_nested_nulled
            .iter()
            .flat_map(|exam| &exam.activities)
            .collect::<Vec<_>>(),
        parsed_nested_missing
            .iter()
            .flat_map(|exam| &exam.activities)
            .collect::<Vec<_>>()
    );

    let mut activity_extra = base[0]["activities"][0].clone();
    inject_unknown_keys(&mut activity_extra);
    let _: ExamActivity = serde_json::from_value(activity_extra).expect("activity with extra keys");
}

// --- Teams surface (studicamsteamapi) ---------------------------------------------

const TEAMS_ASSIGNMENTS: &str = include_str!("../../../fixtures/teams-student-assignments.json");
const TEAMS_CALENDARS: &str = include_str!("../../../fixtures/teams-calendars.json");
const TEAMS_TOPICS: &str = include_str!("../../../fixtures/teams-topics.json");
const TEAMS_TOPICS_LIST: &str = include_str!("../../../fixtures/teams-topics-list.json");
const TEAMS_STUDENT_OPERATION: &str =
    include_str!("../../../fixtures/teams-student-operation.json");
const TEAMS_CLASS_FUNCTION: &str = include_str!("../../../fixtures/teams-class-function.json");
const TEAMS_STATISTICS: &str = include_str!("../../../fixtures/teams-statistics.json");

/// Removes every key at every level: every field must then fall back to its default.
fn strip_all_keys(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                strip_all_keys(child);
            }
            map.clear();
        }
        Value::Array(items) => {
            for item in items {
                strip_all_keys(item);
            }
        }
        _ => {}
    }
}

/// Nulls every scalar member of every object at every level: `null_default` fields must fall
/// back to their default. Scalar items inside arrays keep their type (JSON arrays of scalars
/// are not observed as `null` items on the wire).
fn null_all_leaves(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                match child {
                    Value::Object(_) | Value::Array(_) => null_all_leaves(child),
                    leaf => *leaf = Value::Null,
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if matches!(item, Value::Object(_) | Value::Array(_)) {
                    null_all_leaves(item);
                }
            }
        }
        _ => {}
    }
}

fn assert_teams_fixture_tolerates_drift<T: DeserializeOwned>(fixture: &str) {
    let base = parse_fixture(fixture);

    let mut missing = base.clone();
    strip_all_keys(&mut missing);
    serde_json::from_value::<T>(missing).expect("deserialize with every field missing");

    let mut nulled = base.clone();
    null_all_leaves(&mut nulled);
    serde_json::from_value::<T>(nulled).expect("deserialize with every field nulled");

    let mut extra = base;
    inject_unknown_keys(&mut extra);
    serde_json::from_value::<T>(extra).expect("deserialize with extra unknown keys");
}

#[test]
fn teams_student_assignments_tolerate_missing_null_and_unknown_fields() {
    assert_teams_fixture_tolerates_drift::<StudentAssignmentsResponse>(TEAMS_ASSIGNMENTS);
}

#[test]
fn teams_calendars_tolerate_missing_null_and_unknown_fields() {
    assert_teams_fixture_tolerates_drift::<CalendarsResponse>(TEAMS_CALENDARS);
}

#[test]
fn teams_topics_tolerate_missing_null_and_unknown_fields_in_both_shapes() {
    assert_teams_fixture_tolerates_drift::<TopicResponse>(TEAMS_TOPICS);
    assert_teams_fixture_tolerates_drift::<TopicResponse>(TEAMS_TOPICS_LIST);
}

#[test]
fn teams_class_bootstrap_tolerate_missing_null_and_unknown_fields() {
    assert_teams_fixture_tolerates_drift::<StudentOperationResponse>(TEAMS_STUDENT_OPERATION);
    assert_teams_fixture_tolerates_drift::<ClassFunctionResponse>(TEAMS_CLASS_FUNCTION);
}

#[test]
fn teams_statistics_tolerate_missing_null_and_unknown_fields() {
    assert_teams_fixture_tolerates_drift::<AnalyticsResponse>(TEAMS_STATISTICS);
}
