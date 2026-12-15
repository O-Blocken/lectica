//! Real [`ScheduleSource`] adapter from Studica SessionPlan DTOs to Lectica lessons.
//!
//! Teacher initials, room designations and school-hour times are looked up once and reused. With
//! [`StudicaSource::with_cache`] they also survive a restart: they are read from the SQLite cache
//! first and refetched only for ids that are missing or older than
//! [`crate::cache::LOOKUP_MAX_AGE_DAYS`]. Their values are personal-ish, so they are never logged.
//!
//! The school calendar uses the lesson window. Published exams have their own rolling window
//! so exams announced months ahead ride along in the [`ScheduleSnapshot`].

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ZonedDateTime};
use studica_api::models::administration::{
    CalendarEvent as CalendarEventDto, CalendarEventsPlanQuery, EmployeeName, SchoolHourEntryTime,
};
use studica_api::models::exams::{
    ExamActivity as ExamActivityDto, PublishedExam, PublishedExamsForStudentQuery,
};
use studica_api::models::schedule::{
    EntityType, Session, SessionPlan, SessionPlanQuery, SubjectCourse,
};
use studica_api::{ApiError, StudicaClient};

use crate::cache::{Cache, lookup_is_fresh};
use crate::model::{
    CalendarEvent, CalendarEventId, EvaluationForm, Exam, ExamActivity, ExamActivityKind, ExamId,
    ExamType, Lesson, LessonId, LessonStatus, ScheduleSnapshot, TimeRange,
};
use crate::poller::{ScheduleSource, SourceError};

/// Published exams are fetched from Copenhagen's current date through 12 calendar months ahead,
/// inclusive, independently of the lesson window.
const EXAM_HORIZON_MONTHS: i64 = 12;

pub(crate) fn exam_horizon_end(today: Date) -> Date {
    today.saturating_add(Span::new().months(EXAM_HORIZON_MONTHS))
}

#[derive(Clone, Default)]
struct LookupCache {
    rooms: HashMap<String, String>,
    /// When the whole room table was last fetched in this process; `None` until then.
    rooms_fetched_at: Option<DateTime>,
    teachers: HashMap<String, String>,
    school_hours: HashMap<String, (Time, Time)>,
    /// When these in-memory lookups were last checked against
    /// [`crate::cache::LOOKUP_MAX_AGE_DAYS`]; stale maps are dropped wholesale and rebuilt.
    checked_at: Option<DateTime>,
}

/// A schedule source using a student's Studica entity ID and cached display lookups.
pub struct StudicaSource {
    client: StudicaClient,
    entity_id: String,
    lookups: RwLock<LookupCache>,
    persistence: Option<Mutex<Cache>>,
}

impl StudicaSource {
    /// A source that keeps lookups in memory only: every process start resolves them again.
    pub fn new(client: StudicaClient, entity_id: impl Into<String>) -> Self {
        Self::build(client, entity_id.into(), None)
    }

    /// A source that persists lookups in `cache`, so a restart reuses them instead of refetching.
    ///
    /// The cache may be the same file the schedule cache lives in: SQLite in WAL mode allows both
    /// connections, and the busy timeout covers the brief overlap. Cache access here is best
    /// effort; if it fails the source keeps working with in-memory lookups instead of failing a
    /// sync.
    pub fn with_cache(client: StudicaClient, entity_id: impl Into<String>, cache: Cache) -> Self {
        Self::build(client, entity_id.into(), Some(Mutex::new(cache)))
    }

    fn build(client: StudicaClient, entity_id: String, persistence: Option<Mutex<Cache>>) -> Self {
        Self {
            client,
            entity_id,
            lookups: RwLock::new(LookupCache::default()),
            persistence,
        }
    }

