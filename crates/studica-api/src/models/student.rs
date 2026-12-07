//! Student endpoints and the profile fields needed to address a student's schedule.

use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::{Endpoint, null_default};

const STUDENT_PROFILE: &str = "/api-students/StudentProfileForStudent";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentProfile {
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub school_code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StudentProfileQuery<'a> {
    pub student_id: &'a str,
}

pub(crate) fn student_profile_endpoint(student_id: &str) -> Endpoint<'_, StudentProfileQuery<'_>> {
    Endpoint::new(STUDENT_PROFILE, Method::GET, STUDENT_PROFILE)
        .with_query(StudentProfileQuery { student_id })
}
