mod common;

use common::{datetime, lesson};
use studica_core::{
    ChangeKind, Content, DayRelation, Priority, RoomDetail, ScheduleEvent, TimeRange, coalesce,
};

const NOW: &str = "2026-12-07T07:00:00";
const START: &str = "2026-12-07T08:15:00";
const END: &str = "2026-12-07T09:45:00";

#[test]
fn single_cancellation_is_structured_for_the_app_to_render() {
    let mut cancelled = lesson("ma-1", START, END);
    cancelled.status = studica_core::LessonStatus::Cancelled;

    let notifications = coalesce(
        &[ScheduleEvent::LessonCancelled { lesson: cancelled }],
        datetime(NOW),
    );

    assert_eq!(notifications.len(), 1);
    let notification = &notifications[0];
    assert_eq!(notification.day, DayRelation::Today);
    assert_eq!(notification.priority, Priority::High);
    assert_eq!(notification.events.len(), 1);
    let Content::Single(change) = &notification.content else {
        panic!(
            "one event becomes a single change: {:?}",
            notification.content
        );
    };
    assert_eq!(change.kind, ChangeKind::Cancelled);
    assert_eq!(change.subject, "Matematik A");
    assert_eq!(change.time.start, datetime(START));
    assert_eq!(change.time.end, datetime(END));
    assert_eq!(change.rooms, ["214"]);
    assert_eq!(change.previous_rooms, None);
    assert_eq!(change.previous_time, None);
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
    let notification = &expected[0];
    assert_eq!(notification.day, DayRelation::Today);
    assert_eq!(notification.events.len(), 3);
    let Content::Summary(summary) = &notification.content else {
        panic!(
            "several events become a summary: {:?}",
            notification.content
        );
    };
    assert_eq!(summary.cancelled, 2);
    assert_eq!(summary.time_shifted, 0);
    assert_eq!(summary.room_changed, 1);
    assert_eq!(summary.added, 0);
    assert_eq!(
        summary.room_details,
        [RoomDetail {
            subject: "Fysik B".to_owned(),
            rooms: vec!["Lab 2".to_owned()],
        }]
    );
}

#[test]
fn identical_ids_and_kinds_use_canonical_lesson_and_previous_value_order() {
    let first = lesson("same-id", START, END);
    let mut second = first.clone();
    second.subject = "Engelsk A".to_owned();
    let from_a = TimeRange::new(
        datetime("2026-12-07T07:00:00"),
        datetime("2026-12-07T08:00:00"),
    );
    let from_b = TimeRange::new(
        datetime("2026-12-07T10:00:00"),
        datetime("2026-12-07T11:00:00"),
    );
    let shift = |lesson: studica_core::Lesson, from| ScheduleEvent::TimeShifted {
        to: lesson.time,
        lesson,
        from,
    };
    let events = vec![
        shift(first.clone(), from_b),
        shift(second, from_a),
        shift(first, from_a),
    ];
    let mut reversed = events.clone();
    reversed.reverse();

    assert_eq!(
        coalesce(&events, datetime(NOW)),
        coalesce(&reversed, datetime(NOW))
    );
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
    assert_eq!(notifications[0].day, DayRelation::Tomorrow);
    let Content::Single(change) = &notifications[0].content else {
        panic!("one event becomes a single change");
    };
    assert_eq!(change.kind, ChangeKind::Cancelled);
    assert_eq!(change.subject, "Matematik A");
    assert_eq!(change.rooms, ["214"]);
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
    assert_eq!(notifications[0].day, DayRelation::Today);
    assert_eq!(notifications[1].day, DayRelation::Tomorrow);

    let Content::Single(added) = &notifications[0].content else {
        panic!("single added lesson");
    };
    assert_eq!(added.kind, ChangeKind::Added);
    let Content::Single(shifted) = &notifications[1].content else {
        panic!("single time change");
    };
    assert_eq!(shifted.kind, ChangeKind::TimeShifted);
    assert_eq!(shifted.previous_time, Some(tomorrow_old_time));
}

