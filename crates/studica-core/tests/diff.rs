mod common;

use common::{lesson, snapshot};
use studica_core::{LessonStatus, ScheduleEvent, TimeRange, diff};

const MON: &str = "2026-12-07";
const TUE: &str = "2026-12-08";
const START: &str = "2026-12-07T08:15:00";
const END: &str = "2026-12-07T09:45:00";

#[test]
fn normal_to_cancelled_emits_only_cancellation() {
    let before = lesson("ma-1", START, END);
    let mut after = before.clone();
    after.status = LessonStatus::Cancelled;
    after.rooms = vec!["999".to_owned()];
    after.teachers = vec!["XYZ".to_owned()];
    after.note = Some("Changed while cancelled".to_owned());

    let events = diff(
        &snapshot(MON, MON, vec![before]),
        &snapshot(MON, MON, vec![after.clone()]),
    );

    assert_eq!(
        events,
        vec![ScheduleEvent::LessonCancelled { lesson: after }]
    );
}

#[test]
fn vanished_normal_lesson_is_cancelled_with_last_known_values() {
    let before = lesson("ma-1", START, END);
    let events = diff(
        &snapshot(MON, MON, vec![before.clone()]),
        &snapshot(MON, MON, vec![]),
    );

    assert_eq!(
        events,
        vec![ScheduleEvent::LessonCancelled { lesson: before }]
    );
}

#[test]
fn vanished_cancelled_lesson_stays_silent() {
    let mut before = lesson("ma-1", START, END);
    before.status = LessonStatus::Cancelled;
    let events = diff(
        &snapshot(MON, MON, vec![before]),
        &snapshot(MON, MON, vec![]),
    );
    assert!(events.is_empty());
}

#[test]
fn new_normal_lesson_is_added_but_new_cancelled_lesson_is_ignored() {
    let added = lesson("ma-1", START, END);
    let mut cancelled = lesson("ma-2", "2026-12-07T10:05:00", "2026-12-07T11:35:00");
    cancelled.status = LessonStatus::Cancelled;

    let events = diff(
        &snapshot(MON, MON, vec![]),
        &snapshot(MON, MON, vec![added.clone(), cancelled]),
    );
    assert_eq!(events, vec![ScheduleEvent::LessonAdded { lesson: added }]);
}

#[test]
fn reinstated_lesson_emits_added_without_minor_noise() {
    let mut before = lesson("ma-1", START, END);
    before.status = LessonStatus::Cancelled;
    before.rooms = vec!["100".to_owned()];
    let mut after = lesson("ma-1", START, END);
    after.note = Some("Back on".to_owned());

    let events = diff(
        &snapshot(MON, MON, vec![before]),
        &snapshot(MON, MON, vec![after.clone()]),
    );
    assert_eq!(events, vec![ScheduleEvent::LessonAdded { lesson: after }]);
}

#[test]
fn one_lesson_can_emit_time_room_teacher_and_note_changes() {
    let mut before = lesson("ma-1", START, END);
    before.rooms = vec![" 214 ".to_owned(), "215".to_owned()];
    before.teachers = vec!["DEF".to_owned(), "ABC".to_owned()];
    before.note = Some(" old ".to_owned());
    let mut after = lesson("ma-1", "2026-12-07T10:05:00", "2026-12-07T11:35:00");
    after.rooms = vec!["216".to_owned()];
    after.teachers = vec!["XYZ".to_owned()];
    after.note = Some("new".to_owned());

    let events = diff(
        &snapshot(MON, MON, vec![before.clone()]),
        &snapshot(MON, MON, vec![after.clone()]),
    );

    assert_eq!(
        events,
        vec![
            ScheduleEvent::TimeShifted {
                lesson: after.clone(),
                from: before.time,
                to: after.time,
            },
            ScheduleEvent::RoomChanged {
                lesson: after.clone(),
                from: vec![" 214 ".to_owned(), "215".to_owned()],
                to: vec!["216".to_owned()],
            },
            ScheduleEvent::TeacherChanged {
                lesson: after.clone(),
                from: vec!["DEF".to_owned(), "ABC".to_owned()],
                to: vec!["XYZ".to_owned()],
            },
            ScheduleEvent::NoteUpdated {
                lesson: after,
                from: Some(" old ".to_owned()),
                to: Some("new".to_owned()),
            },
        ]
    );
}

