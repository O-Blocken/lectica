//! Notification eligibility and grouping into structured toasts.
//!
//! Language-free by design: `coalesce` reports *what* changed and which lesson it concerns;
//! the desktop app renders the actual sentences from its message catalogs (`rune-i18n`), so
//! this crate never carries user-facing text.

use std::collections::BTreeMap;

use jiff::civil::{Date, DateTime};
use serde::{Deserialize, Serialize};

use crate::diff::compare_events;
use crate::model::{Priority, ScheduleEvent, TimeRange};

/// When the affected lesson day is, relative to the moment `coalesce` was called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DayRelation {
    Today,
    Tomorrow,
    /// Beyond tomorrow: the day itself.
    Date(Date),
}

/// What happened to one lesson, for toast rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Cancelled,
    RoomChanged,
    TimeShifted,
    Added,
    /// A change without its own wording (never produced by `coalesce` today; kept so a new
    /// event kind renders generically instead of panicking).
    Other,
}

/// One toast-worthy change to a single lesson: subject, current time and rooms, plus the
/// previous rooms or time range when the change moved them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingleChange {
    pub kind: ChangeKind,
    pub subject: String,
    pub time: TimeRange,
    pub rooms: Vec<String>,
    /// The rooms before a room change (`RoomChanged` only).
    pub previous_rooms: Option<Vec<String>>,
    /// The time range before a time change (`TimeShifted` only).
    pub previous_time: Option<TimeRange>,
}

/// Per-kind counts for a day with several changes, plus each room move for the body's detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Summary {
    pub cancelled: usize,
    pub time_shifted: usize,
    pub room_changed: usize,
    pub added: usize,
    pub room_details: Vec<RoomDetail>,
}

/// One room move inside a [`Summary`]: the lesson's subject and its new rooms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomDetail {
    pub subject: String,
    pub rooms: Vec<String>,
}

/// One operating-system toast and the schedule events it summarises: structured data only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub day: DayRelation,
    pub content: Content,
    pub priority: Priority,
    pub events: Vec<ScheduleEvent>,
}

/// What one toast is about: a single changed lesson, or a day's summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Content {
    /// Exactly one event about one lesson.
    Single(SingleChange),
    /// Several events on one day.
    Summary(Summary),
}

/// Coalesce toast-worthy events into at most one notification per lesson day.
///
/// Low-priority events, future room changes and lessons ending at or before `now` remain
/// available to the change log but do not produce a toast.
pub fn coalesce(events: &[ScheduleEvent], now: DateTime) -> Vec<Notification> {
    let mut by_day: BTreeMap<Date, Vec<ScheduleEvent>> = BTreeMap::new();
    for event in events {
        if is_toast_worthy(event, now) {
            by_day
                .entry(event.lesson().time.date())
                .or_default()
                .push(event.clone());
        }
    }

    by_day
        .into_values()
        .map(|mut day_events| {
            day_events.sort_by(compare_events);
            let day = day_relation(day_events[0].lesson().time.date(), now.date());
            if day_events.len() == 1 {
                single(day, day_events.remove(0))
            } else {
                summary(day, day_events)
            }
        })
        .collect()
}

fn is_toast_worthy(event: &ScheduleEvent, now: DateTime) -> bool {
    let lesson = event.lesson();
    if lesson.time.end <= now || event.priority() != Priority::High {
        return false;
    }

    !matches!(event, ScheduleEvent::RoomChanged { .. }) || lesson.time.date() == now.date()
}

fn day_relation(day: Date, today: Date) -> DayRelation {
    if day == today {
        DayRelation::Today
    } else if today.tomorrow().is_ok_and(|tomorrow| day == tomorrow) {
        DayRelation::Tomorrow
    } else {
        DayRelation::Date(day)
    }
}

fn single(day: DayRelation, event: ScheduleEvent) -> Notification {
    let lesson = event.lesson();
    let (kind, previous_rooms, previous_time) = match &event {
        ScheduleEvent::LessonCancelled { .. } => (ChangeKind::Cancelled, None, None),
        ScheduleEvent::RoomChanged { from, .. } => {
            (ChangeKind::RoomChanged, Some(from.clone()), None)
        }
        ScheduleEvent::TimeShifted { from, .. } => (ChangeKind::TimeShifted, None, Some(*from)),
        ScheduleEvent::LessonAdded { .. } => (ChangeKind::Added, None, None),
        // Eligibility filtering above keeps these out of toasts without panicking.
        ScheduleEvent::TeacherChanged { .. } | ScheduleEvent::NoteUpdated { .. } => {
            (ChangeKind::Other, None, None)
        }
    };
    Notification {
        day,
        content: Content::Single(SingleChange {
            kind,
            subject: lesson.subject.clone(),
            time: lesson.time,
            rooms: lesson.rooms.clone(),
            previous_rooms,
            previous_time,
        }),
        priority: Priority::High,
        events: vec![event],
    }
}

fn summary(day: DayRelation, events: Vec<ScheduleEvent>) -> Notification {
    let mut counts = Summary::default();
    for event in &events {
        match event {
            ScheduleEvent::LessonCancelled { .. } => counts.cancelled += 1,
            ScheduleEvent::TimeShifted { .. } => counts.time_shifted += 1,
            ScheduleEvent::RoomChanged { lesson, to, .. } => {
                counts.room_changed += 1;
                counts.room_details.push(RoomDetail {
                    subject: lesson.subject.clone(),
                    rooms: to.clone(),
                });
            }
            ScheduleEvent::LessonAdded { .. } => counts.added += 1,
            // Eligibility filtering above keeps these out of toasts.
            ScheduleEvent::TeacherChanged { .. } | ScheduleEvent::NoteUpdated { .. } => {}
        }
    }
    Notification {
        day,
        content: Content::Summary(counts),
        priority: Priority::High,
        events,
    }
}
