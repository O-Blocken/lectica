//! Real work-source adapter from the Studica Teams DTOs to Lectica assignments, homework,
//! absence and grades.
//!
//! [`TeamsSource::fetch_work`] performs the same call sequence the Teams web app uses:
//! StudentOperation (class bootstrap) -> StudentAssignments (assignments with hand-in groups) ->
//! CalandersFunction (homework per class) -> StudentStatisticalAnalytics (absence and grades).
//! Timestamps arrive as UTC instants and are converted to Danish wall-clock values like the rest
//! of the domain model. DTO values are personal-ish (titles, class names, hand-in comments) and
//! the statistics values are personal data (grades, comments, absence rates); neither is logged.
//!
//! Assumptions made from the sanitized captures (see `docs/research/STUDICA_API.md`):
//!
//! - `StudentOperation.entityId` is the fixed marker `Studily.Schedule`, not a student id.
//! - `StudentAssignments.classIds` entries carry the web app's literal single quotes.
//! - Assignment status is derived from the student's own hand-in group (grade present ->
//!   `Graded`, hand-in after the deadline -> `Late`, hand-in present -> `HandedIn`, else
//!   `NotHandedIn`); the numeric status fields are not interpreted.
//! - The statistics request range comes from the `totalTerm` school-year bounds; the exact
//!   range the web app sends is not capture-verified. The grades payload has no class name and
//!   its `subjectCourseId` does not join `StudentStatsticalModels.studicaSubjectCourseId`, so a
//!   grade's class label falls back to the subject display name.
//! - `absenceInPercent` is parsed as a percentage on the 0–100 scale its name claims (the
//!   anonymised fixture pseudonymised the string, so the scale is unverified) and
//!   `absenceInHours` as an `HH:MM` duration. Unparsable values map to `None`, never guessed.

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use studica_api::models::teams::analytics::{
    ANALYTICS_ACTION_GET, AnalyticsRequest, AnalyticsResponse, StudentGradeDetail,
};
use studica_api::models::teams::assignments::StudentAssignmentsBody;
use studica_api::models::teams::classes::{
    STUDILY_SCHEDULE_ENTITY_ID, StudentOperationBody, StudentOperationResponse, TeamsClass,
};
use studica_api::models::teams::common::TeamsAttachment;
use studica_api::models::teams::homework::{
    CalendarsClass, CalendarsRequest, ClassWithHomeworks, HomeWork, MemberInfo,
    REQUEST_TYPE_LESSONS_BY_PAGING,
};
use studica_api::teams::{TeamsClient, TeamsError};