    async fn fetch_snapshot(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
        let plan = self
            .client
            .session_plan(SessionPlanQuery::new(
                from,
                to,
                &self.entity_id,
                EntityType::Student,
            ))
            .await
            .map_err(map_api_error)?;
        let calendar = self
            .client
            .calendar_events_plan(CalendarEventsPlanQuery::new(
                from,
                to,
                &self.entity_id,
                EntityType::Student,
            ))
            .await
            .map_err(map_api_error)?;
        let today = local_now().date();
        let published_exams = self
            .client
            .published_exams_for_student(
                PublishedExamsForStudentQuery::new(&self.entity_id)
                    .within(today, exam_horizon_end(today)),
            )
            .await
            .map_err(map_api_error)?;
        // Exam rooms resolve through the same lookup table as lesson rooms, so their ids join the
        // refresh even when no lesson in the window uses them.
        let exam_room_ids = unique_ids(
            published_exams
                .iter()
                .flat_map(|exam| {
                    exam.examination_room_ids
                        .iter()
                        .chain(exam.preparation_room_ids.iter())
                })
                .cloned(),
        );
        self.refresh_lookups(&plan, &exam_room_ids).await?;
        let lookups = self.read_lookups().clone();
        let mut lessons = Vec::with_capacity(plan.sessions.len());
        for session in &plan.sessions {
            // One malformed session (unknown school-hour entry, inverted times) must not abort
            // the whole two-week fetch; `map_lesson` logs why it was dropped.
            if let Ok(lesson) = map_lesson(session, &plan, &lookups) {
                lessons.push(lesson);
            }
        }
        if !plan.sessions.is_empty() && lessons.is_empty() {
            return Err(SourceError::Other);
        }
        let calendar_events = calendar.iter().map(map_calendar_event).collect();
        let mut exams = Vec::with_capacity(published_exams.len());
        for exam in &published_exams {
            if let Some(mapped) = map_exam(exam, &plan.subject_courses, &lookups) {
                exams.push(mapped);
            }
        }
        Ok(ScheduleSnapshot {
            from,
            to,
            lessons,
            calendar_events,
            exams,
        })
    }

    async fn refresh_lookups(
        &self,
        plan: &SessionPlan,
        extra_room_ids: &[String],
    ) -> Result<(), SourceError> {
        let now = local_now();
        self.expire_in_memory_lookups(now);

        let teacher_ids = unique_ids(
            plan.sessions
                .iter()
                .flat_map(|session| session.teacher_ids.iter().cloned()),
        );
        let missing_teachers = {
            let lookups = self.read_lookups();
            missing_ids(teacher_ids, &lookups.teachers)
        };
        // Anything the persisted cache still has and considers fresh is filled in here, so only the
        // genuinely unknown ids reach the network.
        let missing_teachers = self.restore_teachers(&missing_teachers, now);
        if !missing_teachers.is_empty() {
            let employees = self
                .client
                .employee_names(&missing_teachers)
                .await
                .map_err(map_api_error)?;
            let entries = employees
                .iter()
                .map(|employee| (employee.id.clone(), display_name(employee)))
                .collect::<Vec<_>>();
            {
                let mut lookups = self.write_lookups();
                for (id, display) in &entries {
                    lookups.teachers.insert(id.clone(), display.clone());
                }
            }
            self.save_teachers(&entries, now);
        }

        let room_ids = unique_ids(
            plan.sessions
                .iter()
                .flat_map(|session| session.room_ids.iter().cloned())
                .chain(extra_room_ids.iter().cloned()),
        );
        let missing_rooms = {
            let lookups = self.read_lookups();
            missing_ids(room_ids, &lookups.rooms)
        };
        // What the persisted cache still has is filled in on every poll, even after this process
        // fetched the room table: a room that enters the schedule later must not be dropped just
        // because the table was fetched before it appeared.
        let missing_rooms = self.restore_rooms(&missing_rooms, now);
        let room_table_stale = {
            let lookups = self.read_lookups();
            !lookups
                .rooms_fetched_at
                .is_some_and(|fetched_at| lookup_is_fresh(fetched_at, now))
        } && !self.rooms_fetched_recently(now);
        if !missing_rooms.is_empty() && room_table_stale {
            let rooms = self
                .client
                .room_designations()
                .await
                .map_err(map_api_error)?;
            let entries = rooms
                .into_iter()
                .map(|room| (room.id, room.designation))
                .collect::<Vec<_>>();
            {
                let mut lookups = self.write_lookups();
                for (id, designation) in &entries {
                    lookups.rooms.insert(id.clone(), designation.clone());
                }
                // One fetch per TTL window is enough: an id the endpoint does not return will
                // not appear on the next poll either, and refetching the whole table for it
                // would be a request storm.
                lookups.rooms_fetched_at = Some(now);
            }
            self.save_rooms(&entries, now);
        }

        let hour_ids = unique_ids(
            plan.sessions
                .iter()
                .filter_map(|session| session.school_hour_entry_id.clone()),
        );
        let missing_hours = {
            let lookups = self.read_lookups();
            missing_ids(hour_ids, &lookups.school_hours)
        };
        let missing_hours = self.restore_school_hours(&missing_hours, now);
        if !missing_hours.is_empty() {
            let hours = self
                .client
                .school_hour_entry_times(&missing_hours)
                .await
                .map_err(map_api_error)?;
            let entries = hours
                .into_iter()
                .map(
                    |SchoolHourEntryTime {
                         school_hour_entry_id,
                         start_time,
                         end_time,
                         ..
                     }| (school_hour_entry_id, start_time, end_time),
                )
                .collect::<Vec<_>>();
            {
                let mut lookups = self.write_lookups();
                for (id, start, end) in &entries {
                    lookups.school_hours.insert(id.clone(), (*start, *end));
                }
            }
            self.save_school_hours(&entries, now);
        }
        Ok(())
    }

