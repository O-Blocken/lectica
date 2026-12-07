//! SessionPlan and its embedded course/programme DTOs.

use jiff::civil::{Date, Time};
use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::temporal::{deserialize_date, deserialize_optional_time};
use super::{Endpoint, null_default, string_or_number};

const SESSION_PLAN: &str = "/api-programmes/SessionPlan";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityType {
    Student,
    Room,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlanQuery<'a> {
    pub start_date: Date,
    pub end_date: Date,
    pub entity_id: &'a str,
    pub entity_type: EntityType,
}

impl<'a> SessionPlanQuery<'a> {
    pub fn new(
        start_date: Date,
        end_date: Date,
        entity_id: &'a str,
        entity_type: EntityType,
    ) -> Self {
        Self {
            start_date,
            end_date,
            entity_id,
            entity_type,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlan {
    #[serde(default, deserialize_with = "null_default")]
    pub educational_programmes: Vec<EducationalProgramme>,
    #[serde(default, deserialize_with = "null_default")]
    pub sessions: Vec<Session>,
    #[serde(default, deserialize_with = "null_default")]
    pub subject_courses: Vec<SubjectCourse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    #[serde(default, deserialize_with = "null_default")]
    pub absence_registered: bool,
    pub session_id: String,
    #[serde(deserialize_with = "deserialize_date")]
    pub date: Date,
    #[serde(default, deserialize_with = "deserialize_optional_time")]
    pub start_time: Option<Time>,
    #[serde(default, deserialize_with = "deserialize_optional_time")]
    pub end_time: Option<Time>,
    #[serde(default)]
    pub school_hour_entry_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub title: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub is_cancelled: bool,
    #[serde(default, deserialize_with = "null_default")]
    pub room_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub teacher_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub subject_course_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub educational_programme_ids: Vec<String>,
    #[serde(default, deserialize_with = "string_or_number")]
    pub session_entity_type: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub session_norm: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectCourse {
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub designation: String,
    #[serde(default)]
    pub default_educational_programme_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub external_subject_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EducationalProgramme {
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub designation: String,
}

pub(crate) fn session_plan_endpoint(
    query: SessionPlanQuery<'_>,
) -> Endpoint<'_, SessionPlanQuery<'_>> {
    Endpoint::new(SESSION_PLAN, Method::GET, SESSION_PLAN).with_query(query)
}
