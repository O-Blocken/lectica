//! School-administration endpoints: lookup endpoints used to enrich SessionPlan sessions and the
//! school calendar (`CalendarEventsPlan`).

use jiff::civil::{Date, Time};
use reqwest::Method;
use serde::{Deserialize, Serialize};

use super::schedule::EntityType;
use super::temporal::{deserialize_date, deserialize_time};
use super::{Endpoint, null_default};

const EMPLOYEE_NAMES: &str = "/api-school-administration/EmployeeNames";
const SCHOOL_HOUR_TIMES: &str =
    "/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes";
const ROOM_DESIGNATIONS: &str = "/api-school-administration/RoomDesignations";
const CALENDAR_EVENTS_PLAN: &str = "/api-school-administration/CalendarEventsPlan";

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

/// One school calendar event (assemblies, project days, exam periods) spanning whole days.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub calendar_event_id: String,
    #[serde(deserialize_with = "deserialize_date")]
    pub start_date: Date,
    #[serde(deserialize_with = "deserialize_date")]
    pub end_date: Date,
    #[serde(default, deserialize_with = "null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "null_default")]
    pub entity_id: String,
}

/// Query for [`CALENDAR_EVENTS_PLAN`]: the same `startDate`/`endDate`/`entityId`/`entityType`
/// shape as the SessionPlan query.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventsPlanQuery<'a> {
    pub start_date: Date,
    pub end_date: Date,
    pub entity_id: &'a str,
    pub entity_type: EntityType,
}

impl<'a> CalendarEventsPlanQuery<'a> {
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

pub(crate) fn calendar_events_plan_endpoint(
    query: CalendarEventsPlanQuery<'_>,
) -> Endpoint<'_, CalendarEventsPlanQuery<'_>> {
    Endpoint::new(CALENDAR_EVENTS_PLAN, Method::GET, CALENDAR_EVENTS_PLAN).with_query(query)
}
