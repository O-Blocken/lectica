//! Pure, deterministic schedule diffing.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use jiff::civil::Date;

use crate::model::{Lesson, LessonId, LessonStatus, ScheduleEvent, ScheduleSnapshot};

/// Compare two snapshots and return every change in their inclusive date-window overlap.
///
/// Lessons are matched by [`LessonId`]. If a snapshot contains an id more than once, the
/// lexicographically smallest lesson by time, subject, status, rooms, teachers, note and homework
/// flag is selected. Consequently, duplicate handling does not depend on input order.
///
/// Output is ordered by the changed lesson's start time, then its id, then this fixed variant
/// order: cancellation, time shift, room change, addition, teacher change, note update. Canonical
/// lesson fields and previous event values break remaining ties, including arbitrary history.
pub fn diff(prev: &ScheduleSnapshot, next: &ScheduleSnapshot) -> Vec<ScheduleEvent> {
    let from = prev.from.max(next.from);
    let to = prev.to.min(next.to);
    if from > to {
        return Vec::new();
    }

    let previous = lessons_by_id(prev, from, to);
    let current = lessons_by_id(next, from, to);
    let mut events = Vec::new();

    for (id, before) in &previous {
        let Some(after) = current.get(id) else {
            if !before.is_cancelled() {
                events.push(ScheduleEvent::LessonCancelled {
                    lesson: (*before).clone(),
                });
            }
            continue;
        };

        match (before.status, after.status) {
            (LessonStatus::Normal, LessonStatus::Cancelled) => {
                events.push(ScheduleEvent::LessonCancelled {
                    lesson: (*after).clone(),
                });
            }
            (LessonStatus::Cancelled, LessonStatus::Normal) => {
                events.push(ScheduleEvent::LessonAdded {
                    lesson: (*after).clone(),
                });
            }
            (LessonStatus::Cancelled, LessonStatus::Cancelled) => {}
            (LessonStatus::Normal, LessonStatus::Normal) => {
                compare_normal_lessons(before, after, &mut events);
            }
        }
    }

    for (id, after) in &current {
        if !previous.contains_key(id) && !after.is_cancelled() {
            events.push(ScheduleEvent::LessonAdded {
                lesson: (*after).clone(),
            });
        }
    }

    events.sort_by(compare_events);
    events
}

fn lessons_by_id(
    snapshot: &ScheduleSnapshot,
    from: Date,
    to: Date,
) -> BTreeMap<&LessonId, &Lesson> {
    let mut lessons: BTreeMap<&LessonId, &Lesson> = BTreeMap::new();
    for lesson in &snapshot.lessons {
        let date = lesson.time.date();
        if date < from || date > to {
            continue;
        }

        match lessons.get(&lesson.id) {
            Some(existing) if canonical_lesson_order(lesson, existing) != Ordering::Less => {}
            _ => {
                lessons.insert(&lesson.id, lesson);
            }
        }
    }
    lessons
}

fn canonical_lesson_order(left: &Lesson, right: &Lesson) -> Ordering {
    left.time
        .cmp(&right.time)
        .then_with(|| left.subject.cmp(&right.subject))
        .then_with(|| status_rank(left.status).cmp(&status_rank(right.status)))
        .then_with(|| left.rooms.cmp(&right.rooms))
        .then_with(|| left.teachers.cmp(&right.teachers))
        .then_with(|| left.note.cmp(&right.note))
        .then_with(|| left.has_homework.cmp(&right.has_homework))
}

fn status_rank(status: LessonStatus) -> u8 {
    match status {
        LessonStatus::Normal => 0,
        LessonStatus::Cancelled => 1,
    }
}

fn compare_normal_lessons(before: &Lesson, after: &Lesson, events: &mut Vec<ScheduleEvent>) {
    if before.time != after.time {
        events.push(ScheduleEvent::TimeShifted {
            lesson: after.clone(),
            from: before.time,
            to: after.time,
        });
    }

    let previous_rooms = normalized_rooms(&before.rooms);
    let current_rooms = normalized_rooms(&after.rooms);
    if previous_rooms != current_rooms {
        events.push(ScheduleEvent::RoomChanged {
            lesson: after.clone(),
            from: before.rooms.clone(),
            to: after.rooms.clone(),
        });
    }

    let previous_teachers = sorted_values(&before.teachers);
    let current_teachers = sorted_values(&after.teachers);
    if previous_teachers != current_teachers {
        events.push(ScheduleEvent::TeacherChanged {
            lesson: after.clone(),
            from: before.teachers.clone(),
            to: after.teachers.clone(),
        });
    }

    if normalized_note(before.note.as_deref()) != normalized_note(after.note.as_deref()) {
        events.push(ScheduleEvent::NoteUpdated {
            lesson: after.clone(),
            from: before.note.clone(),
            to: after.note.clone(),
        });
    }
}

