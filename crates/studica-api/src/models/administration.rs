//! School-administration lookup endpoints used to enrich SessionPlan sessions.

use jiff::civil::Time;
use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::temporal::deserialize_time;
use super::{Endpoint, null_default};

const EMPLOYEE_NAMES: &str = "/api-school-administration/EmployeeNames";
const SCHOOL_HOUR_TIMES: &str =
    "/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes";
const ROOM_DESIGNATIONS: &str = "/api-school-administration/RoomDesignations";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmployeeName {
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub given_name: String,
    #[serde(default, deserialize_with = "null_default")]
    pub initials: String,
    #[serde(default, deserialize_with = "null_default")]
    pub surname: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomDesignation {
    pub id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub designation: String,
    #[serde(default, deserialize_with = "null_default")]
    pub department_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchoolHourEntryTime {
    pub school_hour_entry_id: String,
    #[serde(deserialize_with = "deserialize_time")]
    pub start_time: Time,
    #[serde(deserialize_with = "deserialize_time")]
    pub end_time: Time,
    #[serde(default, deserialize_with = "null_default")]
    pub module: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmployeeNamesBody<'a> {
    pub employee_ids: &'a [String],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchoolHourEntryTimesBody<'a> {
    pub school_hour_entry_ids: &'a [String],
}

pub(crate) fn employee_names_endpoint() -> Endpoint<'static> {
    Endpoint::new(EMPLOYEE_NAMES, Method::POST, EMPLOYEE_NAMES)
}

pub(crate) fn school_hour_entry_times_endpoint() -> Endpoint<'static> {
    Endpoint::new(SCHOOL_HOUR_TIMES, Method::POST, SCHOOL_HOUR_TIMES)
}

pub(crate) fn room_designations_endpoint() -> Endpoint<'static> {
    Endpoint::new(ROOM_DESIGNATIONS, Method::GET, ROOM_DESIGNATIONS)
}
