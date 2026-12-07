//! Real work-source adapter from the Studica Teams DTOs to Lectica assignments and homework.
//!
//! [`TeamsSource::fetch_work`] performs the same call sequence the Teams web app uses:
//! StudentOperation (class bootstrap) -> StudentAssignments (assignments with hand-in groups) ->
//! CalandersFunction (homework per class). Timestamps arrive as UTC instants and are converted
//! to Danish wall-clock values like the rest of the domain model. DTO values are personal-ish
//! (titles, class names, hand-in comments) and are never logged.
//!
//! Assumptions made from the sanitized captures (see `docs/research/STUDICA_API.md`):
//!
//! - `StudentOperation.entityId` is the fixed marker `Studily.Schedule`, not a student id.
//! - `StudentAssignments.classIds` entries carry the web app's literal single quotes.
//! - Assignment status is derived from the student's own hand-in group (grade present ->
//!   `Graded`, hand-in after the deadline -> `Late`, hand-in present -> `HandedIn`, else
//!   `NotHandedIn`); the numeric status fields are not interpreted.

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use studica_api::models::teams::assignments::StudentAssignmentsBody;
use studica_api::models::teams::classes::{
    STUDILY_SCHEDULE_ENTITY_ID, StudentOperationBody, TeamsClass,
};
use studica_api::models::teams::homework::{
    CalendarsRequest, ClassWithHomeworks, HomeWork, MemberInfo, REQUEST_TYPE_LESSONS_BY_PAGING,
};
use studica_api::teams::{TeamsClient, TeamsError};

use crate::model::{
    Assignment, AssignmentId, AssignmentStatus, Homework, HomeworkId, LessonId, WorkUpdate,
};
use crate::poller::SourceError;

/// How far before the window assignments are still relevant (matches the cache retention past).
const ASSIGNMENT_PAST_DAYS: i64 = 28;
/// How far ahead assignments are fetched (matches the cache retention future).
const ASSIGNMENT_FUTURE_DAYS: i64 = 56;

/// A work source over the Teams API: assignments and homework for the current student.
pub struct TeamsSource {
    client: TeamsClient,
    student_id: String,
}

impl TeamsSource {
    /// `student_id` is the student's entity/current-user id (the `Memberinfo.id` /
    /// `currentUserId` values), which the MitID side already verified.
    pub fn new(client: TeamsClient, student_id: impl Into<String>) -> Self {
        Self {
            client,
            student_id: student_id.into(),
        }
    }

    /// Fetches assignments and homework for the window.
    pub async fn fetch_work(&self, from: Date, to: Date) -> Result<WorkUpdate, SourceError> {
        let classes = self.fetch_classes(from, to).await?;
        let assignments = self.fetch_assignments(&classes, from, to).await?;
        let homework = self.fetch_homework(&classes, from, to).await?;
        Ok(WorkUpdate {
            assignments,
            homework,
        })
    }

    async fn fetch_classes(&self, from: Date, to: Date) -> Result<Vec<TeamsClass>, SourceError> {
        let start = from
            .checked_sub(jiff::Span::new().days(ASSIGNMENT_PAST_DAYS))
            .map_err(|_| SourceError::Other)?;
        let end = to
            .checked_add(jiff::Span::new().days(ASSIGNMENT_FUTURE_DAYS))
            .map_err(|_| SourceError::Other)?;
        let body = StudentOperationBody {
            entity_id: STUDILY_SCHEDULE_ENTITY_ID,
            startdate: &day_start_utc(start),
            enddate: &day_end_utc(end),
            classids: &[],
            total_class_ids: &[],
        };
        let response = self
            .client
            .student_operation(&body)
            .await
            .map_err(map_error)?;
        let mut classes = response.classes_and_students;
        if classes.is_empty() {
            classes = response.total_class_ids;
        }
        Ok(classes)
    }