fn normalized_rooms(values: &[String]) -> Vec<&str> {
    // Blank entries are not rooms: a whitespace-only designation must not read as a move.
    let mut normalized: Vec<_> = values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .collect();
    normalized.sort_unstable();
    normalized
}

fn sorted_values(values: &[String]) -> Vec<&str> {
    let mut normalized: Vec<_> = values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .collect();
    normalized.sort_unstable();
    normalized
}

/// A change-log event as it should read today. Note updates recorded before notes were
/// converted at the mapping boundary carry raw HTML: their notes are converted here, and an
/// update whose old and new note now read the same (an empty `<p><br></p>` appended, say) is
/// dropped, as the diff would no longer report it. Every other event passes through unchanged.
pub(crate) fn readable_history_event(event: ScheduleEvent) -> Option<ScheduleEvent> {
    match event {
        ScheduleEvent::NoteUpdated { lesson, from, to } => {
            let readable = |note: Option<String>| {
                note.map(|note| crate::html::note_text(&note))
                    .filter(|note| !note.is_empty())
            };
            let (from, to) = (readable(from), readable(to));
            (from != to).then_some(ScheduleEvent::NoteUpdated { lesson, from, to })
        }
        other => Some(other),
    }
}

/// A note as the reader sees it. Snapshots cached before notes were converted at the mapping
/// boundary still hold the raw HTML; reading both sides through [`crate::html::note_text`] keeps
/// that one-time conversion from showing up as an edit to every such note.
fn normalized_note(value: Option<&str>) -> String {
    value.map_or_else(String::new, crate::html::note_text)
}

pub(crate) fn compare_events(left: &ScheduleEvent, right: &ScheduleEvent) -> Ordering {
    left.lesson()
        .time
        .start
        .cmp(&right.lesson().time.start)
        .then_with(|| left.lesson().id.cmp(&right.lesson().id))
        .then_with(|| event_rank(left).cmp(&event_rank(right)))
        .then_with(|| canonical_lesson_order(left.lesson(), right.lesson()))
        .then_with(|| compare_event_details(left, right))
}

/// A diff emits at most one event of one kind per lesson, but notification history can contain
/// arbitrary duplicates. Compare their previous values too so even those have a total order.
fn compare_event_details(left: &ScheduleEvent, right: &ScheduleEvent) -> Ordering {
    match (left, right) {
        (
            ScheduleEvent::TimeShifted { from: left, .. },
            ScheduleEvent::TimeShifted { from: right, .. },
        ) => left.cmp(right),
        (
            ScheduleEvent::RoomChanged {
                from: left_from,
                to: left_to,
                ..
            },
            ScheduleEvent::RoomChanged {
                from: right_from,
                to: right_to,
                ..
            },
        ) => left_from
            .cmp(right_from)
            .then_with(|| left_to.cmp(right_to)),
        (
            ScheduleEvent::TeacherChanged {
                from: left_from,
                to: left_to,
                ..
            },
            ScheduleEvent::TeacherChanged {
                from: right_from,
                to: right_to,
                ..
            },
        ) => left_from
            .cmp(right_from)
            .then_with(|| left_to.cmp(right_to)),
        (
            ScheduleEvent::NoteUpdated {
                from: left_from,
                to: left_to,
                ..
            },
            ScheduleEvent::NoteUpdated {
                from: right_from,
                to: right_to,
                ..
            },
        ) => left_from
            .cmp(right_from)
            .then_with(|| left_to.cmp(right_to)),
        _ => Ordering::Equal,
    }
}

fn event_rank(event: &ScheduleEvent) -> u8 {
    match event {
        ScheduleEvent::LessonCancelled { .. } => 0,
        ScheduleEvent::TimeShifted { .. } => 1,
        ScheduleEvent::RoomChanged { .. } => 2,
        ScheduleEvent::LessonAdded { .. } => 3,
        ScheduleEvent::TeacherChanged { .. } => 4,
        ScheduleEvent::NoteUpdated { .. } => 5,
    }
}