use crate::model::{
    AbsenceSummary, Assignment, AssignmentId, AssignmentStatus, Attachment, Grade, GradeKind,
    Homework, HomeworkId, LessonId, StatisticsUpdate, SubjectAbsence, SubjectLevel, WorkUpdate,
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

    /// Fetches assignments, homework, absence and grades for the window.
    ///
    /// A failing statistics call leaves `statistics: None` (the cached absence and grades are
    /// kept) and never fails the assignments/homework half of the sync.
    pub async fn fetch_work(&self, from: Date, to: Date) -> Result<WorkUpdate, SourceError> {
        let bootstrap = self.fetch_classes(from, to).await?;
        let assignments = self.fetch_assignments(&bootstrap.classes, from, to).await?;
        let homework = self.fetch_homework(&bootstrap.classes, from, to).await?;
        let statistics = self.fetch_statistics(&bootstrap, from, to).await;
        Ok(WorkUpdate {
            assignments,
            homework,
            statistics,
        })
    }

    async fn fetch_classes(&self, from: Date, to: Date) -> Result<ClassBootstrap, SourceError> {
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
        Ok(class_bootstrap(response))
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
        let class_ids: Vec<CalendarsClass<'_>> = classes
            .iter()
            .map(|class| CalendarsClass {
                id: &class.id,
                display_name: &class.display_name,
                doc_type: class.doc_type.as_deref(),
                parent_id: class.parent_id.as_deref(),
                external_id: class.external_id.as_deref(),
                studica_subject_course_id: class.studica_subject_course_id.as_deref(),
                expected_immersion_time: class.studica_expected_immersion_time,
                term: class.term.as_ref(),
                topics: &class.topics,
            })
            .collect();
        let body = CalendarsRequest {
            request_type: REQUEST_TYPE_LESSONS_BY_PAGING,
            memberinfo: MemberInfo {
                id: &self.student_id,
            },
            class_ids: &class_ids,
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

    /// `POST /api/StudentStatisticalAnalytics` for the bootstrapped classes and school year.
    ///
    /// Soft dependency: any failure (including a 401 — the same session already served the
    /// assignments call) logs a value-free category and returns `None`, so the cached absence
    /// and grades survive and the assignments/homework sync is unaffected.
    async fn fetch_statistics(
        &self,
        bootstrap: &ClassBootstrap,
        from: Date,
        to: Date,
    ) -> Option<StatisticsUpdate> {
        if bootstrap.classes.is_empty() {
            tracing::debug!("teams statistics skipped: no classes to query");
            return None;
        }
        let (start, end) = bootstrap.school_year.unwrap_or((from, to));
        let ids: Vec<String> = bootstrap
            .classes
            .iter()
            .map(|class| class.id.clone())
            .collect();
        let class_ids = AnalyticsRequest::join_class_ids(&ids);
        let body = AnalyticsRequest {
            action_type: ANALYTICS_ACTION_GET,
            current_user_id: &self.student_id,
            class_ids: &class_ids,
            class_start_date: &day_start_utc(start),
            class_end_date: &day_end_utc(end),
        };
        match self.client.student_statistical_analytics(&body).await {
            Ok(response) => Some(map_statistics(&response, &self.student_id)),
            Err(error) => {
                tracing::debug!(
                    diagnostic = error.diagnostic(),
                    "teams statistics request failed; absence and grades stay unchanged"
                );
                None
            }
        }
    }
}

/// What one StudentOperation bootstrap provides for the follow-up calls.
struct ClassBootstrap {
    /// The student's classes (with rosters and topics).
    classes: Vec<TeamsClass>,
    /// The school-year range from the first `totalTerm` entry with parseable bounds, used as
    /// the statistics request range.
    school_year: Option<(Date, Date)>,
}

fn class_bootstrap(response: StudentOperationResponse) -> ClassBootstrap {
    let mut classes = response.classes_and_students;
    if classes.is_empty() {
        classes = response.total_class_ids;
    }
    let school_year = response.total_term.iter().find_map(|term| {
        let start = term.start_date.as_deref().and_then(parse_civil)?.date();
        let end = term.end_date.as_deref().and_then(parse_civil)?.date();
        Some((start, end))
    });
    ClassBootstrap {
        classes,
        school_year,
    }
}

/// Maps the statistics response into the domain absence summary and grades.
fn map_statistics(response: &AnalyticsResponse, student_id: &str) -> StatisticsUpdate {
    let per_subject = response
        .student_statstical_models
        .iter()
        .map(|model| {
            // Only a unique, explicitly identified row is safe to attribute to this student.
            let mut matching = model
                .absences
                .iter()
                .filter(|entry| entry.student_id.as_deref() == Some(student_id));
            let absence = matching.next().filter(|_| matching.next().is_none());
            SubjectAbsence {
                class_name: model.class_name.clone(),
                subject: model.subject.clone(),
                percent: absence
                    .and_then(|entry| entry.absence_in_percent.as_deref())
                    .and_then(parse_percent),
                hours: absence
                    .and_then(|entry| entry.absence_in_hours.as_deref())
                    .and_then(parse_duration_hours),
                registrations: absence.map_or(0, |entry| entry.absence_registrations),
                partial_registrations: absence
                    .map_or(0, |entry| entry.partial_absence_registrations),
            }
        })
        .collect();
    StatisticsUpdate {
        absence: AbsenceSummary {
            overall_percent: response
                .total_absense_percentage
                .filter(|percent| percent.is_finite() && (0.0..=100.0).contains(percent)),
            // The response has no total absence duration; per-class `HH:MM` values overlap and
            // must not be summed (see `crate::model::AbsenceSummary`).
            overall_hours: None,
            overall_registrations: response.total_absense_registrations,
            overall_partial_registrations: response.total_partial_absense,
            per_subject,
        },
        grades: map_grades(&response.student_grade_details),
    }
}

/// Maps one subject's current grades and grade history into domain grades, in wire order.
fn map_grades(details: &[StudentGradeDetail]) -> Vec<Grade> {
    let mut grades = Vec::new();
    for detail in details {
        let subject = detail.subject_name.clone().unwrap_or_default();
        let level = detail
            .subject_level
            .as_deref()
            .and_then(SubjectLevel::parse)
            .or_else(|| SubjectLevel::from_subject_name(&subject));
        for entry in detail.grade_details.iter().chain(&detail.grades_history) {
            grades.push(Grade {
                class_name: subject.clone(),
                subject: subject.clone(),
                grade_label: entry.grade.clone().unwrap_or_default(),
                kind: entry
                    .exam_type
                    .as_deref()
                    .map_or(GradeKind::Other, GradeKind::from),
                exam_type: entry.exam_type.clone(),
                given_at: entry.date.as_deref().and_then(parse_civil),
                comment: (!entry.comment.is_empty()).then(|| entry.comment.clone()),
                level,
            });
        }
    }
    grades
}

/// Parses the wire's percentage strings ("12,5", "12.5", possibly with a `%` suffix) on the
/// 0–100 scale the field name claims. Unparsable, non-finite and out-of-range values become `None`.
fn parse_percent(value: &str) -> Option<f64> {
    let normalized = value.trim().trim_end_matches('%').trim().replace(',', ".");
    normalized
        .parse::<f64>()
        .ok()
        .filter(|percent| percent.is_finite() && (0.0..=100.0).contains(percent))
}

/// Parses the wire's `HH:MM` absence durations into fractional hours ("12:45" -> 12.75).
fn parse_duration_hours(value: &str) -> Option<f64> {
    let (hours, minutes) = value.trim().split_once(':')?;
    let hours: f64 = hours.trim().parse().ok()?;
    let minutes: f64 = minutes.trim().parse().ok()?;
    (hours.is_finite() && minutes.is_finite() && hours >= 0.0 && (0.0..60.0).contains(&minutes))
        .then_some(hours + minutes / 60.0)
}

fn map_homeworks(class: &ClassWithHomeworks, out: &mut Vec<Homework>) {
    for (index, entry) in class.home_works.iter().enumerate() {
        if entry.deleted {
            continue;
        }
        let id = homework_id(entry, &class.id, index);
        out.push(Homework {
            class_name: class.display_name.clone(),
            text: crate::html::to_plain_text(&entry.description),
            completed: entry.is_completed_homework,
            lesson_id: entry
                .lesson_event_id
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| LessonId(value.to_owned())),
            due: entry.lesson_due.as_deref().and_then(parse_civil),
            attachments: map_attachments(&entry.attachments, &id),
            id: HomeworkId(id),
        });
    }
}

/// Maps wire attachments to domain ones. Only `https://` addresses are kept, so nothing else is
/// ever handed to the browser; an attachment without an id gets `"<item id>#<index>"`.
fn map_attachments(attachments: &[TeamsAttachment], item_id: &str) -> Vec<Attachment> {
    attachments
        .iter()
        .enumerate()
        .map(|(index, attachment)| Attachment {
            id: if attachment.id.is_empty() {
                format!("{item_id}#{index}")
            } else {
                attachment.id.clone()
            },
            name: attachment.file_name.trim().to_owned(),
            url: attachment
                .url
                .as_deref()
                .map(str::trim)
                .filter(|url| is_https(url))
                .map(str::to_owned),
        })
        .collect()
}

fn is_https(url: &str) -> bool {
    url.get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        && url.len() > 8
        && !url.chars().any(char::is_whitespace)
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
        attachments: map_attachments(&assignment.attachments, &assignment.id),
    })
}

/// The student's own hand-in group, only when membership is explicitly proven.
fn own_group<'a>(
    assignment: &'a studica_api::models::teams::assignments::Assignment,
    student_id: &str,
) -> Option<&'a studica_api::models::teams::assignments::AssignmentGroup> {
    let mut matching = assignment
        .groups
        .iter()
        .filter(|group| group.students.iter().any(|person| person.id == student_id));
    matching.next().filter(|_| matching.next().is_none())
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
        TeamsError::Http { status: 403, .. } => SourceError::Other,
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