    async fn fetch_assignments(
        &self,
        classes: &[TeamsClass],
        from: Date,
        to: Date,
    ) -> Result<Vec<Assignment>, SourceError> {
        let start = from
            .checked_sub(jiff::Span::new().days(ASSIGNMENT_PAST_DAYS))
            .map_err(|_| SourceError::Other)?;
        let end = to
            .checked_add(jiff::Span::new().days(ASSIGNMENT_FUTURE_DAYS))
            .map_err(|_| SourceError::Other)?;
        let quoted: Vec<String> = classes
            .iter()
            .map(|class| StudentAssignmentsBody::quoted_class_id(&class.id))
            .collect();
        let body = StudentAssignmentsBody {
            action_type: StudentAssignmentsBody::ACTION,
            class_ids: &quoted,
            groupid: "",
            startdate: &day_start_utc(start),
            enddate: &day_end_utc(end),
        };
        let response = self
            .client
            .student_assignments(&body)
            .await
            .map_err(map_error)?;
        let mut assignments = Vec::new();
        for class in &response.class_with_assignments {
            for assignment in &class.assignments {
                match map_assignment(assignment, &class.display_name, &self.student_id) {
                    Some(mapped) => assignments.push(mapped),
                    None => {
                        tracing::warn!("teams assignment dropped: missing or unparsable due date");
                    }
                }
            }
        }
        Ok(assignments)
    }

    async fn fetch_homework(
        &self,
        classes: &[TeamsClass],
        from: Date,
        to: Date,
    ) -> Result<Vec<Homework>, SourceError> {
        let body = CalendarsRequest {
            request_type: REQUEST_TYPE_LESSONS_BY_PAGING,
            memberinfo: MemberInfo {
                id: &self.student_id,
            },
            class_ids: classes,
            start_date_time: &day_start_utc(from),
            end_date_time: &day_end_utc(to),
            preferences_start_date: &day_start_utc(from),
            preferences_end_date: &day_end_utc(to),
            is_event_count_enabled: true,
        };
        let response = self.client.calendars(&body).await.map_err(map_error)?;
        let mut homework = Vec::new();
        for class in &response.classes_with_homeworks {
            map_homeworks(class, &mut homework);
        }
        Ok(homework)
    }
}

// The StudentStatisticalAnalytics request is built by the app's analytics view through
// `studica_api::models::teams::analytics`; the poller does not fetch statistics.

fn map_homeworks(class: &ClassWithHomeworks, out: &mut Vec<Homework>) {
    for (index, entry) in class.home_works.iter().enumerate() {
        if entry.deleted {
            continue;
        }
        let id = homework_id(entry, &class.id, index);
        out.push(Homework {
            id: HomeworkId(id),
            class_name: class.display_name.clone(),
            text: entry.description.clone(),
            completed: entry.is_completed_homework,
            lesson_id: entry
                .lesson_event_id
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| LessonId(value.to_owned())),
            due: entry.lesson_due.as_deref().and_then(parse_civil),
        });
    }
}

fn homework_id(entry: &HomeWork, class_id: &str, index: usize) -> String {
    if let Some(id) = entry.id.as_deref().filter(|id| !id.is_empty()) {
        return id.to_owned();
    }
    if let Some(lesson) = entry.lesson_event_id.as_deref().filter(|id| !id.is_empty()) {
        return lesson.to_owned();
    }
    format!("homework:{class_id}:{index}")
}

fn map_assignment(
    assignment: &studica_api::models::teams::assignments::Assignment,
    class_name: &str,
    student_id: &str,
) -> Option<Assignment> {
    let due = parse_civil(assignment.due_date.as_deref()?)?;
    let group = own_group(assignment, student_id);
    let status = assignment_status(group, due);
    let grade = group
        .and_then(|group| group.grade_assigned)
        .and_then(|grade| grade.grade);
    Some(Assignment {
        id: AssignmentId(assignment.id.clone()),
        class_name: class_name.to_owned(),
        title: assignment.title.clone(),
        due,
        status,
        grade,
        has_attachments: !assignment.attachments.is_empty(),
    })
}

