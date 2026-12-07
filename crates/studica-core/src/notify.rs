//! Notification eligibility, grouping and display formatting.
//!
//! Keeping all user-facing strings in this module makes a later translation pass localised.

use std::collections::BTreeMap;

use jiff::civil::{Date, DateTime, Time, Weekday};
use serde::{Deserialize, Serialize};

use crate::diff::compare_events;
use crate::model::{Priority, ScheduleEvent};

/// One operating-system toast and the schedule events it summarises.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub title: String,
    pub body: String,
    pub priority: Priority,
    pub events: Vec<ScheduleEvent>,
}

/// Coalesce toast-worthy events into at most one notification per lesson day.
///
/// Low-priority events, future room changes and lessons ending at or before `now` remain available
/// to the change log but do not produce a toast.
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
            if day_events.len() == 1 {
                let event = day_events.remove(0);
                format_single(event, now)
            } else {
                format_summary(day_events, now)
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

fn format_single(event: ScheduleEvent, now: DateTime) -> Notification {
    let lesson = event.lesson();
    let day = capitalised_day_label(lesson.time.date(), now.date());
    let current_time = format_range(lesson.time.start.time(), lesson.time.end.time());

    let (change, body) = match &event {
        ScheduleEvent::LessonCancelled { .. } => {
            let mut body = format!("{day} {current_time}");
            if !lesson.rooms.is_empty() {
                body.push_str(&format!(
                    " (originally Lok. {})",
                    display_rooms(&lesson.rooms)
                ));
            }
            ("Cancelled", body)
        }
        ScheduleEvent::RoomChanged { from, to, .. } => (
            "Room changed",
            format!(
                "{day} {current_time} ({} -> {})",
                display_rooms(from),
                display_rooms(to)
            ),
        ),
        ScheduleEvent::TimeShifted { from, .. } => (
            "Time changed",
            format!(
                "{day} {current_time} (was {})",
                format_range(from.start.time(), from.end.time())
            ),
        ),
        ScheduleEvent::LessonAdded { .. } => {
            let mut body = format!("{day} {current_time}");
            if !lesson.rooms.is_empty() {
                body.push_str(&format!(" (Lok. {})", display_rooms(&lesson.rooms)));
            }
            ("Lesson added", body)
        }
        ScheduleEvent::TeacherChanged { .. } | ScheduleEvent::NoteUpdated { .. } => {
            // Eligibility filtering above makes these arms unreachable without panicking.
            ("Schedule changed", format!("{day} {current_time}"))
        }
    };

    Notification {
        title: format!("{} — {change}", lesson.subject),
        body,
        priority: Priority::High,
        events: vec![event],
    }
}

fn format_summary(events: Vec<ScheduleEvent>, now: DateTime) -> Notification {
    let Some(first) = events.first() else {
        // `coalesce` never creates an empty day group.
        return Notification {
            title: "Schedule changed".to_owned(),
            body: String::new(),
            priority: Priority::High,
            events,
        };
    };
    let day = day_label(first.lesson().time.date(), now.date());
    let title = format!("{} schedule changes {day}", events.len());

    let cancelled = count_events(&events, |event| {
        matches!(event, ScheduleEvent::LessonCancelled { .. })
    });
    let shifted = count_events(&events, |event| {
        matches!(event, ScheduleEvent::TimeShifted { .. })
    });
    let rooms = count_events(&events, |event| {
        matches!(event, ScheduleEvent::RoomChanged { .. })
    });
    let added = count_events(&events, |event| {
        matches!(event, ScheduleEvent::LessonAdded { .. })
    });

    let mut parts = Vec::new();
    if cancelled > 0 {
        parts.push(pluralised(
            cancelled,
            "lesson cancelled",
            "lessons cancelled",
        ));
    }
    if shifted > 0 {
        parts.push(pluralised(shifted, "time change", "time changes"));
    }
    if rooms > 0 {
        let mut part = pluralised(rooms, "room change", "room changes");
        let details: Vec<String> = events
            .iter()
            .filter_map(|event| match event {
                ScheduleEvent::RoomChanged { lesson, to, .. } => {
                    Some(format!("{} -> {}", lesson.subject, display_rooms(to)))
                }
                _ => None,
            })
            .collect();
        if !details.is_empty() {
            part.push_str(&format!(" ({})", details.join(", ")));
        }
        parts.push(part);
    }
    if added > 0 {
        parts.push(pluralised(added, "lesson added", "lessons added"));
    }

    Notification {
        title,
        body: parts.join(", "),
        priority: Priority::High,
        events,
    }
}

fn count_events(events: &[ScheduleEvent], predicate: impl Fn(&ScheduleEvent) -> bool) -> usize {
    events.iter().filter(|event| predicate(event)).count()
}

fn pluralised<'a>(count: usize, singular: &'a str, plural: &'a str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

fn day_label(date: Date, today: Date) -> String {
    if date == today {
        return "today".to_owned();
    }
    if today.tomorrow().is_ok_and(|tomorrow| date == tomorrow) {
        return "tomorrow".to_owned();
    }
    format!(
        "{} {} {}",
        weekday_name(date.weekday()),
        date.day(),
        month_name(date.month())
    )
}

fn capitalised_day_label(date: Date, today: Date) -> String {
    if date == today {
        "Today".to_owned()
    } else if today.tomorrow().is_ok_and(|tomorrow| date == tomorrow) {
        "Tomorrow".to_owned()
    } else {
        day_label(date, today)
    }
}

fn weekday_name(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

fn month_name(month: i8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

fn format_range(start: Time, end: Time) -> String {
    format!("{}–{}", format_time(start), format_time(end))
}

fn format_time(time: Time) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

fn display_rooms(rooms: &[String]) -> String {
    let rooms: Vec<_> = rooms
        .iter()
        .map(|room| room.trim())
        .filter(|room| !room.is_empty())
        .collect();
    if rooms.is_empty() {
        "no room".to_owned()
    } else {
        rooms.join(", ")
    }
}
