//! `POST /api/CalandersFunction`: calendar window with per-class homework lists.
//!
//! The web misspells the endpoint "Calanders"; the wire name is kept verbatim. The request is a
//! plain JSON body that echoes the student's classes (same [`TeamsClass`](super::classes::TeamsClass)
//! objects StudentOperation returned).

use reqwest::Method;
use serde::{Deserialize, Serialize};
use std::fmt;

use super::common::{TeamsAttachment, TeamsPerson, TeamsTopic};
use crate::models::Endpoint;
use crate::models::null_default;

const CALENDARS_FUNCTION: &str = "/api/CalandersFunction";

/// `RequestType` value the web app sends for the lesson/homework window.
pub const REQUEST_TYPE_LESSONS_BY_PAGING: &str = "LessonsByPaging";

#[derive(Clone, Serialize)]
pub struct MemberInfo<'a> {
    pub id: &'a str,
}

impl fmt::Debug for MemberInfo<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MemberInfo(<redacted>)")
    }
}

/// Privacy-minimal class shape echoed in the CalandersFunction request.
/// Roster and teacher identities are intentionally excluded.
#[derive(Debug, Clone, Serialize)]
pub struct CalendarsClass<'a> {
    pub id: &'a str,
    #[serde(rename = "displayName", skip_serializing_if = "str::is_empty")]
    pub display_name: &'a str,
    #[serde(rename = "docType", skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<&'a str>,
    #[serde(rename = "parentId", skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<&'a str>,
    #[serde(rename = "externalId", skip_serializing_if = "Option::is_none")]
    pub external_id: Option<&'a str>,
    #[serde(
        rename = "studicaSubjectCourseId",
        skip_serializing_if = "Option::is_none"
    )]
    pub studica_subject_course_id: Option<&'a str>,
    #[serde(
        rename = "StudicaExpectedImmersionTime",
        skip_serializing_if = "Option::is_none"
    )]
    pub expected_immersion_time: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<&'a super::common::TeamsTerm>,
    pub topics: &'a [super::common::TeamsTopic],
}

/// The CalandersFunction request body.
#[derive(Debug, Clone, Serialize)]
pub struct CalendarsRequest<'a> {
    #[serde(rename = "RequestType")]
    pub request_type: &'static str,
    #[serde(rename = "Memberinfo")]
    pub memberinfo: MemberInfo<'a>,
    #[serde(rename = "ClassIds")]
    pub class_ids: &'a [CalendarsClass<'a>],
    #[serde(rename = "StartDateTime")]
    pub start_date_time: &'a str,
    #[serde(rename = "EndDateTime")]
    pub end_date_time: &'a str,
    #[serde(rename = "PrefrencesStartDate")]
    pub preferences_start_date: &'a str,
    #[serde(rename = "PrefrencesEndDate")]
    pub preferences_end_date: &'a str,
    #[serde(rename = "IsEventCountEnabled")]
    pub is_event_count_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CalendarsResponse {
    #[serde(
        default,
        rename = "ClassesWithHomeWorks",
        deserialize_with = "null_default"
    )]
    pub classes_with_homeworks: Vec<ClassWithHomeworks>,
    #[serde(default, rename = "EventCount", deserialize_with = "null_default")]
    pub event_count: Vec<EventCountEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EventCountEntry {
    #[serde(default, deserialize_with = "null_default")]
    pub classid: String,
    #[serde(default, deserialize_with = "null_default")]
    pub count: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ClassWithHomeworks {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, rename = "displayName", deserialize_with = "null_default")]
    pub display_name: String,
    #[serde(default, rename = "parentId")]
    pub parent_id: Option<String>,
    #[serde(default, rename = "externalId")]
    pub external_id: Option<String>,
    #[serde(default, rename = "channelId")]
    pub channel_id: Option<String>,
    #[serde(default, rename = "HomeWorks", deserialize_with = "null_default")]
    pub home_works: Vec<HomeWork>,
    #[serde(
        default,
        rename = "completedHomeworks",
        deserialize_with = "null_default"
    )]
    pub completed_homeworks: Vec<CompletedHomework>,
    #[serde(default, deserialize_with = "null_default")]
    pub topics: Vec<TeamsTopic>,
    #[serde(default, deserialize_with = "null_default")]
    pub teachers: Vec<TeamsPerson>,
    #[serde(default, deserialize_with = "null_default")]
    pub students: Vec<TeamsPerson>,
}

/// One homework entry. `id` is observed both as a string and as `null`; when it is absent the
/// caller must fall back to `lesson_event_id` or its own stable derivation.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HomeWork {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default, rename = "LessonEventId")]
    pub lesson_event_id: Option<String>,
    #[serde(default, rename = "lessonDue")]
    pub lesson_due: Option<String>,
    #[serde(
        default,
        rename = "isCompletedHomework",
        deserialize_with = "null_default"
    )]
    pub is_completed_homework: bool,
    #[serde(default, rename = "IsPlannedLesson", deserialize_with = "null_default")]
    pub is_planned_lesson: bool,
    #[serde(default, deserialize_with = "null_default")]
    pub deleted: bool,
    #[serde(default, rename = "homeWorkStatus", deserialize_with = "null_default")]
    pub home_work_status: i64,
    #[serde(default, deserialize_with = "null_default")]
    pub description: String,
    #[serde(default, rename = "topicIDName")]
    pub topic_id_name: Option<TopicIdName>,
    #[serde(default, deserialize_with = "null_default")]
    pub attachments: Vec<TeamsAttachment>,
    #[serde(default, deserialize_with = "null_default")]
    pub citations: Vec<HomeworkCitation>,
    #[serde(default, rename = "createdDate")]
    pub created_date: Option<String>,
    #[serde(default, rename = "updatedDate")]
    pub updated_date: Option<String>,
    #[serde(default, rename = "createdById")]
    pub created_by_id: Option<String>,
    #[serde(default, rename = "updatedById")]
    pub updated_by_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct TopicIdName {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct HomeworkCitation {
    #[serde(default, deserialize_with = "null_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub description: String,
    #[serde(default, deserialize_with = "null_default")]
    pub pages: String,
    #[serde(
        default,
        rename = "isSecondaryMaterial",
        deserialize_with = "null_default"
    )]
    pub is_secondary_material: bool,
}

/// Per-class record of which homeworks the current student has completed.
#[derive(Clone, PartialEq, Eq, Default, Deserialize)]
pub struct CompletedHomework {
    #[serde(default, rename = "homeworkId", deserialize_with = "null_default")]
    pub homework_id: String,
    #[serde(default, rename = "studentIds", deserialize_with = "null_default")]
    pub student_ids: Vec<String>,
}

impl fmt::Debug for CompletedHomework {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CompletedHomework(<redacted>)")
    }
}

pub(crate) fn calendars_endpoint() -> Endpoint<'static, ()> {
    Endpoint::new(CALENDARS_FUNCTION, Method::POST, CALENDARS_FUNCTION)
}