#[test]
fn room_order_and_surrounding_whitespace_do_not_count_as_changes() {
    let mut before = lesson("ma-1", START, END);
    before.rooms = vec![" 214 ".to_owned(), "215".to_owned()];
    let mut after = before.clone();
    after.rooms = vec!["215".to_owned(), "214".to_owned()];

    assert!(
        diff(
            &snapshot(MON, MON, vec![before]),
            &snapshot(MON, MON, vec![after]),
        )
        .is_empty()
    );
}

#[test]
fn teacher_order_does_not_count_as_a_change() {
    let mut before = lesson("ma-1", START, END);
    before.teachers = vec!["ABC".to_owned(), "DEF".to_owned()];
    let mut after = before.clone();
    after.teachers = vec!["DEF".to_owned(), "ABC".to_owned()];

    assert!(
        diff(
            &snapshot(MON, MON, vec![before]),
            &snapshot(MON, MON, vec![after]),
        )
        .is_empty()
    );
}

#[test]
fn notes_trim_and_none_equals_empty() {
    let mut before = lesson("ma-1", START, END);
    before.note = None;
    let mut after = before.clone();
    after.note = Some("  \n\t".to_owned());

    assert!(
        diff(
            &snapshot(MON, MON, vec![before]),
            &snapshot(MON, MON, vec![after]),
        )
        .is_empty()
    );
}

#[test]
fn a_cached_html_note_and_its_plain_text_are_the_same_note() {
    let mut before = lesson("ma-1", START, END);
    before.note = Some("<p>Read <a href=\"https://example.org/k3\">chapter 3</a></p>".to_owned());
    let mut after = before.clone();
    after.note = Some("Read chapter 3".to_owned());

    assert!(
        diff(
            &snapshot(MON, MON, vec![before.clone()]),
            &snapshot(MON, MON, vec![after.clone()]),
        )
        .is_empty()
    );

    after.note = Some("Read chapter 4".to_owned());
    assert_eq!(
        diff(
            &snapshot(MON, MON, vec![before.clone()]),
            &snapshot(MON, MON, vec![after.clone()]),
        ),
        vec![ScheduleEvent::NoteUpdated {
            lesson: after.clone(),
            from: before.note,
            to: after.note,
        }],
        "a real edit still shows"
    );
}

#[test]
fn sliding_windows_only_compare_the_overlap() {
    let monday = lesson("mon", START, END);
    let tuesday = lesson("tue", "2026-12-08T08:15:00", "2026-12-08T09:45:00");
    let wednesday = lesson("wed", "2026-12-09T08:15:00", "2026-12-09T09:45:00");

    let events = diff(
        &snapshot(MON, TUE, vec![monday, tuesday.clone()]),
        &snapshot(TUE, "2026-12-09", vec![tuesday, wednesday]),
    );
    assert!(events.is_empty());
}

#[test]
fn disjoint_windows_produce_no_events() {
    let events = diff(
        &snapshot(MON, MON, vec![]),
        &snapshot(
            TUE,
            TUE,
            vec![lesson("tue", "2026-12-08T08:15:00", "2026-12-08T09:45:00")],
        ),
    );
    assert!(events.is_empty());
}

#[test]
fn duplicate_ids_choose_the_canonical_lesson_regardless_of_input_order() {
    let low = lesson("dup", START, END);
    let mut high = low.clone();
    high.subject = "Zysik B".to_owned();
    high.rooms = vec!["Lab 2".to_owned()];

    let first = diff(
        &snapshot(MON, MON, vec![low.clone(), high.clone()]),
        &snapshot(MON, MON, vec![]),
    );
    let second = diff(
        &snapshot(MON, MON, vec![high, low.clone()]),
        &snapshot(MON, MON, vec![]),
    );

    assert_eq!(first, second);
    assert_eq!(first, vec![ScheduleEvent::LessonCancelled { lesson: low }]);
}

