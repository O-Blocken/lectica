//! `POST /api/StudentOperation` and `POST /api/ClassFunction`: the class bootstrap.
//!
//! StudentOperation returns every class of the school year (with rosters and topics) for a fixed
//! `entityId` marker; ClassFunction re-queries the same class objects for one window. The shared
//! [`TeamsClass`] DTO is deserialized from both responses; CalandersFunction uses a separate
//! privacy-minimal class request shape without roster or teacher identities.

use reqwest::Method;
use serde::{Deserialize, Serialize};
use std::fmt;

use super::assignments::Assignment;
use super::common::{TeamsPerson, TeamsTerm, TeamsTopic};
use super::homework::HomeWork;
use crate::models::Endpoint;
use crate::models::null_default;

const STUDENT_OPERATION: &str = "/api/StudentOperation";
const CLASS_FUNCTION: &str = "/api/ClassFunction";

/// The fixed `entityId` marker the web app sends to StudentOperation. It is a constant of the
/// app (not a student identifier); captures show it verbatim.
pub const STUDILY_SCHEDULE_ENTITY_ID: &str = "Studily.Schedule";

/// `actionType` value the web app sends to ClassFunction.
pub const CLASS_FUNCTION_ACTION: &str = "GetByStartDateEndDate";

/// The StudentOperation request body.
#[derive(Debug, Clone, Serialize)]
pub struct StudentOperationBody<'a> {
    #[serde(rename = "entityId")]
    pub entity_id: &'a str,
    pub startdate: &'a str,
    pub enddate: &'a str,
    pub classids: &'a [String],
    #[serde(rename = "totalClassIds")]
    pub total_class_ids: &'a [String],
}

/// The ClassFunction request body.
#[derive(Debug, Clone, Serialize)]
pub struct ClassFunctionBody<'a> {
    #[serde(rename = "actionType")]
    pub action_type: &'static str,
    #[serde(rename = "currentUserId")]
    pub current_user_id: &'a str,
    pub classes: &'a [TeamsClass],
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StudentOperationResponse {
    #[serde(
        default,
        rename = "classesAndStudents",
        deserialize_with = "null_default"
    )]
    pub classes_and_students: Vec<TeamsClass>,
    #[serde(default, rename = "totalClassIds", deserialize_with = "null_default")]
    pub total_class_ids: Vec<TeamsClass>,
    /// The school term(s) the classes belong to (`totalTerm` on the wire), i.e. the school-year
    /// range. The sibling `Term` key was `null` in the capture and is not consumed.
    #[serde(default, rename = "totalTerm", deserialize_with = "null_default")]
    pub total_term: Vec<TeamsTerm>,
    #[serde(default, rename = "UserProfile")]
    pub user_profile: Option<UserProfile>,
    /// `EventCount` is a bare integer here (and a list on CalandersFunction).
    #[serde(default, rename = "EventCount")]
    pub event_count: Option<i64>,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct UserProfile {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, rename = "displayName", deserialize_with = "null_default")]
    pub display_name: String,
    #[serde(default, rename = "schoolCode", deserialize_with = "null_default")]
    pub school_code: String,
    #[serde(default, rename = "SchoolSessionStartDate")]
    pub school_session_start_date: Option<String>,
    #[serde(default, rename = "SchoolSessionEndDate")]
    pub school_session_end_date: Option<String>,
    #[serde(default, rename = "isTeacher", deserialize_with = "null_default")]
    pub is_teacher: bool,
    #[serde(default, rename = "primaryRole")]
    pub primary_role: Option<String>,
    #[serde(default, rename = "userPrincipalName")]
    pub user_principal_name: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
}

impl fmt::Debug for UserProfile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("UserProfile(<redacted>)")
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ClassFunctionResponse {
    #[serde(
        default,
        rename = "ClassTopicsAssignments",
        deserialize_with = "null_default"
    )]
    pub class_topics_assignments: Vec<TeamsClass>,
}

/// One class ("team") with its roster, topics and, in responses, its assignments and homeworks.
///
/// `TeamsClass` is the response DTO for class bootstrap data; ClassFunction/Topic retain the
/// captured echoed shape. CalandersFunction uses [`super::homework::CalendarsClass`] instead.
/// `PartialEq` only: assignments carry attachment sizes as `f64`.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TeamsClass {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(
        default,
        rename = "displayName",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub display_name: String,
    #[serde(default, rename = "docType", skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default, rename = "parentId", skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(
        default,
        rename = "externalId",
        skip_serializing_if = "Option::is_none"
    )]
    pub external_id: Option<String>,
    #[serde(
        default,
        rename = "studicaSubjectCourseId",
        skip_serializing_if = "Option::is_none"
    )]
    pub studica_subject_course_id: Option<String>,
    #[serde(
        default,
        rename = "StudicaExpectedImmersionTime",
        skip_serializing_if = "Option::is_none"
    )]
    pub studica_expected_immersion_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<TeamsTerm>,
    #[serde(
        default,
        rename = "isDeleted",
        deserialize_with = "null_default",
        skip_serializing
    )]
    pub is_deleted: bool,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub topics: Vec<TeamsTopic>,
    #[serde(
        default,
        deserialize_with = "null_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub students: Vec<TeamsPerson>,
    #[serde(default, deserialize_with = "null_default", skip_serializing)]
    pub teachers: Vec<TeamsPerson>,
    #[serde(
        default,
        rename = "Assignment",
        deserialize_with = "null_default",
        skip_serializing
    )]
    pub assignments: Vec<Assignment>,
    #[serde(
        default,
        rename = "HomeWorks",
        deserialize_with = "null_default",
        skip_serializing
    )]
    pub home_works: Vec<HomeWork>,
}

impl fmt::Debug for TeamsClass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TeamsClass(<redacted>)")
    }
}

pub(crate) fn student_operation_endpoint() -> Endpoint<'static, ()> {
    Endpoint::new(STUDENT_OPERATION, Method::POST, STUDENT_OPERATION)
}

pub(crate) fn class_function_endpoint() -> Endpoint<'static, ()> {
    Endpoint::new(CLASS_FUNCTION, Method::POST, CLASS_FUNCTION)
}
