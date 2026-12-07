#![allow(clippy::expect_used)]

use jiff::civil::{Date, DateTime, Time};
use proptest::prelude::*;
use studica_core::{
    Lesson, LessonId, LessonStatus, Priority, ScheduleEvent, ScheduleSnapshot, TimeRange, coalesce,
    diff,
};

fn date_from_day(day: i8) -> Date {
    Date::new(2026, 12, day).expect("valid December 2026 date")
}

fn datetime_from_day_minutes(day: i8, total_minutes: u16) -> DateTime {
    let hour = i8::try_from(total_minutes / 60).expect("hour fits in i8");
    let minute = i8::try_from(total_minutes % 60).expect("minute fits in i8");
    DateTime::from_parts(
        date_from_day(day),
        Time::new(hour, minute, 0, 0).expect("valid time"),
    )
}

fn arb_day() -> impl Strategy<Value = i8> {
    1i8..=14i8
}

fn arb_time_range_on_day(day: i8) -> impl Strategy<Value = TimeRange> {
    (420u16..1020u16, 15u16..=120u16).prop_map(move |(start_mins, duration)| {
        TimeRange::new(
            datetime_from_day_minutes(day, start_mins),
            datetime_from_day_minutes(day, start_mins + duration),
        )
    })
}

fn arb_time_range() -> impl Strategy<Value = TimeRange> {
    arb_day().prop_flat_map(arb_time_range_on_day)
}

fn arb_rooms() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(
        prop_oneof![
            Just("214".to_owned()),
            Just(" 214 ".to_owned()),
            Just("Lab 2".to_owned()),
            Just("".to_owned()),
            Just("  ".to_owned()),
        ],
        0..=3,
    )
}

fn arb_teachers() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(
        prop_oneof![
            Just("ABC".to_owned()),
            Just("DEF".to_owned()),
            Just("XYZ".to_owned()),
        ],
        0..=3,
    )
}

fn arb_note() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        Just(None),
        Just(Some(String::new())),
        Just(Some("  \t\n".to_owned())),
        Just(Some("Read ch. 3".to_owned())),
        Just(Some(" Read ch. 3 ".to_owned())),
        Just(Some("Bring calculator".to_owned())),
    ]
}

fn arb_lesson_on_day(day: i8) -> impl Strategy<Value = Lesson> {
    (
        0u8..8u8,
        prop_oneof![
            Just("Matematik A".to_owned()),
            Just("Dansk A".to_owned()),
            Just("Fysik B".to_owned()),
            Just("Engelsk A".to_owned()),
        ],
        arb_time_range_on_day(day),
        arb_rooms(),
        arb_teachers(),
        prop_oneof![Just(LessonStatus::Normal), Just(LessonStatus::Cancelled)],
        arb_note(),
        any::<bool>(),
    )
        .prop_map(
            |(id_num, subject, time, rooms, teachers, status, note, has_homework)| Lesson {
                id: LessonId(format!("l-{id_num}")),
                subject,
                time,
                rooms,
                teachers,
                status,
                note,
                has_homework,
            },
        )
}

fn arb_lesson() -> impl Strategy<Value = Lesson> {
    arb_day().prop_flat_map(arb_lesson_on_day)
}

fn arb_window() -> impl Strategy<Value = (Date, Date)> {
    (arb_day(), arb_day()).prop_map(|(a, b)| (date_from_day(a.min(b)), date_from_day(a.max(b))))
}

fn arb_snapshot() -> impl Strategy<Value = ScheduleSnapshot> {
    (arb_window(), prop::collection::vec(arb_lesson(), 0..=12)).prop_map(|((from, to), lessons)| {
        ScheduleSnapshot {
            from,
            to,
            lessons,
            calendar_events: Vec::new(),
            exams: Vec::new(),
        }
    })
}

fn arb_now() -> impl Strategy<Value = DateTime> {
    (arb_day(), 0u16..1440u16).prop_map(|(day, mins)| datetime_from_day_minutes(day, mins))
}

fn arb_schedule_event() -> impl Strategy<Value = ScheduleEvent> {
    prop_oneof![
        arb_lesson().prop_map(|lesson| ScheduleEvent::LessonCancelled { lesson }),
        (arb_lesson(), arb_rooms(), arb_rooms())
            .prop_map(|(lesson, from, to)| { ScheduleEvent::RoomChanged { lesson, from, to } }),
        (arb_lesson(), arb_time_range()).prop_map(|(lesson, from)| {
            let to = lesson.time;
            ScheduleEvent::TimeShifted { lesson, from, to }
        }),
        arb_lesson().prop_map(|lesson| ScheduleEvent::LessonAdded { lesson }),
        (arb_lesson(), arb_teachers(), arb_teachers())
            .prop_map(|(lesson, from, to)| { ScheduleEvent::TeacherChanged { lesson, from, to } }),
        (arb_lesson(), arb_note(), arb_note())
            .prop_map(|(lesson, from, to)| { ScheduleEvent::NoteUpdated { lesson, from, to } }),
    ]
}

