//! DTOs shared between the Teams endpoints: people, terms, topics, attachments, hand-ins, grades.

use serde::{Deserialize, Serialize};
use std::fmt;

use super::{assignments::Assignment, homework::HomeWork};
use crate::models::null_default;

macro_rules! redacted_debug {
    ($type:ty) => {
        impl fmt::Debug for $type {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($type), "(<redacted>)"))
            }
        }
    };
}

/// A person as the Teams API echoes it (student roster, teacher list, hand-in groups).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TeamsPerson {
    #[serde(
        default,
        rename = "displayName",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub display_name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, rename = "isDeleted", deserialize_with = "null_default")]
    pub is_deleted: bool,
    #[serde(default, rename = "startDate", skip_serializing_if = "Option::is_none")]
    pub start_date: Option<String>,
    #[serde(
        default,
        rename = "userPrincipalName",
        skip_serializing_if = "Option::is_none"
    )]
    pub user_principal_name: Option<String>,
}
redacted_debug!(TeamsPerson);

/// A school term attached to a class.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TeamsTerm {
    #[serde(
        default,
        rename = "displayName",
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    #[serde(default, rename = "endDate", skip_serializing_if = "Option::is_none")]
    pub end_date: Option<String>,
    #[serde(
        default,
        rename = "externalId",
        skip_serializing_if = "Option::is_none"
    )]
    pub external_id: Option<String>,
    #[serde(default, rename = "startDate", skip_serializing_if = "Option::is_none")]
    pub start_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
}

/// A teaching topic ("forløb") on a class.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TeamsTopic {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub title: String,
    #[serde(default, rename = "classId", skip_serializing_if = "Option::is_none")]
    pub class_id: Option<String>,
    #[serde(default, rename = "startDate", skip_serializing_if = "Option::is_none")]
    pub start_date: Option<String>,
    #[serde(default, rename = "endDate", skip_serializing_if = "Option::is_none")]
    pub end_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(
        default,
        rename = "topicStatus",
        skip_serializing_if = "Option::is_none"
    )]
    pub topic_status: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channelid: Option<String>,
    #[serde(
        default,
        rename = "primaryDescription",
        skip_serializing_if = "Option::is_none"
    )]
    pub primary_description: Option<String>,
    #[serde(
        default,
        rename = "secondaryDescription",
        skip_serializing_if = "Option::is_none"
    )]
    pub secondary_description: Option<String>,
    #[serde(
        default,
        rename = "specialFocusDescription",
        skip_serializing_if = "Option::is_none"
    )]
    pub special_focus_description: Option<String>,
    #[serde(
        default,
        rename = "refClassId",
        skip_serializing_if = "Option::is_none"
    )]
    pub ref_class_id: Option<String>,
    #[serde(default, rename = "refId", skip_serializing_if = "Option::is_none")]
    pub ref_id: Option<String>,
}

/// A file attached to an assignment, hand-in, feedback or homework.
///
/// `url` values are download links the app must never persist or log; the field exists so callers
/// can open an attachment, not to be stored.
#[derive(Clone, PartialEq, Default, Deserialize)]
pub struct TeamsAttachment {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, rename = "fileName", deserialize_with = "null_default")]
    pub file_name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<String>,
    #[serde(default, rename = "resourceType")]
    pub resource_type: Option<String>,
    #[serde(default)]
    pub size: Option<f64>,
}

/// A hand-in or teacher-feedback record on an assignment group.
/// `PartialEq` only: attachments carry `f64` sizes.
#[derive(Clone, PartialEq, Default, Deserialize)]
pub struct TeamsHandin {
    #[serde(default, rename = "dateTime")]
    pub date_time: Option<String>,
    /// Observed as `LastDateTime` on StudentAssignments groups and `lastDateTime` on Topic.
    #[serde(default, rename = "LastDateTime", alias = "lastDateTime")]
    pub last_date_time: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub comment: String,
    #[serde(default, rename = "teacherNote", deserialize_with = "null_default")]
    pub teacher_note: String,
    #[serde(default, rename = "isDraft")]
    pub is_draft: Option<bool>,
    #[serde(default, rename = "isSelfSubmission")]
    pub is_self_submission: Option<bool>,
    #[serde(default, deserialize_with = "null_default")]
    pub attachments: Vec<TeamsAttachment>,
}

/// A grade posted on an assignment group.
#[derive(Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct TeamsGrade {
    #[serde(default)]
    pub grade: Option<i64>,
    #[serde(default, rename = "gradeType")]
    pub grade_type: Option<i64>,
}

redacted_debug!(TeamsAttachment);
redacted_debug!(TeamsHandin);
redacted_debug!(TeamsGrade);

/// A calendar/lesson event (inside Topic bundles and the `Events` list).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct TeamsEvent {
    #[serde(default, rename = "Id", deserialize_with = "null_default")]
    pub id: String,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default, rename = "isCancelled", deserialize_with = "null_default")]
    pub is_cancelled: bool,
    #[serde(default)]
    pub start: Option<TeamsWhen>,
    #[serde(default)]
    pub end: Option<TeamsWhen>,
}

/// The `start`/`end` envelope of a calendar event.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct TeamsWhen {
    #[serde(default, rename = "dateTime")]
    pub date_time: Option<String>,
    #[serde(default, rename = "timeZone")]
    pub time_zone: Option<String>,
}

/// The per-topic bundle the Topic endpoint returns: the topic plus everything attached to it.
/// `PartialEq` only: attachments carry `f64` sizes.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct TopicBundle {
    #[serde(default)]
    pub topic: Option<TeamsTopic>,
    #[serde(default, deserialize_with = "null_default")]
    pub assignments: Vec<Assignment>,
    #[serde(default, deserialize_with = "null_default")]
    pub homeworks: Vec<HomeWork>,
    #[serde(default, deserialize_with = "null_default")]
    pub lessons: Vec<TeamsEvent>,
    #[serde(
        default,
        rename = "connectedLessons",
        deserialize_with = "null_default"
    )]
    pub connected_lessons: i64,
    #[serde(
        default,
        rename = "connectedHomeworks",
        deserialize_with = "null_default"
    )]
    pub connected_homeworks: i64,
    #[serde(default, rename = "connectedAssignmentsImTime")]
    pub connected_assignments_im_time: Option<String>,
    #[serde(default, rename = "topicSession")]
    pub topic_session: Option<String>,
    #[serde(default, rename = "tempStartDate")]
    pub temp_start_date: Option<String>,
    #[serde(default, rename = "tempEndDate")]
    pub temp_end_date: Option<String>,
}