#[test]
fn summaries_carry_the_day_beyond_tomorrow() {
    let first = lesson("ma-1", "2026-12-09T08:15:00", "2026-12-09T09:45:00");
    let second = lesson("ma-2", "2026-12-09T10:05:00", "2026-12-09T11:35:00");
    let events = vec![
        ScheduleEvent::LessonAdded { lesson: first },
        ScheduleEvent::LessonAdded { lesson: second },
    ];
    let notifications = coalesce(&events, datetime(NOW));
    assert_eq!(notifications.len(), 1);
    assert_eq!(
        notifications[0].day,
        DayRelation::Date(datetime("2026-12-09T00:00:00").date())
    );
    let Content::Summary(summary) = &notifications[0].content else {
        panic!("two events become a summary");
    };
    assert_eq!(summary.added, 2);
    assert_eq!(summary.cancelled, 0);
}

#[test]
fn one_lessons_events_are_summarised_in_the_fixed_variant_order() {
    let current = lesson("ma-1", START, END);
    let old_time = TimeRange::new(
        datetime("2026-12-07T07:00:00"),
        datetime("2026-12-07T08:30:00"),
    );
    let cancelled = ScheduleEvent::LessonCancelled {
        lesson: current.clone(),
    };
    let shifted = ScheduleEvent::TimeShifted {
        lesson: current.clone(),
        from: old_time,
        to: current.time,
    };
    let added = ScheduleEvent::LessonAdded { lesson: current };

    let notifications = coalesce(
        &[added.clone(), shifted.clone(), cancelled.clone()],
        datetime(NOW),
    );

    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].events, [cancelled, shifted, added]);
    let Content::Summary(summary) = &notifications[0].content else {
        panic!("three events become a summary");
    };
    assert_eq!(
        (
            summary.cancelled,
            summary.time_shifted,
            summary.room_changed,
            summary.added
        ),
        (1, 1, 0, 1)
    );
}

#[test]
fn repeated_room_changes_of_one_lesson_are_ordered_by_their_rooms() {
    let current = lesson("ma-1", START, END);
    let room_change = |from: &str, to: &str| ScheduleEvent::RoomChanged {
        lesson: current.clone(),
        from: vec![from.to_owned()],
        to: vec![to.to_owned()],
    };
    let expected = [
        room_change("214", "Lab 2"),
        room_change("214", "Lab 3"),
        room_change("300", "Lab 1"),
    ];
    let mut reversed = expected.to_vec();
    reversed.reverse();

    let notifications = coalesce(&reversed, datetime(NOW));

    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].events, expected);
}

#[test]
fn every_toast_variant_carries_the_fields_the_renderer_needs() {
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
            ChangeKind::RoomChanged,
        ),
        (
            ScheduleEvent::TimeShifted {
                lesson: current.clone(),
                from: old_time,
                to: current.time,
            },
            ChangeKind::TimeShifted,
        ),
        (
            ScheduleEvent::LessonAdded { lesson: current },
            ChangeKind::Added,
        ),
    ];
    for (event, kind) in cases {
        let notifications = coalesce(&[event], datetime(NOW));
        assert_eq!(notifications.len(), 1);
        let Content::Single(change) = &notifications[0].content else {
            panic!("single change for {kind:?}");
        };
        assert_eq!(change.kind, kind);
        assert_eq!(change.subject, "Matematik A");
        assert_eq!(change.time.start, datetime(START));
        match kind {
            ChangeKind::RoomChanged => {
                // Raw rooms, untrimmed: the renderer trims for display.
                assert_eq!(change.previous_rooms, Some(vec![" 214 ".to_owned()]));
                assert_eq!(change.rooms, ["Lab 2"]);
            }
            ChangeKind::TimeShifted => {
                assert_eq!(change.previous_time, Some(old_time));
            }
            _ => {
                assert_eq!(change.previous_rooms, None);
                assert_eq!(change.previous_time, None);
                assert_eq!(change.rooms, ["214"]);
            }
        }
    }
}