    /// Drop the in-memory lookups wholesale once they are older than the lookup TTL.
    ///
    /// A process that stays open for weeks would otherwise serve renamed rooms, teachers and
    /// school-hour times forever. Dropping the maps is enough: the restores and refetches below
    /// repopulate only fresh values.
    fn expire_in_memory_lookups(&self, now: DateTime) {
        let mut lookups = self.write_lookups();
        if lookups
            .checked_at
            .is_some_and(|checked_at| lookup_is_fresh(checked_at, now))
        {
            return;
        }
        lookups.teachers.clear();
        lookups.rooms.clear();
        lookups.school_hours.clear();
        lookups.checked_at = Some(now);
    }

    /// Fill the in-memory teacher map from the persisted cache and return the ids still missing.
    fn restore_teachers(&self, ids: &[String], now: DateTime) -> Vec<String> {
        if ids.is_empty() {
            return Vec::new();
        }
        let Some(store) = self.persisted() else {
            return ids.to_vec();
        };
        let cached = match store.load_employees(ids, now) {
            Ok(cached) => cached,
            Err(error) => {
                tracing::debug!(%error, "reading cached teacher names failed");
                return ids.to_vec();
            }
        };
        {
            let mut lookups = self.write_lookups();
            for (id, display) in &cached {
                lookups.teachers.insert(id.clone(), display.clone());
            }
        }
        ids.iter()
            .filter(|id| !cached.contains_key(*id))
            .cloned()
            .collect()
    }

    fn save_teachers(&self, entries: &[(String, String)], now: DateTime) {
        if entries.is_empty() {
            return;
        }
        let Some(store) = self.persisted() else {
            return;
        };
        if let Err(error) = store.store_employees(entries, now) {
            tracing::debug!(%error, "storing teacher names failed");
        }
    }

