//! Real [`ScheduleSource`] adapter from Studica SessionPlan DTOs to Lectica lessons.

use std::collections::HashMap;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use jiff::civil::{Date, DateTime, Time};
use studica_api::models::administration::SchoolHourEntryTime;
use studica_api::models::schedule::{EntityType, Session, SessionPlan, SessionPlanQuery};
use studica_api::{ApiError, StudicaClient};

use crate::model::{Lesson, LessonId, LessonStatus, ScheduleSnapshot, TimeRange};
use crate::poller::{ScheduleSource, SourceError};

#[derive(Clone, Default)]
struct LookupCache {
    rooms: HashMap<String, String>,
    rooms_loaded: bool,
    teachers: HashMap<String, String>,
    school_hours: HashMap<String, (Time, Time)>,
}

/// A schedule source using a student's Studica entity ID and cached display lookups.
pub struct StudicaSource {
    client: StudicaClient,
    entity_id: String,
    lookups: RwLock<LookupCache>,
}

impl StudicaSource {
    pub fn new(client: StudicaClient, entity_id: impl Into<String>) -> Self {
        Self {
            client,
            entity_id: entity_id.into(),
            lookups: RwLock::new(LookupCache::default()),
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
        self.refresh_lookups(&plan).await?;
        let lookups = self.read_lookups().clone();
        let mut lessons = Vec::with_capacity(plan.sessions.len());
        for session in &plan.sessions {
            lessons.push(map_lesson(session, &plan, &lookups)?);
        }
        Ok(ScheduleSnapshot { from, to, lessons })
    }

    async fn refresh_lookups(&self, plan: &SessionPlan) -> Result<(), SourceError> {
        let teacher_ids = unique_ids(
            plan.sessions
                .iter()
                .flat_map(|session| session.teacher_ids.iter().cloned()),
        );
        let missing_teachers = {
            let cache = self.read_lookups();
            missing_ids(teacher_ids, &cache.teachers)
        };
        if !missing_teachers.is_empty() {
            let employees = self
                .client
                .employee_names(&missing_teachers)
                .await
                .map_err(map_api_error)?;
            let mut cache = self.write_lookups();
            for employee in employees {
                let display = if employee.initials.trim().is_empty() {
                    format!("{} {}", employee.given_name, employee.surname)
                        .trim()
                        .to_owned()
                } else {
                    employee.initials
                };
                cache.teachers.insert(employee.id, display);
            }
        }

        let room_ids = unique_ids(
            plan.sessions
                .iter()
                .flat_map(|session| session.room_ids.iter().cloned()),
        );
        let needs_rooms = {
            let cache = self.read_lookups();
            !room_ids.is_empty()
                && (!cache.rooms_loaded || !missing_ids(room_ids.clone(), &cache.rooms).is_empty())
        };
        if needs_rooms {
            let rooms = self
                .client
                .room_designations()
                .await
                .map_err(map_api_error)?;
            let mut cache = self.write_lookups();
            for room in rooms {
                cache.rooms.insert(room.id, room.designation);
            }
            cache.rooms_loaded = true;
        }

        let hour_ids = unique_ids(
            plan.sessions
                .iter()
                .filter_map(|session| session.school_hour_entry_id.clone()),
        );
        let missing_hours = {
            let cache = self.read_lookups();
            missing_ids(hour_ids, &cache.school_hours)
        };
        if !missing_hours.is_empty() {
            let hours = self
                .client
                .school_hour_entry_times(&missing_hours)
                .await
                .map_err(map_api_error)?;
            let mut cache = self.write_lookups();
            for SchoolHourEntryTime {
                school_hour_entry_id,
                start_time,
                end_time,
                ..
            } in hours
            {
                cache
                    .school_hours
                    .insert(school_hour_entry_id, (start_time, end_time));
            }
        }
        Ok(())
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
        return Err(SourceError::Other);
    }
    let (start, end) = session_times(session, lookups).ok_or(SourceError::Other)?;
    let subject = display_subject(session, plan).ok_or(SourceError::Other)?;
    let rooms = session
        .room_ids
        .iter()
        .filter_map(|identifier| lookups.rooms.get(identifier).cloned())
        .collect();
    let teachers = session
        .teacher_ids
        .iter()
        .filter_map(|identifier| lookups.teachers.get(identifier).cloned())
        .collect();
    let note = session
        .description
        .as_ref()
        .filter(|description| !description.trim().is_empty())
        .cloned();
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

fn nonblank(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn map_api_error(error: ApiError) -> SourceError {
    match error {
        ApiError::Unauthorized => SourceError::Unauthorized,
        ApiError::RateLimited { .. } => SourceError::RateLimited,
        ApiError::Network { .. } => SourceError::Transient,
        ApiError::Http {
            status: 500..=599, ..
        } => SourceError::Transient,
        ApiError::SchemaChanged { .. } | ApiError::Http { .. } => SourceError::Other,
    }
}