#[test]
fn duplicate_ids_differing_only_in_status_prefer_the_normal_copy_in_any_order() {
    let normal = lesson("dup", START, END);
    let mut cancelled = normal.clone();
    cancelled.status = LessonStatus::Cancelled;
    let previous = snapshot(MON, MON, vec![normal.clone()]);

    for current in [
        vec![normal.clone(), cancelled.clone()],
        vec![cancelled.clone(), normal.clone()],
    ] {
        assert_eq!(diff(&previous, &snapshot(MON, MON, current)), vec![]);
    }
}

#[test]
fn output_is_sorted_by_start_then_id_then_fixed_variant_order() {
    let mut late = lesson("z-late", "2026-12-07T10:05:00", "2026-12-07T11:35:00");
    late.rooms = vec!["215".to_owned()];
    let mut early_b = lesson("b-early", START, END);
    early_b.rooms = vec!["215".to_owned()];
    let early_a = lesson("a-early", START, END);
    let mut baseline_late = late.clone();
    baseline_late.rooms = vec!["214".to_owned()];
    let mut baseline_early_b = early_b.clone();
    baseline_early_b.rooms = vec!["214".to_owned()];

    let expected = diff(
        &snapshot(MON, MON, vec![baseline_late, baseline_early_b]),
        &snapshot(
            MON,
            MON,
            vec![late.clone(), early_b.clone(), early_a.clone()],
        ),
    );
    let shuffled = diff(
        &snapshot(
            MON,
            MON,
            vec![baseline_early_b_fixture(), baseline_late_fixture()],
        ),
        &snapshot(MON, MON, vec![early_a, late, early_b]),
    );

    assert_eq!(expected, shuffled);
    let ids: Vec<_> = expected
        .iter()
        .map(|event| event.lesson().id.0.as_str())
        .collect();
    assert_eq!(ids, vec!["a-early", "b-early", "z-late"]);
    assert!(matches!(expected[0], ScheduleEvent::LessonAdded { .. }));
}

fn baseline_early_b_fixture() -> studica_core::Lesson {
    let mut value = lesson("b-early", START, END);
    value.rooms = vec!["214".to_owned()];
    value
}

fn baseline_late_fixture() -> studica_core::Lesson {
    let mut value = lesson("z-late", "2026-12-07T10:05:00", "2026-12-07T11:35:00");
    value.rooms = vec!["214".to_owned()];
    value
}

#[test]
fn cancelled_lesson_with_an_unchanged_cancelled_status_emits_nothing() {
    let mut before = lesson("ma-1", START, END);
    before.status = LessonStatus::Cancelled;
    let mut after = before.clone();
    after.rooms = vec!["999".to_owned()];
    after.time = TimeRange::new(
        common::datetime("2026-12-07T10:05:00"),
        common::datetime("2026-12-07T11:35:00"),
    );

    assert!(
        diff(
            &snapshot(MON, MON, vec![before]),
            &snapshot(MON, MON, vec![after]),
        )
        .is_empty()
    );
}

#[test]
fn blank_room_and_teacher_values_do_not_read_as_changes() {
    let mut before = lesson("ma-1", START, END);
    before.rooms = Vec::new();
    before.teachers = Vec::new();
    let mut after = before.clone();
    after.rooms = vec!["   ".to_owned()];
    after.teachers = vec!["".to_owned()];

    assert!(
        diff(
            &snapshot(MON, MON, vec![before]),
            &snapshot(MON, MON, vec![after]),
        )
        .is_empty(),
        "a whitespace-only room is not a move, and blank teachers are not a teacher change"
    );
}