    /// Fill the in-memory room map from the persisted cache and return the ids still missing.
    fn restore_rooms(&self, ids: &[String], now: DateTime) -> Vec<String> {
        if ids.is_empty() {
            return Vec::new();
        }
        let Some(store) = self.persisted() else {
            return ids.to_vec();
        };
        let cached = match store.load_rooms(ids, now) {
            Ok(cached) => cached,
            Err(error) => {
                tracing::debug!(%error, "reading cached room designations failed");
                return ids.to_vec();
            }
        };
        {
            let mut lookups = self.write_lookups();
            for (id, designation) in &cached {
                lookups.rooms.insert(id.clone(), designation.clone());
            }
        }
        ids.iter()
            .filter(|id| !cached.contains_key(*id))
            .cloned()
            .collect()
    }

    /// Whether the whole room table was fetched within the lookup TTL, so a restart may trust it.
    fn rooms_fetched_recently(&self, now: DateTime) -> bool {
        let Some(store) = self.persisted() else {
            return false;
        };
        match store.rooms_fetched_at() {
            Ok(Some(fetched_at)) => lookup_is_fresh(fetched_at, now),
            Ok(None) => false,
            Err(error) => {
                tracing::debug!(%error, "reading the cached room timestamp failed");
                false
            }
        }
    }

    fn save_rooms(&self, entries: &[(String, String)], now: DateTime) {
        let Some(store) = self.persisted() else {
            return;
        };
        if let Err(error) = store.store_rooms(entries, now) {
            tracing::debug!(%error, "storing room designations failed");
        }
    }

    /// Fill the in-memory school-hour map and return the ids still missing.
    fn restore_school_hours(&self, ids: &[String], now: DateTime) -> Vec<String> {
        if ids.is_empty() {
            return Vec::new();
        }
        let Some(store) = self.persisted() else {
            return ids.to_vec();
        };
        let cached = match store.load_school_hours(ids, now) {
            Ok(cached) => cached,
            Err(error) => {
                tracing::debug!(%error, "reading cached school-hour times failed");
                return ids.to_vec();
            }
        };
        {
            let mut lookups = self.write_lookups();
            for (id, times) in &cached {
                lookups.school_hours.insert(id.clone(), *times);
            }
        }
        ids.iter()
            .filter(|id| !cached.contains_key(*id))
            .cloned()
            .collect()
    }

    fn save_school_hours(&self, entries: &[(String, Time, Time)], now: DateTime) {
        if entries.is_empty() {
            return;
        }
        let Some(store) = self.persisted() else {
            return;
        };
        if let Err(error) = store.store_school_hours(entries, now) {
            tracing::debug!(%error, "storing school-hour times failed");
        }
    }

    fn persisted(&self) -> Option<MutexGuard<'_, Cache>> {
        let store = self.persistence.as_ref()?;
        Some(match store.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        })
    }

    fn read_lookups(&self) -> RwLockReadGuard<'_, LookupCache> {
        match self.lookups.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn write_lookups(&self) -> RwLockWriteGuard<'_, LookupCache> {
        match self.lookups.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl ScheduleSource for StudicaSource {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        self.fetch_snapshot(from, to)
    }
}

fn local_now() -> DateTime {
    match TimeZone::get("Europe/Copenhagen") {
        Ok(zone) => ZonedDateTime::now().with_time_zone(zone).datetime(),
        Err(_) => ZonedDateTime::now().datetime(),
    }
}

fn display_name(employee: &EmployeeName) -> String {
    if employee.initials.trim().is_empty() {
        format!("{} {}", employee.given_name, employee.surname)
            .trim()
            .to_owned()
    } else {
        employee.initials.clone()
    }
}

fn unique_ids(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut output = Vec::new();
    for value in values {
        if !output.contains(&value) {
            output.push(value);
        }
    }
    output
}

fn missing_ids<T>(ids: Vec<String>, cached: &HashMap<String, T>) -> Vec<String> {
    ids.into_iter()
        .filter(|identifier| !cached.contains_key(identifier))
        .collect()
}

