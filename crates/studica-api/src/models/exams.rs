//! Published exams (XPRS basis) and their embedded activity DTOs.
//!
//! Two endpoints share the record shape: exams published for a student and exams published for
//! a room. Captured responses are bare JSON arrays; the room variant was only captured as an
//! empty array, so every field below tolerates absence like the rest of the models here.

use jiff::Timestamp;
use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::temporal::deserialize_timestamp;
use super::{Endpoint, null_default, string_or_number};

const PUBLISHED_EXAMS_FOR_STUDENT: &str = "/api-xprs-basis/PublishedExamsForStudent";
const PUBLISHED_EXAMS_FOR_ROOM: &str = "/api-xprs-basis/PublishedExamsForRoom";

/// One published exam with the schedule slots (`activities`) it consists of.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedExam {
    pub exam_team_id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub subject_id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub subject_course_id: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub exam_type: String,
    #[serde(default, deserialize_with = "string_or_number")]
    pub evaluation_form: String,
    #[serde(default, deserialize_with = "null_default")]
    pub examination_room_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub preparation_room_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub activities: Vec<ExamActivity>,
}

/// One scheduled slot of an exam, e.g. the written part or the oral part.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamActivity {
    #[serde(default, deserialize_with = "string_or_number")]
    pub activity_type: String,
    #[serde(deserialize_with = "deserialize_timestamp")]
    pub start_time: Timestamp,
    #[serde(deserialize_with = "deserialize_timestamp")]
    pub end_time: Timestamp,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedExamsForStudentQuery<'a> {
    pub student_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_date: Option<jiff::civil::Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_date: Option<jiff::civil::Date>,
}

impl<'a> PublishedExamsForStudentQuery<'a> {
    pub fn new(student_id: &'a str) -> Self {
        Self {
            student_id,
            from_date: None,
            to_date: None,
        }
    }

    /// Restricts the request to exams scheduled within the inclusive date window.
    pub fn within(mut self, from: jiff::civil::Date, to: jiff::civil::Date) -> Self {
        self.from_date = Some(from);
        self.to_date = Some(to);
        self
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedExamsForRoomQuery<'a> {
    pub room_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_date: Option<jiff::civil::Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_date: Option<jiff::civil::Date>,
}

impl<'a> PublishedExamsForRoomQuery<'a> {
    pub fn new(room_id: &'a str) -> Self {
        Self {
            room_id,
            from_date: None,
            to_date: None,
        }
    }

    /// Restricts the request to exams scheduled within the inclusive date window.
    pub fn within(mut self, from: jiff::civil::Date, to: jiff::civil::Date) -> Self {
        self.from_date = Some(from);
        self.to_date = Some(to);
        self
    }
}

pub(crate) fn published_exams_for_student_endpoint(
    query: PublishedExamsForStudentQuery<'_>,
) -> Endpoint<'_, PublishedExamsForStudentQuery<'_>> {
    Endpoint::new(
        PUBLISHED_EXAMS_FOR_STUDENT,
        Method::GET,
        PUBLISHED_EXAMS_FOR_STUDENT,
    )
    .with_query(query)
}

pub(crate) fn published_exams_for_room_endpoint(
    query: PublishedExamsForRoomQuery<'_>,
) -> Endpoint<'_, PublishedExamsForRoomQuery<'_>> {
    Endpoint::new(
        PUBLISHED_EXAMS_FOR_ROOM,
        Method::GET,
        PUBLISHED_EXAMS_FOR_ROOM,
    )
    .with_query(query)
}