fn permute<T: Clone>(items: &[T], keys: &[u64]) -> Vec<T> {
    let mut keyed: Vec<(u64, usize, T)> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let key = keys.get(idx).copied().unwrap_or(idx as u64);
            (key, idx, item.clone())
        })
        .collect();
    keyed.sort_by_key(|(key, idx, _)| (*key, *idx));
    keyed.into_iter().map(|(_, _, item)| item).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn diff_is_deterministic_and_independent_of_lesson_order(
        prev in arb_snapshot(),
        next in arb_snapshot(),
        prev_keys in prop::collection::vec(any::<u64>(), 0..=12),
        next_keys in prop::collection::vec(any::<u64>(), 0..=12),
    ) {
        let first = diff(&prev, &next);
        let second = diff(&prev, &next);
        prop_assert_eq!(&first, &second);

        let prev_shuffled = ScheduleSnapshot {
            from: prev.from,
            to: prev.to,
            lessons: permute(&prev.lessons, &prev_keys),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };
        let next_shuffled = ScheduleSnapshot {
            from: next.from,
            to: next.to,
            lessons: permute(&next.lessons, &next_keys),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };
        let shuffled = diff(&prev_shuffled, &next_shuffled);
        prop_assert_eq!(first, shuffled);
    }

    #[test]
    fn diff_with_self_is_always_empty(
        snapshot in arb_snapshot(),
        keys in prop::collection::vec(any::<u64>(), 0..=12),
    ) {
        prop_assert!(diff(&snapshot, &snapshot).is_empty());

        let reordered = ScheduleSnapshot {
            from: snapshot.from,
            to: snapshot.to,
            lessons: permute(&snapshot.lessons, &keys),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };
        prop_assert!(diff(&snapshot, &reordered).is_empty());
    }

    #[test]
    fn sliding_windows_never_invent_additions_or_cancellations_outside_overlap(
        base_lessons in prop::collection::vec(arb_lesson(), 0..=16),
        extra_prev in prop::collection::vec(arb_lesson(), 0..=6),
        extra_next in prop::collection::vec(arb_lesson(), 0..=6),
        (from1, to1) in arb_window(),
        (from2, to2) in arb_window(),
    ) {
        let overlap_from = from1.max(from2);
        let overlap_to = to1.min(to2);

        let in_overlap = |lesson: &Lesson| {
            let day = lesson.time.date();
            overlap_from <= overlap_to && day >= overlap_from && day <= overlap_to
        };

        // Keep identical lessons inside the overlap, and allow arbitrary lessons outside it.
        let mut prev_lessons: Vec<Lesson> = base_lessons
            .iter()
            .filter(|l| l.time.date() >= from1 && l.time.date() <= to1)
            .cloned()
            .collect();
        prev_lessons.extend(extra_prev.into_iter().filter(|l| !in_overlap(l)));

        let mut next_lessons: Vec<Lesson> = base_lessons
            .iter()
            .filter(|l| l.time.date() >= from2 && l.time.date() <= to2)
            .cloned()
            .collect();
        next_lessons.extend(extra_next.into_iter().filter(|l| !in_overlap(l)));

        let prev = ScheduleSnapshot {
            from: from1,
            to: to1,
            lessons: prev_lessons,
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };
        let next = ScheduleSnapshot {
            from: from2,
            to: to2,
            lessons: next_lessons,
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };

        let events = diff(&prev, &next);
        prop_assert!(events.is_empty());
    }

    #[test]
    fn every_diff_event_refers_to_an_existing_lesson_within_overlap(
        prev in arb_snapshot(),
        next in arb_snapshot(),
    ) {
        let overlap_from = prev.from.max(next.from);
        let overlap_to = prev.to.min(next.to);
        let events = diff(&prev, &next);

        if overlap_from > overlap_to {
            prop_assert!(events.is_empty());
        } else {
            for event in &events {
                let lesson = event.lesson();
                let day = lesson.time.date();
                prop_assert!(day >= overlap_from && day <= overlap_to);
                prop_assert!(
                    prev.lessons.contains(lesson) || next.lessons.contains(lesson),
                    "event refers to a lesson absent from both snapshots: {event:?}"
                );
                match event {
                    ScheduleEvent::LessonCancelled { .. } => {}
                    ScheduleEvent::LessonAdded { .. }
                    | ScheduleEvent::RoomChanged { .. }
                    | ScheduleEvent::TimeShifted { .. }
                    | ScheduleEvent::TeacherChanged { .. }
                    | ScheduleEvent::NoteUpdated { .. } => {
                        prop_assert!(next.lessons.contains(lesson));
                    }
                }
            }
        }
    }

    #[test]
    fn coalesce_never_emits_low_priority_or_ended_lessons_and_is_order_independent(
        events in prop::collection::vec(arb_schedule_event(), 0..=16),
        keys in prop::collection::vec(any::<u64>(), 0..=16),
        now in arb_now(),
    ) {
        let notifications = coalesce(&events, now);
        let reordered = coalesce(&permute(&events, &keys), now);
        prop_assert_eq!(&notifications, &reordered);

        let mut previous_day: Option<Date> = None;
        for notification in &notifications {
            prop_assert_eq!(notification.priority, Priority::High);
            prop_assert!(!notification.events.is_empty());

            let day = notification.events[0].lesson().time.date();
            if let Some(prev_day) = previous_day {
                prop_assert!(prev_day < day, "notifications must be grouped one per day in ascending date order");
            }
            previous_day = Some(day);

            for event in &notification.events {
                prop_assert_eq!(event.priority(), Priority::High);
                prop_assert!(
                    !matches!(
                        event,
                        ScheduleEvent::TeacherChanged { .. } | ScheduleEvent::NoteUpdated { .. }
                    ),
                    "low-priority event leaked into toast: {event:?}"
                );
                prop_assert!(
                    event.lesson().time.end > now,
                    "ended lesson leaked into toast: end={} <= now={}",
                    event.lesson().time.end,
                    now
                );
                prop_assert_eq!(event.lesson().time.date(), day);
                if matches!(event, ScheduleEvent::RoomChanged { .. }) {
                    prop_assert_eq!(event.lesson().time.date(), now.date());
                }
            }
        }
    }
}