fn map_lesson(
    session: &Session,
    plan: &SessionPlan,
    lookups: &LookupCache,
) -> Result<Lesson, SourceError> {
    if session.session_id.is_empty() {
        tracing::warn!("studica session dropped: empty session_id");
        return Err(SourceError::Other);
    }
    let Some((start, end)) = session_times(session, lookups) else {
        tracing::warn!(
            has_start = session.start_time.is_some(),
            has_end = session.end_time.is_some(),
            has_hour_entry = session.school_hour_entry_id.is_some(),
            "studica session dropped: missing start/end time"
        );
        return Err(SourceError::Other);
    };
    let Some(subject) = display_subject(session, plan) else {
        tracing::warn!(
            subject_courses = session.subject_course_ids.len(),
            "studica session dropped: missing subject/title"
        );
        return Err(SourceError::Other);
    };
    let rooms = session
        .room_ids
        .iter()
        .filter_map(|identifier| lookups.rooms.get(identifier).cloned())
        .filter(|room| !room.trim().is_empty())
        .collect();
    let teachers = session
        .teacher_ids
        .iter()
        .filter_map(|identifier| lookups.teachers.get(identifier).cloned())
        .filter(|teacher| !teacher.trim().is_empty())
        .collect();
    // Teachers write these in Studica's rich-text editor, so some arrive as HTML fragments.
    let note = session
        .description
        .as_deref()
        .map(crate::html::note_text)
        .filter(|note| !note.is_empty());
    Ok(Lesson {
        id: LessonId(session.session_id.clone()),
        subject,
        time: TimeRange::new(
            DateTime::from_parts(session.date, start),
            DateTime::from_parts(session.date, end),
        ),
        rooms,
        teachers,
        status: if session.is_cancelled {
            LessonStatus::Cancelled
        } else {
            LessonStatus::Normal
        },
        note,
        // No homework/assignment field occurs in the captured SessionPlan responses.
        has_homework: false,
    })
}

fn session_times(session: &Session, lookups: &LookupCache) -> Option<(Time, Time)> {
    if let (Some(start), Some(end)) = (session.start_time, session.end_time) {
        return Some((start, end));
    }
    let identifier = session.school_hour_entry_id.as_ref()?;
    lookups.school_hours.get(identifier).copied()
}

fn display_subject(session: &Session, plan: &SessionPlan) -> Option<String> {
    if let Some(custom_title) = nonblank(session.custom_title.as_deref()) {
        return Some(custom_title.to_owned());
    }
    if let Some(title) = nonblank(Some(&session.title)) {
        return Some(title.to_owned());
    }
    let course = plan.subject_courses.iter().find(|course| {
        session
            .subject_course_ids
            .iter()
            .any(|identifier| identifier == &course.id)
    })?;
    nonblank(Some(&course.name))
        .or_else(|| nonblank(Some(&course.designation)))
        .map(str::to_owned)
}

fn map_calendar_event(event: &CalendarEventDto) -> CalendarEvent {
    CalendarEvent {
        id: CalendarEventId(event.calendar_event_id.clone()),
        title: event.title.clone(),
        start_date: event.start_date,
        end_date: event.end_date,
    }
}

