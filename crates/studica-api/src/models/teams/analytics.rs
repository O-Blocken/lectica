//! `POST /api/StudentStatisticalAnalytics`: per-class grade and absence statistics.

use reqwest::Method;
use serde::{Deserialize, Serialize};
use std::fmt;

use crate::models::Endpoint;
use crate::models::null_default;

const STUDENT_STATISTICAL_ANALYTICS: &str = "/api/StudentStatisticalAnalytics";

/// `ActionType` value the web app sends for the student statistics.
pub const ANALYTICS_ACTION_GET: &str = "Get";

macro_rules! redacted_debug {
    ($type:ty) => {
        impl fmt::Debug for $type {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!(stringify!($type), "(<redacted>)"))
            }
        }
    };
}

/// The StudentStatisticalAnalytics request body. `classIds` is one comma-separated string whose
/// ids are wrapped in literal single quotes, exactly as the web app builds it.
#[derive(Clone, Serialize)]
pub struct AnalyticsRequest<'a> {
    #[serde(rename = "ActionType")]
    pub action_type: &'static str,
    #[serde(rename = "currentUserId")]
    pub current_user_id: &'a str,
    #[serde(rename = "classIds")]
    pub class_ids: &'a str,
    #[serde(rename = "classStartDate")]
    pub class_start_date: &'a str,
    #[serde(rename = "classEndDate")]
    pub class_end_date: &'a str,
}

impl fmt::Debug for AnalyticsRequest<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AnalyticsRequest(<redacted>)")
    }
}

impl AnalyticsRequest<'_> {
    /// Builds the quoted, comma-separated `classIds` string from plain class ids.
    pub fn join_class_ids(ids: &[String]) -> String {
        ids.iter()
            .map(|id| format!("'{id}'"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct AnalyticsResponse {
    #[serde(default, rename = "avgGrades", deserialize_with = "null_default")]
    pub avg_grades: i64,
    #[serde(default, rename = "sumImmersionTime")]
    pub sum_immersion_time: Option<String>,
    #[serde(default, rename = "totalAbsensePercentage")]
    pub total_absense_percentage: Option<f64>,
    #[serde(
        default,
        rename = "totalAbsenseRegistrations",
        deserialize_with = "null_default"
    )]
    pub total_absense_registrations: i64,
    #[serde(
        default,
        rename = "totalPartialAbsense",
        deserialize_with = "null_default"
    )]
    pub total_partial_absense: i64,
    #[serde(
        default,
        rename = "totalAssignments",
        deserialize_with = "null_default"
    )]
    pub total_assignments: i64,
    #[serde(
        default,
        rename = "studentStatsticalModels",
        deserialize_with = "null_default"
    )]
    pub student_statstical_models: Vec<StudentStatisticalModel>,
    #[serde(
        default,
        rename = "studentGradeDetails",
        deserialize_with = "null_default"
    )]
    pub student_grade_details: Vec<StudentGradeDetail>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct StudentStatisticalModel {
    #[serde(default, rename = "classId", deserialize_with = "null_default")]
    pub class_id: String,
    #[serde(default, rename = "className", deserialize_with = "null_default")]
    pub class_name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub subject: String,
    #[serde(default, rename = "studentId", deserialize_with = "null_default")]
    pub student_id: String,
    #[serde(default, rename = "avgGrades", deserialize_with = "null_default")]
    pub avg_grades: i64,
    #[serde(default, rename = "sumOfGrades", deserialize_with = "null_default")]
    pub sum_of_grades: i64,
    #[serde(
        default,
        rename = "assignmentsCount",
        deserialize_with = "null_default"
    )]
    pub assignments_count: i64,
    #[serde(
        default,
        rename = "studentNoHandinCount",
        deserialize_with = "null_default"
    )]
    pub student_no_handin_count: i64,
    /// Observed as both int and float.
    #[serde(default, deserialize_with = "null_default")]
    pub handin: f64,
    #[serde(default, rename = "expectedImmersionTime")]
    pub expected_immersion_time: Option<String>,
    #[serde(default, rename = "allSubjectGrades")]
    pub all_subject_grades: Option<String>,
    #[serde(default, rename = "allSubjectsHandin")]
    pub all_subjects_handin: Option<String>,
    #[serde(default, rename = "studicaSubjectCourseId")]
    pub studica_subject_course_id: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub absences: Vec<Absence>,
}

#[derive(Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Absence {
    #[serde(default, rename = "absenceInHours")]
    pub absence_in_hours: Option<String>,
    #[serde(default, rename = "absenceInPercent")]
    pub absence_in_percent: Option<String>,
    #[serde(
        default,
        rename = "absenceRegistrations",
        deserialize_with = "null_default"
    )]
    pub absence_registrations: i64,
    #[serde(
        default,
        rename = "partialAbsenceRegistrations",
        deserialize_with = "null_default"
    )]
    pub partial_absence_registrations: i64,
    #[serde(default, rename = "studentId")]
    pub student_id: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Default, Deserialize)]
pub struct StudentGradeDetail {
    #[serde(default, rename = "subjectCourseId")]
    pub subject_course_id: Option<String>,
    #[serde(default, rename = "subjectName")]
    pub subject_name: Option<String>,
    #[serde(default, rename = "subjectLevel")]
    pub subject_level: Option<String>,
    #[serde(default, rename = "gradeDetails", deserialize_with = "null_default")]
    pub grade_details: Vec<GradeEntry>,
    #[serde(default, rename = "gradesHistory", deserialize_with = "null_default")]
    pub grades_history: Vec<GradeEntry>,
}

#[derive(Clone, PartialEq, Eq, Default, Deserialize)]
pub struct GradeEntry {
    #[serde(default)]
    pub grade: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub comment: String,
    #[serde(default, rename = "evaluationType", deserialize_with = "null_default")]
    pub evaluation_type: i64,
    #[serde(default, rename = "examType")]
    pub exam_type: Option<String>,
    #[serde(default, rename = "markTypeDescription")]
    pub mark_type_description: Option<String>,
}

redacted_debug!(AnalyticsResponse);
redacted_debug!(StudentStatisticalModel);
redacted_debug!(Absence);
redacted_debug!(StudentGradeDetail);
redacted_debug!(GradeEntry);

pub(crate) fn analytics_endpoint() -> Endpoint<'static, ()> {
    Endpoint::new(
        STUDENT_STATISTICAL_ANALYTICS,
        Method::POST,
        STUDENT_STATISTICAL_ANALYTICS,
    )
}