/// The student's own hand-in group: the group they are a member of, else the only/first group.
fn own_group<'a>(
    assignment: &'a studica_api::models::teams::assignments::Assignment,
    student_id: &str,
) -> Option<&'a studica_api::models::teams::assignments::AssignmentGroup> {
    assignment
        .groups
        .iter()
        .find(|group| group.students.iter().any(|person| person.id == student_id))
        .or_else(|| assignment.groups.first())
}

fn assignment_status(
    group: Option<&studica_api::models::teams::assignments::AssignmentGroup>,
    due: DateTime,
) -> AssignmentStatus {
    let Some(group) = group else {
        return AssignmentStatus::NotHandedIn;
    };
    if group.grade_assigned.is_some() {
        return AssignmentStatus::Graded;
    }
    match group.student_handin.as_ref() {
        Some(handin) => {
            let handed_in = handin.date_time.as_deref().and_then(parse_civil);
            match handed_in {
                Some(moment) if moment > due => AssignmentStatus::Late,
                _ => AssignmentStatus::HandedIn,
            }
        }
        None => AssignmentStatus::NotHandedIn,
    }
}

/// Parses the observed timestamp shapes into Danish wall-clock time.
///
/// The wire carries UTC instants (`2026-08-27T10:00:00Z`, sometimes with long fractional
/// seconds); a bare date means midnight, and a naive date-time is taken as wall-clock already.
fn parse_civil(value: &str) -> Option<DateTime> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(timestamp) = value.parse::<Timestamp>() {
        return Some(to_copenhagen(timestamp));
    }
    // Long fractional seconds (Azure style) may exceed jiff's default parse tolerance.
    if let Some(cut) = value.find('.') {
        let tail = &value[cut..];
        if let Some(end) = tail.find('Z') {
            let normalized = format!("{}{}", &value[..cut], &tail[end..]);
            if let Ok(timestamp) = normalized.parse::<Timestamp>() {
                return Some(to_copenhagen(timestamp));
            }
        }
    }
    if let Ok(naive) = value.parse::<DateTime>() {
        return Some(naive);
    }
    if let Ok(date) = value.parse::<Date>() {
        return Some(DateTime::from_parts(date, Time::midnight()));
    }
    None
}

fn to_copenhagen(timestamp: Timestamp) -> DateTime {
    match TimeZone::get("Europe/Copenhagen") {
        Ok(zone) => timestamp.to_zoned_datetime(zone).datetime(),
        Err(_) => timestamp.to_zoned_datetime(TimeZone::UTC).datetime(),
    }
}

/// A request timestamp for the window's first day (`YYYY-MM-DDT00:00:00Z`).
fn day_start_utc(date: Date) -> String {
    format!("{date}T00:00:00Z")
}

/// A request timestamp for the window's last day (`YYYY-MM-DDT23:59:59Z`).
fn day_end_utc(date: Date) -> String {
    format!("{date}T23:59:59Z")
}

fn map_error(error: TeamsError) -> SourceError {
    match error {
        TeamsError::Unauthorized => SourceError::MicrosoftUnauthorized,
        TeamsError::RateLimited { .. } => SourceError::RateLimited,
        TeamsError::Network { endpoint, .. } => {
            tracing::debug!(endpoint, "teams work request failed: network");
            SourceError::Transient
        }
        TeamsError::Http {
            endpoint,
            status: 500..=599,
        } => {
            tracing::debug!(endpoint, "teams work request failed: server error");
            SourceError::Transient
        }
        TeamsError::SchemaChanged { endpoint, .. } => {
            tracing::warn!(endpoint, "teams work response failed to deserialize");
            SourceError::Other
        }
        TeamsError::ResponseTooLarge { endpoint, limit } => {
            tracing::warn!(endpoint, limit, "teams work response exceeded size limit");
            SourceError::Other
        }
        TeamsError::FunctionKeyNotFound => {
            tracing::warn!("teams function key could not be discovered");
            SourceError::Other
        }
        error => {
            tracing::debug!(error = error.diagnostic(), "teams work request rejected");
            SourceError::Other
        }
    }
}