/// Maps one published exam using course and room metadata even when no session matches the exam.
/// Keeps the published identifiers when their display values cannot be resolved.
fn map_exam(
    exam: &PublishedExam,
    courses: &[SubjectCourse],
    lookups: &LookupCache,
) -> Option<Exam> {
    if exam.exam_team_id.is_empty() {
        tracing::warn!("studica exam dropped: empty examTeamId");
        return None;
    }
    let mut activities = Vec::with_capacity(exam.activities.len());
    for activity in &exam.activities {
        let Some(time) = activity_time(activity) else {
            continue;
        };
        activities.push(ExamActivity {
            kind: ExamActivityKind::from(activity.activity_type.as_str()),
            time,
        });
    }
    if activities.is_empty() {
        tracing::warn!(
            wire_activities = exam.activities.len(),
            "studica exam dropped: no activity with start and end"
        );
        return None;
    }
    let course_label = |course: &SubjectCourse| {
        nonblank(Some(&course.name))
            .or_else(|| nonblank(Some(&course.designation)))
            .map(str::to_owned)
    };
    let subject = courses
        .iter()
        .find(|course| !exam.subject_course_id.is_empty() && course.id == exam.subject_course_id)
        .and_then(course_label)
        .or_else(|| {
            courses
                .iter()
                .find(|course| {
                    !exam.subject_id.is_empty()
                        && course.external_subject_ids.contains(&exam.subject_id)
                })
                .and_then(course_label)
        })
        // Subject IDs are opaque GUIDs, never names: an unresolved subject stays empty and the
        // app shows its own label instead.
        .unwrap_or_default();
    // Like a lesson's rooms: an ID the room lookups cannot name is dropped, not shown.
    let room_label = |id: &String| {
        lookups
            .rooms
            .get(id)
            .and_then(|room| nonblank(Some(room)))
            .map(str::to_owned)
    };
    let examination_rooms = exam
        .examination_room_ids
        .iter()
        .filter_map(room_label)
        .collect();
    let preparation_rooms = exam
        .preparation_room_ids
        .iter()
        .filter_map(room_label)
        .collect();
    Some(Exam {
        id: ExamId(exam.exam_team_id.clone()),
        subject,
        exam_type: ExamType::from(exam.exam_type.as_str()),
        evaluation_form: EvaluationForm::from(exam.evaluation_form.as_str()),
        examination_rooms,
        preparation_rooms,
        activities,
    })
}

/// Converts a wire activity to Danish wall-clock time; an activity missing either bound is
/// dropped (`None`) instead of failing the whole sync.
fn activity_time(activity: &ExamActivityDto) -> Option<TimeRange> {
    let start = to_civil(activity.start_time);
    let end = to_civil(activity.end_time);
    if end <= start {
        tracing::warn!("studica exam activity dropped: end before start");
        return None;
    }
    Some(TimeRange::new(start, end))
}

/// Converts an absolute instant to Danish wall-clock time.
///
/// The wire timestamps are UTC; the domain model is `Europe/Copenhagen` wall-clock like the rest
/// of the schedule. When the timezone database is unavailable the UTC wall-clock time is used
/// instead of failing.
fn to_civil(timestamp: Timestamp) -> DateTime {
    match TimeZone::get("Europe/Copenhagen") {
        Ok(zone) => timestamp.to_zoned_datetime(zone).datetime(),
        Err(_) => timestamp.to_zoned_datetime(TimeZone::UTC).datetime(),
    }
}

fn nonblank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn map_api_error(error: ApiError) -> SourceError {
    match error {
        ApiError::Unauthorized => SourceError::Unauthorized,
        ApiError::RateLimited { .. } => SourceError::RateLimited,
        ApiError::Network { endpoint, .. } => {
            tracing::debug!(endpoint, "studica schedule request failed: network");
            SourceError::Transient
        }
        ApiError::Http {
            endpoint,
            status: status @ 500..=599,
        } => {
            tracing::debug!(
                endpoint,
                status,
                "studica schedule request failed: server error"
            );
            SourceError::Transient
        }
        ApiError::SchemaChanged { endpoint, .. } => {
            tracing::warn!(endpoint, "studica schedule response failed to deserialize");
            SourceError::Other
        }
        ApiError::ResponseTooLarge { endpoint, limit } => {
            tracing::warn!(
                endpoint,
                limit,
                "studica schedule response exceeded size limit"
            );
            SourceError::Other
        }
        ApiError::Http { endpoint, status } => {
            tracing::warn!(endpoint, status, "studica schedule request rejected");
            SourceError::Other
        }
    }
}
