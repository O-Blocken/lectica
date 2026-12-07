//! `POST /api/StudentAssignments`: the per-class assignment list with hand-in groups.
//!
//! The request is a multipart form (`params` + `file`) whose `params` JSON carries the class ids
//! quoted with literal single quotes exactly as the web app sends them.

use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::common::{TeamsAttachment, TeamsGrade, TeamsHandin, TeamsPerson, TeamsTopic};
use crate::models::Endpoint;
use crate::models::null_default;

const STUDENT_ASSIGNMENTS: &str = "/api/StudentAssignments";

/// Multipart part name carrying the JSON request body.
pub const PARAMS_PART: &str = "params";
/// Multipart part name of the trailing `file` part the web app always sends as `null`.
pub const FILE_PART: &str = "file";
/// The literal `null` body of the `file` part.
pub const FILE_PART_BODY: &str = "null";

/// The `params` JSON of the StudentAssignments request.
#[derive(Debug, Clone, Serialize)]
pub struct StudentAssignmentsBody<'a> {
    #[serde(rename = "actionType")]
    pub action_type: &'static str,
    #[serde(rename = "classIds")]
    pub class_ids: &'a [String],
    pub groupid: &'static str,
    pub startdate: &'a str,
    pub enddate: &'a str,
}

impl StudentAssignmentsBody<'_> {
    /// The `actionType` value the web app sends for the student assignment list.
    pub const ACTION: &'static str = "Get";

    /// Wraps one class id in the literal single quotes the web app sends.
    pub fn quoted_class_id(id: &str) -> String {
        format!("'{id}'")
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StudentAssignmentsResponse {
    #[serde(
        default,
        rename = "Classwithassignments",
        deserialize_with = "null_default"
    )]
    pub class_with_assignments: Vec<ClassWithAssignments>,
    /// The current student's own group summary for the last requested assignment, if any.
    #[serde(default)]
    pub group: Option<AssignmentGroup>,
    #[serde(default, rename = "isArchived")]
    pub is_archived: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ClassWithAssignments {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, rename = "displayName", deserialize_with = "null_default")]
    pub display_name: String,
    #[serde(default, rename = "isDeleted", deserialize_with = "null_default")]
    pub is_deleted: bool,
    #[serde(default, rename = "externalId")]
    pub external_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub topics: Vec<TeamsTopic>,
    #[serde(default, rename = "Assignment", deserialize_with = "null_default")]
    pub assignments: Vec<Assignment>,
    #[serde(default, deserialize_with = "null_default")]
    pub students: Vec<TeamsPerson>,
    #[serde(default, deserialize_with = "null_default")]
    pub teachers: Vec<TeamsPerson>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Assignment {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub title: String,
    #[serde(default, rename = "contentText", deserialize_with = "null_default")]
    pub content_text: String,
    #[serde(default, rename = "classId", deserialize_with = "null_default")]
    pub class_id: String,
    #[serde(default, rename = "dueDate")]
    pub due_date: Option<String>,
    #[serde(default, rename = "dueTime")]
    pub due_time: Option<String>,
    #[serde(default, rename = "publishedDate")]
    pub published_date: Option<String>,
    #[serde(default, rename = "dateTimeCreated")]
    pub date_time_created: Option<String>,
    #[serde(
        default,
        rename = "assignmentStatus",
        deserialize_with = "null_default"
    )]
    pub assignment_status: i64,
    #[serde(
        default,
        rename = "previousAssignmentStatus",
        deserialize_with = "null_default"
    )]
    pub previous_assignment_status: i64,
    #[serde(default, rename = "lessonEventId")]
    pub lesson_event_id: Option<String>,
    #[serde(
        default,
        rename = "isLessonConnected",
        deserialize_with = "null_default"
    )]
    pub is_lesson_connected: bool,
    #[serde(
        default,
        rename = "isImportantAssignment",
        deserialize_with = "null_default"
    )]
    pub is_important_assignment: bool,
    #[serde(default, rename = "hardDeadline", deserialize_with = "null_default")]
    pub hard_deadline: bool,
    #[serde(default, rename = "handinType", deserialize_with = "null_default")]
    pub handin_type: i64,
    #[serde(default, rename = "gradeType", deserialize_with = "null_default")]
    pub grade_type: i64,
    #[serde(default, rename = "type", deserialize_with = "null_default")]
    pub kind: i64,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default, rename = "createdById")]
    pub created_by_id: Option<String>,
    #[serde(default, rename = "updatedById")]
    pub updated_by_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub attachments: Vec<TeamsAttachment>,
    #[serde(default, deserialize_with = "null_default")]
    pub groups: Vec<AssignmentGroup>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AssignmentGroup {
    #[serde(default, rename = "groupId", deserialize_with = "null_default")]
    pub group_id: String,
    #[serde(default, rename = "groupTitle")]
    pub group_title: Option<String>,
    #[serde(default, rename = "GroupStatus", deserialize_with = "null_default")]
    pub group_status: i64,
    #[serde(
        default,
        rename = "groupHandinStatus",
        deserialize_with = "null_default"
    )]
    pub group_handin_status: i64,
    #[serde(default, rename = "dateTimeAssigned")]
    pub date_time_assigned: Option<String>,
    #[serde(default, rename = "gradeAssigned")]
    pub grade_assigned: Option<TeamsGrade>,
    #[serde(default, rename = "studentHandin")]
    pub student_handin: Option<TeamsHandin>,
    #[serde(default, rename = "teacherFeedback")]
    pub teacher_feedback: Option<TeamsHandin>,
    #[serde(default, rename = "isLockedForHandin")]
    pub is_locked_for_handin: Option<bool>,
    #[serde(default, deserialize_with = "null_default")]
    pub students: Vec<TeamsPerson>,
}

pub(crate) fn student_assignments_endpoint() -> Endpoint<'static, ()> {
    Endpoint::new(STUDENT_ASSIGNMENTS, Method::POST, STUDENT_ASSIGNMENTS)
}
