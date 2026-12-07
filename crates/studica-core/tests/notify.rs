mod common;

use common::{datetime, lesson};
use studica_core::{Priority, ScheduleEvent, TimeRange, coalesce};

const NOW: &str = "2026-12-07T07:00:00";
const START: &str = "2026-12-07T08:15:00";
const END: &str = "2026-12-07T09:45:00";

#[test]
fn single_cancellation_uses_the_design_format() {
    let mut cancelled = lesson("ma-1", START, END);
    cancelled.status = studica_core::LessonStatus::Cancelled;

    let notifications = coalesce(
        &[ScheduleEvent::LessonCancelled { lesson: cancelled }],
        datetime(NOW),
    );

    assert_eq!(notifications.len(), 1);
    let notification = &notifications[0];
    assert_eq!(notification.title, "Matematik A — Cancelled");
    assert_eq!(notification.body, "Today 08:15–09:45 (originally Lok. 214)");
    assert_eq!(notification.priority, Priority::High);
    assert_eq!(notification.events.len(), 1);
}

#[test]
fn multiple_changes_on_one_day_become_one_summary() {
    let mut first = lesson("ma-1", START, END);
    first.status = studica_core::LessonStatus::Cancelled;
    let mut second = lesson("ma-2", "2026-12-07T10:05:00", "2026-12-07T11:35:00");
    second.status = studica_core::LessonStatus::Cancelled;
    let room_lesson = lesson("fy-1", "2026-12-07T12:00:00", "2026-12-07T13:30:00");
    let room = ScheduleEvent::RoomChanged {
        lesson: studica_core::Lesson {
            subject: "Fysik B".to_owned(),
            rooms: vec!["Lab 2".to_owned()],
            ..room_lesson.clone()
        },
        from: vec!["214".to_owned()],
        to: vec!["Lab 2".to_owned()],
    };
    let events = vec![
        room.clone(),
        ScheduleEvent::LessonCancelled {
            lesson: second.clone(),
        },
        ScheduleEvent::LessonCancelled {
            lesson: first.clone(),
        },
    ];
    let mut reversed = events.clone();
    reversed.reverse();

    let expected = coalesce(&events, datetime(NOW));
    assert_eq!(coalesce(&reversed, datetime(NOW)), expected);
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].title, "3 schedule changes today");
    assert_eq!(
        expected[0].body,
        "2 lessons cancelled, 1 room change (Fysik B -> Lab 2)"
    );
    assert_eq!(expected[0].events.len(), 3);
}

#[test]
fn low_priority_events_are_change_log_only() {
    let before = lesson("ma-1", START, END);
    let events = vec![
        ScheduleEvent::TeacherChanged {
            lesson: before.clone(),
            from: vec!["ABC".to_owned()],
            to: vec!["DEF".to_owned()],
        },
        ScheduleEvent::NoteUpdated {
            lesson: before,
            from: None,
            to: Some("Read page 10".to_owned()),
        },
    ];

    assert!(coalesce(&events, datetime(NOW)).is_empty());
}

#[test]
fn lessons_that_already_ended_are_skipped() {
    let past = lesson("ma-1", "2026-12-07T06:00:00", "2026-12-07T06:59:59");
    let at_now = lesson("ma-2", "2026-12-07T05:30:00", NOW);
    let events = vec![
        ScheduleEvent::LessonCancelled { lesson: past },
        ScheduleEvent::LessonAdded { lesson: at_now },
    ];

    assert!(coalesce(&events, datetime(NOW)).is_empty());
}

#[test]
fn room_changes_are_toasts_only_for_today() {
    let tomorrow = lesson("fy-1", "2026-12-08T08:15:00", "2026-12-08T09:45:00");
    let room = ScheduleEvent::RoomChanged {
        from: vec!["214".to_owned()],
        to: vec!["Lab 2".to_owned()],
        lesson: tomorrow.clone(),
    };
    assert!(coalesce(&[room], datetime(NOW)).is_empty());

    let cancelled = ScheduleEvent::LessonCancelled { lesson: tomorrow };
    let notifications = coalesce(&[cancelled], datetime(NOW));
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].title, "Matematik A — Cancelled");
    assert_eq!(
        notifications[0].body,
        "Tomorrow 08:15–09:45 (originally Lok. 214)"
    );
}

#[test]
fn different_days_produce_separate_notifications_in_date_order() {
    let tomorrow = lesson("ma-2", "2026-12-08T10:05:00", "2026-12-08T11:35:00");
    let today = lesson("ma-1", START, END);
    let tomorrow_old_time = TimeRange::new(
        datetime("2026-12-08T08:15:00"),
        datetime("2026-12-08T09:45:00"),
    );
    let events = vec![
        ScheduleEvent::TimeShifted {
            lesson: tomorrow,
            from: tomorrow_old_time,
            to: TimeRange::new(
                datetime("2026-12-08T10:05:00"),
                datetime("2026-12-08T11:35:00"),
            ),
        },
        ScheduleEvent::LessonAdded { lesson: today },
    ];

    let notifications = coalesce(&events, datetime(NOW));
    assert_eq!(notifications.len(), 2);
    assert!(notifications[0].body.starts_with("Today "));
    assert!(notifications[1].body.starts_with("Tomorrow "));
}

#[test]
fn summaries_use_weekday_and_date_beyond_tomorrow() {
    let first = lesson("ma-1", "2026-12-09T08:15:00", "2026-12-09T09:45:00");
    let second = lesson("ma-2", "2026-12-09T10:05:00", "2026-12-09T11:35:00");
    let events = vec![
        ScheduleEvent::LessonAdded { lesson: first },
        ScheduleEvent::LessonAdded { lesson: second },
    ];

    let notifications = coalesce(&events, datetime(NOW));
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].title, "2 schedule changes Wednesday 9 Dec");
    assert_eq!(notifications[0].body, "2 lessons added");
}

#[test]
fn remaining_single_change_formats_cover_all_toast_variants() {
    let current = lesson("ma-1", START, END);
    let old_time = TimeRange::new(
        datetime("2026-12-07T07:00:00"),
        datetime("2026-12-07T08:30:00"),
    );
    let cases = vec![
        (
            ScheduleEvent::RoomChanged {
                lesson: studica_core::Lesson {
                    rooms: vec!["Lab 2".to_owned()],
                    ..current.clone()
                },
                from: vec![" 214 ".to_owned()],
                to: vec!["Lab 2".to_owned()],
            },
            "Matematik A — Room changed",
            "Today 08:15–09:45 (214 -> Lab 2)",
        ),
        (
            ScheduleEvent::TimeShifted {
                lesson: current.clone(),
                from: old_time,
                to: current.time,
            },
            "Matematik A — Time changed",
            "Today 08:15–09:45 (was 07:00–08:30)",
        ),
        (
            ScheduleEvent::LessonAdded { lesson: current },
            "Matematik A — Lesson added",
            "Today 08:15–09:45 (Lok. 214)",
        ),
    ];

    for (event, title, body) in cases {
        let notifications = coalesce(&[event], datetime(NOW));
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0].title, title);
        assert_eq!(notifications[0].body, body);
    }
}
