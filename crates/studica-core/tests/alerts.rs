//! Offline tests for deadline reminders, new-grade notices and the weekly preview: the pure
//! planners, the `announced` table and the poller wiring.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{date, datetime, lesson, snapshot};
use jiff::civil::Date;
use rand::SeedableRng;
use rand::rngs::StdRng;
use studica_core::alerts::{
    self, Alert, AlertOptions, DeadlineKind, DeadlineStage, KIND_DEADLINE, KIND_GRADE, KIND_WEEKLY,
    WeeklyPreview,
};
use studica_core::model::{
    AbsenceSummary, Assignment, AssignmentId, AssignmentStatus, Grade, GradeKind, Homework,
    HomeworkId, LessonStatus, StatisticsUpdate, WorkUpdate,
};
use studica_core::{
    Cache, DayRelation, EvaluationForm, Exam, ExamActivity, ExamActivityKind, ExamId, ExamType,
    PauseReason, PollMessage, PollOutcome, Poller, ScheduleEvent, ScheduleSnapshot, ScheduleSource,
    SourceError, TimeRange,
};
use tokio::sync::mpsc;

fn assignment(id: &str, due: &str, status: AssignmentStatus) -> Assignment {
    Assignment {
        id: AssignmentId(id.to_owned()),
        class_name: "Matematik A".to_owned(),
        title: format!("Opgave {id}"),
        due: datetime(due),
        status,
        grade: None,
        attachments: Vec::new(),
    }
}

fn homework(id: &str, due: Option<&str>, completed: bool) -> Homework {
    Homework {
        id: HomeworkId(id.to_owned()),
        class_name: "Dansk A".to_owned(),
        text: "private text".to_owned(),
        completed,
        lesson_id: None,
        due: due.map(datetime),
        attachments: Vec::new(),
    }
}

fn grade(subject: &str, label: &str, given: Option<&str>) -> Grade {
    Grade {
        class_name: subject.to_owned(),
        subject: subject.to_owned(),
        grade_label: label.to_owned(),
        kind: GradeKind::Exam,
        exam_type: Some("EKS".to_owned()),
        given_at: given.map(datetime),
        comment: None,
        level: None,
    }
}

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

fn deadline_items(plan: &alerts::Plan) -> Vec<(DeadlineStage, usize)> {
    plan.alerts
        .iter()
        .map(|alert| match alert {
            Alert::Deadlines { stage, items, .. } => (*stage, items.len()),
            other => panic!("unexpected alert {other:?}"),
        })
        .collect()
}

// --- deadline stages -----------------------------------------------------------------

#[test]
fn stage_times_are_the_evening_before_and_three_hours_before() {
    let (evening, soon) = alerts::stage_times(datetime("2026-12-11T23:59:00")).unwrap();
    assert_eq!(evening, datetime("2026-12-10T18:00:00"));
    assert_eq!(soon, Some(datetime("2026-12-11T20:59:00")));
}

#[test]
fn the_second_reminder_is_never_in_the_night_and_needs_a_useful_lead() {
    // 08:00 deadline: three hours before would be 05:00, so it waits for 07:00.
    let (_, soon) = alerts::stage_times(datetime("2026-12-11T08:00:00")).unwrap();
    assert_eq!(soon, Some(datetime("2026-12-11T07:00:00")));
    // 07:20 leaves 20 minutes after 07:00: too short, so only the evening reminder exists.
    let (_, soon) = alerts::stage_times(datetime("2026-12-11T07:20:00")).unwrap();
    assert_eq!(soon, None);
    let (_, soon) = alerts::stage_times(datetime("2026-12-11T07:30:00")).unwrap();
    assert_eq!(soon, Some(datetime("2026-12-11T07:00:00")));
}

#[test]
fn nothing_is_due_before_the_evening_before() {
    let open = [assignment(
        "a",
        "2026-12-11T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let plan = alerts::plan_deadlines(&open, &[], &none(), datetime("2026-12-10T17:59:00"));
    assert!(plan.alerts.is_empty() && plan.announce.is_empty());
}

#[test]
fn the_evening_reminder_coalesces_assignments_and_homework_into_one_alert() {
    let assignments = [
        assignment("a", "2026-12-11T12:00:00", AssignmentStatus::NotHandedIn),
        assignment("b", "2026-12-11T09:00:00", AssignmentStatus::NotHandedIn),
    ];
    let homeworks = [homework("h", Some("2026-12-11T08:15:00"), false)];
    let plan = alerts::plan_deadlines(
        &assignments,
        &homeworks,
        &none(),
        datetime("2026-12-10T18:00:00"),
    );
    assert_eq!(deadline_items(&plan), vec![(DeadlineStage::Evening, 3)]);
    let Alert::Deadlines { items, .. } = &plan.alerts[0] else {
        unreachable!()
    };
    // Sorted by deadline; homework carries no free text.
    assert_eq!(items[0].kind, DeadlineKind::Homework);
    assert_eq!(items[0].title, "");
    assert_eq!(items[0].day, DayRelation::Tomorrow);
    assert_eq!(items[1].title, "Opgave b");
    assert_eq!(plan.announce.len(), 3);
}

#[test]
fn handed_in_late_graded_done_and_dateless_items_never_remind() {
    let assignments = [
        assignment("hi", "2026-12-11T12:00:00", AssignmentStatus::HandedIn),
        assignment("late", "2026-12-11T12:00:00", AssignmentStatus::Late),
        assignment("graded", "2026-12-11T12:00:00", AssignmentStatus::Graded),
    ];
    let homeworks = [
        homework("done", Some("2026-12-11T12:00:00"), true),
        homework("nodate", None, false),
    ];
    let plan = alerts::plan_deadlines(
        &assignments,
        &homeworks,
        &none(),
        datetime("2026-12-11T10:00:00"),
    );
    assert!(plan.alerts.is_empty());
}

#[test]
fn an_item_whose_deadline_passed_gets_no_reminder() {
    let open = [assignment(
        "a",
        "2026-12-11T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let plan = alerts::plan_deadlines(&open, &[], &none(), datetime("2026-12-11T12:00:00"));
    assert!(plan.alerts.is_empty() && plan.announce.is_empty());
}

#[test]
fn the_soon_reminder_follows_the_evening_one_and_each_is_sent_once() {
    let open = [assignment(
        "a",
        "2026-12-11T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let mut announced = none();
    let mut stages = Vec::new();
    for now in [
        "2026-12-10T18:00:00",
        "2026-12-10T18:20:00",
        "2026-12-11T08:00:00",
        "2026-12-11T09:00:00",
        "2026-12-11T09:20:00",
        "2026-12-11T11:00:00",
    ] {
        let plan = alerts::plan_deadlines(&open, &[], &announced, datetime(now));
        stages.extend(deadline_items(&plan).into_iter().map(|(stage, _)| stage));
        announced.extend(plan.announce);
    }
    assert_eq!(stages, vec![DeadlineStage::Evening, DeadlineStage::Soon]);
}

#[test]
fn a_late_wakeup_shows_only_the_latest_stage_and_records_both() {
    let open = [assignment(
        "a",
        "2026-12-11T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let plan = alerts::plan_deadlines(&open, &[], &none(), datetime("2026-12-11T10:00:00"));
    assert_eq!(deadline_items(&plan), vec![(DeadlineStage::Soon, 1)]);
    assert_eq!(plan.announce.len(), 2);
    let Alert::Deadlines { items, .. } = &plan.alerts[0] else {
        unreachable!()
    };
    assert_eq!(items[0].day, DayRelation::Today);
}

#[test]
fn a_moved_deadline_is_reminded_again() {
    let first = [assignment(
        "a",
        "2026-12-11T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let now = datetime("2026-12-10T18:00:00");
    let plan = alerts::plan_deadlines(&first, &[], &none(), now);
    let announced: BTreeSet<String> = plan.announce.into_iter().collect();
    let moved = [assignment(
        "a",
        "2026-12-12T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let again = alerts::plan_deadlines(&moved, &[], &announced, datetime("2026-12-11T18:00:00"));
    assert_eq!(deadline_items(&again), vec![(DeadlineStage::Evening, 1)]);
}

#[test]
fn next_wakeup_is_the_earliest_unannounced_stage_and_the_weekly_moment() {
    let open = [assignment(
        "a",
        "2026-12-11T12:00:00",
        AssignmentStatus::NotHandedIn,
    )];
    let options = AlertOptions::default();
    // Friday: the evening reminder is the next thing.
    assert_eq!(
        alerts::next_wakeup(
            &open,
            &[],
            &none(),
            &none(),
            options,
            datetime("2026-12-09T10:00:00")
        ),
        Some(datetime("2026-12-10T18:00:00"))
    );
    // Both announced: only Sunday 19:00 remains.
    let announced: BTreeSet<String> =
        alerts::plan_deadlines(&open, &[], &none(), datetime("2026-12-11T10:00:00"))
            .announce
            .into_iter()
            .collect();
    assert_eq!(
        alerts::next_wakeup(
            &open,
            &[],
            &announced,
            &none(),
            options,
            datetime("2026-12-11T10:00:00")
        ),
        Some(datetime("2026-12-13T19:00:00"))
    );
    // Disabled: nothing to wake for.
    let off = AlertOptions {
        deadlines: false,
        grades: false,
        weekly: false,
        paused: false,
    };
    assert_eq!(
        alerts::next_wakeup(
            &open,
            &[],
            &none(),
            &none(),
            off,
            datetime("2026-12-09T10:00:00")
        ),
        None
    );
}

#[test]
fn next_wakeup_looks_strictly_past_now_and_picks_the_earliest_of_all_items() {
    let deadlines_only = AlertOptions {
        weekly: false,
        ..AlertOptions::default()
    };
    // The later deadline is listed first; the earlier one's evening reminder still wins.
    let open = [
        assignment(
            "later",
            "2026-12-12T12:00:00",
            AssignmentStatus::NotHandedIn,
        ),
        assignment(
            "sooner",
            "2026-12-11T12:00:00",
            AssignmentStatus::NotHandedIn,
        ),
    ];
    let wake = |announced: &BTreeSet<String>, now: &str| {
        alerts::next_wakeup(
            &open[1..],
            &[],
            announced,
            &none(),
            deadlines_only,
            datetime(now),
        )
    };
    assert_eq!(
        alerts::next_wakeup(
            &open,
            &[],
            &none(),
            &none(),
            deadlines_only,
            datetime("2026-12-09T10:00:00")
        ),
        Some(datetime("2026-12-10T18:00:00"))
    );
    // A stage due exactly now is not a future wakeup.
    assert_eq!(
        wake(&none(), "2026-12-10T18:00:00"),
        Some(datetime("2026-12-11T09:00:00"))
    );
    // Only the evening stage announced: the soon stage is still ahead.
    let evening: BTreeSet<String> =
        alerts::plan_deadlines(&open[1..], &[], &none(), datetime("2026-12-10T18:00:00"))
            .announce
            .into_iter()
            .collect();
    assert_eq!(
        wake(&evening, "2026-12-10T12:00:00"),
        Some(datetime("2026-12-11T09:00:00"))
    );
}

#[test]
fn next_wakeup_at_the_weekly_moment_waits_for_the_next_sunday_unless_announced() {
    let weekly_only = AlertOptions {
        deadlines: false,
        ..AlertOptions::default()
    };
    let wake = |announced: &BTreeSet<String>, now: &str| {
        alerts::next_wakeup(&[], &[], &none(), announced, weekly_only, datetime(now))
    };
    // 2026-12-13 is a Sunday.
    assert_eq!(
        wake(&none(), "2026-12-13T19:00:00"),
        Some(datetime("2026-12-20T19:00:00"))
    );
    assert_eq!(
        wake(&none(), "2026-12-13T10:00:00"),
        Some(datetime("2026-12-13T19:00:00"))
    );
    let announced: BTreeSet<String> = ["2026-12-14".to_owned()].into_iter().collect();
    assert_eq!(wake(&announced, "2026-12-13T10:00:00"), None);
}

// --- grades --------------------------------------------------------------------------

#[test]
fn the_first_grade_pass_seeds_silently() {
    let grades = [grade("Matematik", "10", Some("2026-05-20T00:00:00"))];
    let now = datetime("2026-12-11T10:00:00");
    let plan = alerts::plan_grades(&grades, &none(), false, true, now);
    assert!(plan.alerts.is_empty());
    assert_eq!(plan.announce.len(), 1, "recorded so it is never announced");
}

#[test]
fn a_disabled_notice_still_records_grades_so_enabling_later_does_not_flood() {
    let grades = [grade("Matematik", "10", None)];
    let now = datetime("2026-12-11T10:00:00");
    let plan = alerts::plan_grades(&grades, &none(), true, false, now);
    assert!(plan.alerts.is_empty());
    let announced: BTreeSet<String> = plan.announce.into_iter().collect();
    let later = alerts::plan_grades(&grades, &announced, true, true, now);
    assert!(later.alerts.is_empty() && later.announce.is_empty());
}

#[test]
fn new_grades_after_the_baseline_make_one_alert_and_only_once() {
    let old = grade("Matematik", "10", Some("2026-05-20T00:00:00"));
    let mut announced: BTreeSet<String> = [alerts::grade_key(&old)].into_iter().collect();
    let now = datetime("2026-12-11T10:00:00");
    let grades = [
        old.clone(),
        grade("Dansk", "7", Some("2026-12-10T00:00:00")),
        grade("Fysik", "12", Some("2026-12-10T00:00:00")),
    ];
    let plan = alerts::plan_grades(&grades, &announced, true, true, now);
    let [Alert::NewGrades { grades: new, .. }] = plan.alerts.as_slice() else {
        panic!("one alert expected: {:?}", plan.alerts);
    };
    assert_eq!(
        new.iter().map(|g| g.subject.as_str()).collect::<Vec<_>>(),
        vec!["Dansk", "Fysik"]
    );
    announced.extend(plan.announce);
    let again = alerts::plan_grades(&grades, &announced, true, true, now);
    assert!(again.alerts.is_empty());
}

#[test]
fn a_stored_key_without_an_occurrence_suffix_still_suppresses_the_first_grade() {
    // Rows written before occurrences existed hold the bare key: they must keep suppressing the
    // grade they announced, so an upgrade announces nothing old.
    let only = grade("Matematik", "12", Some("2026-12-10T00:00:00"));
    let announced: BTreeSet<String> = [alerts::grade_key(&only)].into_iter().collect();
    let now = datetime("2026-12-11T10:00:00");
    let plan = alerts::plan_grades(&[only], &announced, true, true, now);
    assert!(plan.alerts.is_empty(), "the stored grade is old news");
    assert!(plan.announce.is_empty());
}

#[test]
fn a_second_identical_grade_on_one_day_is_announced_not_swallowed() {
    // Two grades a school can legitimately record identically on one day (the same subject,
    // kind, exam type and label). The first was announced by the baseline; the second must
    // still be shown.
    let first = grade("Matematik", "12", Some("2026-12-10T00:00:00"));
    let announced: BTreeSet<String> = [alerts::grade_key(&first)].into_iter().collect();
    let now = datetime("2026-12-11T10:00:00");
    let plan = alerts::plan_grades(&[first.clone(), first.clone()], &announced, true, true, now);
    let [Alert::NewGrades { grades: new, .. }] = plan.alerts.as_slice() else {
        panic!("one alert expected: {:?}", plan.alerts);
    };
    assert_eq!(new.len(), 1, "only the second occurrence is new");
    assert_eq!(
        plan.announce,
        vec![format!("{}#2", alerts::grade_key(&first))],
        "the occurrence number keeps the second grade out of the first's row"
    );

    // In one sync both occurrences are shown at once, each under its own key.
    let plan = alerts::plan_grades(&[first.clone(), first.clone()], &none(), true, true, now);
    let [Alert::NewGrades { grades: new, .. }] = plan.alerts.as_slice() else {
        panic!("one alert expected: {:?}", plan.alerts);
    };
    assert_eq!(new.len(), 2);
    assert_eq!(
        plan.announce,
        vec![
            alerts::grade_key(&first),
            format!("{}#2", alerts::grade_key(&first))
        ]
    );
    // And a third one gets its own key again.
    let plan = alerts::plan_grades(
        &[first.clone(), first.clone(), first.clone()],
        &none(),
        true,
        true,
        now,
    );
    assert_eq!(plan.announce.len(), 3);
}

fn grade_full(
    subject: &str,
    label: &str,
    kind: GradeKind,
    exam_type: Option<&str>,
    given: Option<&str>,
    comment: Option<&str>,
) -> Grade {
    Grade {
        class_name: subject.to_owned(),
        subject: subject.to_owned(),
        grade_label: label.to_owned(),
        kind,
        exam_type: exam_type.map(str::to_owned),
        given_at: given.map(datetime),
        comment: comment.map(str::to_owned),
        level: None,
    }
}

/// Every ordering of `items`, so a test can prove the output does not depend on input order.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for index in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(index);
        for mut tail in permutations(&rest) {
            let mut one = vec![head.clone()];
            one.append(&mut tail);
            all.push(one);
        }
    }
    all
}

#[test]
fn the_grade_alert_order_is_total_and_independent_of_input_order() {
    // Same subject and label several times over, told apart only by kind, exam type, date and
    // comment: a (subject, label) sort leaves those in input order, which this catches.
    let grades = vec![
        grade_full(
            "Matematik",
            "10",
            GradeKind::Exam,
            Some("EKS"),
            Some("2026-12-10T00:00:00"),
            None,
        ),
        grade_full(
            "Matematik",
            "10",
            GradeKind::Term,
            Some("GST"),
            Some("2026-12-09T00:00:00"),
            Some("God mundtlig"),
        ),
        grade_full(
            "Dansk",
            "7",
            GradeKind::Term,
            Some("GST"),
            Some("2026-12-10T00:00:00"),
            None,
        ),
        grade_full(
            "Matematik",
            "10",
            GradeKind::Term,
            Some("GST"),
            Some("2026-12-09T00:00:00"),
            None,
        ),
    ];
    let now = datetime("2026-12-11T10:00:00");
    let expected = alerts::plan_grades(&grades, &none(), true, true, now);
    let [Alert::NewGrades { grades: new, .. }] = expected.alerts.as_slice() else {
        panic!("one alert expected: {:?}", expected.alerts);
    };
    // Subject, then kind (term before exam), then exam type, date, label, comment.
    assert_eq!(
        new.iter()
            .map(|grade| (grade.subject.as_str(), grade.kind, grade.label.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("Dansk", GradeKind::Term, "7"),
            ("Matematik", GradeKind::Term, "10"),
            ("Matematik", GradeKind::Term, "10"),
            ("Matematik", GradeKind::Exam, "10"),
        ]
    );
    for permutation in permutations(&grades) {
        assert_eq!(
            alerts::plan_grades(&permutation, &none(), true, true, now),
            expected,
            "the alert must not depend on the order the cache returned the grades in"
        );
    }
}

// --- weekly preview -------------------------------------------------------------------

#[test]
fn the_weekly_preview_is_due_sunday_evening_until_monday_morning() {
    // 2026-12-13 is a Sunday.
    assert_eq!(weekly(datetime("2026-12-13T18:59:00")), None);
    assert_eq!(
        weekly(datetime("2026-12-13T19:00:00")),
        Some(date("2026-12-14"))
    );
    assert_eq!(
        weekly(datetime("2026-12-14T06:59:00")),
        Some(date("2026-12-14"))
    );
    assert_eq!(weekly(datetime("2026-12-14T07:00:00")), None);
    assert_eq!(weekly(datetime("2026-12-12T20:00:00")), None);
}

fn weekly(now: jiff::civil::DateTime) -> Option<Date> {
    alerts::weekly_due(now)
}

fn changed(id: &str, day: &str) -> ScheduleEvent {
    ScheduleEvent::RoomChanged {
        lesson: lesson(id, &format!("{day}T08:00:00"), &format!("{day}T09:00:00")),
        from: vec!["1".to_owned()],
        to: vec!["2".to_owned()],
    }
}

#[test]
fn the_weekly_preview_counts_changes_cancellations_deadlines_and_exams() {
    let mut cancelled = lesson("c", "2026-12-15T08:00:00", "2026-12-15T09:00:00");
    cancelled.status = LessonStatus::Cancelled;
    let outside = lesson("x", "2026-12-21T08:00:00", "2026-12-21T09:00:00");
    let lessons = [
        cancelled.clone(),
        lesson("r", "2026-12-16T08:00:00", "2026-12-16T09:00:00"),
        outside,
    ];
    let events = [
        changed("r", "2026-12-16"),
        changed("r", "2026-12-16"),
        // Cancelled lessons count once, as cancelled, not as a change.
        ScheduleEvent::RoomChanged {
            lesson: cancelled,
            from: vec![],
            to: vec!["3".to_owned()],
        },
        changed("x", "2026-12-21"),
    ];
    let assignments = [
        assignment("in", "2026-12-17T10:00:00", AssignmentStatus::NotHandedIn),
        assignment("done", "2026-12-17T10:00:00", AssignmentStatus::HandedIn),
        assignment("out", "2026-12-21T10:00:00", AssignmentStatus::NotHandedIn),
    ];
    let homeworks = [homework("h", Some("2026-12-18T08:00:00"), false)];
    let preview = alerts::weekly_preview(
        date("2026-12-14"),
        &lessons,
        &events,
        &assignments,
        &homeworks,
        &[],
    );
    assert_eq!(
        preview,
        WeeklyPreview {
            week_start: date("2026-12-14"),
            changes: 1,
            cancelled: 1,
            deadlines: 2,
            exams: 0,
        }
    );
}

#[test]
fn a_cancelled_lesson_is_not_also_counted_as_a_change() {
    let mut cancelled = lesson("c", "2026-12-15T08:00:00", "2026-12-15T09:00:00");
    cancelled.status = LessonStatus::Cancelled;
    let events = [
        changed("r", "2026-12-16"),
        changed("s", "2026-12-17"),
        ScheduleEvent::RoomChanged {
            lesson: cancelled.clone(),
            from: vec![],
            to: vec!["3".to_owned()],
        },
    ];
    let preview = alerts::weekly_preview(date("2026-12-14"), &[cancelled], &events, &[], &[], &[]);
    assert_eq!((preview.changes, preview.cancelled), (2, 1));
}

fn exam(id: &str, start: &str, end: &str) -> Exam {
    Exam {
        id: ExamId(id.to_owned()),
        subject: "Matematik A".to_owned(),
        exam_type: ExamType::Exam,
        evaluation_form: EvaluationForm::Written,
        examination_rooms: vec![],
        preparation_rooms: vec![],
        activities: vec![ExamActivity {
            kind: ExamActivityKind::Exam,
            time: TimeRange::new(datetime(start), datetime(end)),
        }],
    }
}

#[test]
fn the_weekly_preview_counts_only_exams_that_overlap_the_week() {
    let exams = [
        exam("before", "2026-12-10T09:00:00", "2026-12-10T13:00:00"),
        // Starts the week before and runs into Monday: overlaps.
        exam("into", "2026-12-11T09:00:00", "2026-12-14T13:00:00"),
        exam("inside", "2026-12-16T09:00:00", "2026-12-16T13:00:00"),
        exam("after", "2026-12-21T09:00:00", "2026-12-21T13:00:00"),
    ];
    let preview = alerts::weekly_preview(date("2026-12-14"), &[], &[], &[], &[], &exams);
    assert_eq!(preview.exams, 2);
}

#[test]
fn any_single_count_makes_the_weekly_preview_worth_sending() {
    let empty = alerts::weekly_preview(date("2026-12-14"), &[], &[], &[], &[], &[]);
    assert!(empty.is_empty());
    for preview in [
        WeeklyPreview {
            changes: 1,
            ..empty
        },
        WeeklyPreview {
            cancelled: 1,
            ..empty
        },
        WeeklyPreview {
            deadlines: 1,
            ..empty
        },
        WeeklyPreview { exams: 1, ..empty },
    ] {
        assert!(!preview.is_empty(), "{preview:?}");
    }
}

#[test]
fn alert_ids_differ_between_kinds_and_deadline_stages() {
    let at = datetime("2026-12-13T19:00:00");
    let preview = WeeklyPreview {
        week_start: date("2026-12-14"),
        changes: 1,
        cancelled: 0,
        deadlines: 0,
        exams: 0,
    };
    let ids: BTreeSet<String> = [
        Alert::Deadlines {
            at,
            stage: DeadlineStage::Evening,
            items: vec![],
        },
        Alert::Deadlines {
            at,
            stage: DeadlineStage::Soon,
            items: vec![],
        },
        Alert::NewGrades { at, grades: vec![] },
        Alert::Weekly { at, preview },
    ]
    .iter()
    .map(Alert::id)
    .collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
}

#[test]
fn an_empty_preview_is_skipped_and_a_sent_one_never_repeats() {
    let now = datetime("2026-12-13T19:00:00");
    let empty = alerts::weekly_preview(date("2026-12-14"), &[], &[], &[], &[], &[]);
    assert!(alerts::plan_weekly(empty, &none(), now).alerts.is_empty());
    let full = WeeklyPreview {
        deadlines: 2,
        ..empty
    };
    let plan = alerts::plan_weekly(full, &none(), now);
    assert_eq!(plan.alerts.len(), 1);
    let announced: BTreeSet<String> = plan.announce.into_iter().collect();
    assert!(alerts::plan_weekly(full, &announced, now).alerts.is_empty());
}

// --- cache ---------------------------------------------------------------------------

#[test]
fn announced_keys_persist_idempotently_per_kind() {
    let cache = Cache::open_in_memory().unwrap();
    let at = datetime("2026-12-10T18:00:00");
    cache
        .mark_announced(KIND_DEADLINE, &["k1".to_owned(), "k2".to_owned()], at)
        .unwrap();
    cache
        .mark_announced(KIND_DEADLINE, &["k1".to_owned()], at)
        .unwrap();
    cache
        .mark_announced(KIND_GRADE, &["g".to_owned()], at)
        .unwrap();
    assert_eq!(cache.load_announced(KIND_DEADLINE).unwrap().len(), 2);
    assert_eq!(cache.load_announced(KIND_GRADE).unwrap().len(), 1);
    assert!(cache.load_announced(KIND_WEEKLY).unwrap().is_empty());
}

#[test]
fn purge_clears_everything_and_clear_work_resets_grade_and_deadline_state() {
    let cache = Cache::open_in_memory().unwrap();
    let at = datetime("2026-12-10T18:00:00");
    for kind in [KIND_DEADLINE, KIND_GRADE, KIND_WEEKLY] {
        cache.mark_announced(kind, &["k".to_owned()], at).unwrap();
    }
    cache.set_grades_seeded(at).unwrap();
    cache.clear_work().unwrap();
    assert!(cache.load_announced(KIND_DEADLINE).unwrap().is_empty());
    assert!(cache.load_announced(KIND_GRADE).unwrap().is_empty());
    assert_eq!(cache.load_announced(KIND_WEEKLY).unwrap().len(), 1);
    assert!(!cache.grades_seeded().unwrap());

    cache.set_grades_seeded(at).unwrap();
    cache.purge().unwrap();
    assert!(cache.load_announced(KIND_WEEKLY).unwrap().is_empty());
    assert!(!cache.grades_seeded().unwrap());
}

#[test]
fn retention_drops_old_deadline_and_weekly_rows_but_keeps_grade_rows() {
    let cache = Cache::open_in_memory().unwrap();
    let old = datetime("2026-09-01T18:00:00");
    for kind in [KIND_DEADLINE, KIND_GRADE, KIND_WEEKLY] {
        cache.mark_announced(kind, &["k".to_owned()], old).unwrap();
    }
    cache.prune(datetime("2026-12-10T06:00:00")).unwrap();
    assert!(cache.load_announced(KIND_DEADLINE).unwrap().is_empty());
    assert!(cache.load_announced(KIND_WEEKLY).unwrap().is_empty());
    assert_eq!(cache.load_announced(KIND_GRADE).unwrap().len(), 1);
}

#[test]
fn a_version_six_database_upgrades_and_gains_the_announced_table() {
    let dir = std::env::temp_dir().join(format!("lectica-alerts-migrate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.db");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
    }
    let cache = Cache::open(&path).unwrap();
    assert!(cache.load_announced(KIND_GRADE).unwrap().is_empty());
    drop(cache);
    let connection = rusqlite::Connection::open(&path).unwrap();
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 7);
    drop(connection);
    let _ = std::fs::remove_dir_all(&dir);
}

// --- poller --------------------------------------------------------------------------

#[derive(Clone)]
struct Source {
    work: Arc<Mutex<WorkUpdate>>,
}

impl ScheduleSource for Source {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        let snapshot = snapshot(&from.to_string(), &to.to_string(), Vec::new());
        async move { Ok(snapshot) }
    }

    fn fetch_work(
        &self,
        _from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<WorkUpdate, SourceError>> + Send {
        let work = self.work.lock().unwrap().clone();
        async move { Ok(work) }
    }
}

fn stats(grades: Vec<Grade>) -> Option<StatisticsUpdate> {
    Some(StatisticsUpdate {
        absence: AbsenceSummary {
            overall_percent: None,
            overall_hours: None,
            overall_registrations: 0,
            overall_partial_registrations: 0,
            per_subject: Vec::new(),
        },
        grades,
    })
}

fn drain(receiver: &mut mpsc::Receiver<PollMessage>) -> Vec<Alert> {
    let mut alerts = Vec::new();
    while let Ok(message) = receiver.try_recv() {
        if let PollMessage::Alerts(mut batch) = message {
            alerts.append(&mut batch);
        }
    }
    alerts
}

fn poller(work: WorkUpdate) -> (Poller<Source>, Source, mpsc::Receiver<PollMessage>) {
    let (sender, receiver) = mpsc::channel(32);
    let source = Source {
        work: Arc::new(Mutex::new(work)),
    };
    (
        Poller::new(source.clone(), Cache::open_in_memory().unwrap(), sender),
        source,
        receiver,
    )
}

#[tokio::test]
async fn the_poller_delivers_a_reminder_once_and_is_awake_for_the_next_one() {
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-11T12:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    let (mut poller, _source, mut receiver) = poller(work);
    let mut rng = StdRng::seed_from_u64(1);

    // Thursday afternoon: nothing yet, and the poller schedules itself for 18:00, not the
    // 20-minute weekday interval.
    let outcome = poller
        .sync(datetime("2026-12-10T17:50:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
    let delay = outcome.next_delay().unwrap();
    assert!(
        delay <= Duration::from_secs(10 * 60 + 5),
        "woken for 18:00: {delay:?}"
    );

    poller
        .sync(datetime("2026-12-10T18:00:10"), &mut rng)
        .await
        .unwrap();
    let delivered = drain(&mut receiver);
    assert!(matches!(
        delivered.as_slice(),
        [Alert::Deadlines {
            stage: DeadlineStage::Evening,
            ..
        }]
    ));
    // A repeat sync, and a restart over the same cache, send nothing more.
    poller
        .sync(datetime("2026-12-10T18:20:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
}

#[tokio::test]
async fn grades_seed_silently_then_announce_only_new_ones_and_respect_the_toggle() {
    let mut work = WorkUpdate {
        statistics: stats(vec![grade("Matematik", "10", None)]),
        ..WorkUpdate::default()
    };
    let (mut poller, source, mut receiver) = poller(work.clone());
    let mut rng = StdRng::seed_from_u64(2);
    let now = datetime("2026-12-10T10:00:00");

    poller.sync(now, &mut rng).await.unwrap();
    assert!(drain(&mut receiver).is_empty(), "first sync seeds silently");

    work.statistics = stats(vec![
        grade("Matematik", "10", None),
        grade("Dansk", "7", Some("2026-12-10T00:00:00")),
    ]);
    *source.work.lock().unwrap() = work.clone();
    poller.sync(now, &mut rng).await.unwrap();
    let batch = drain(&mut receiver);
    let [Alert::NewGrades { grades, .. }] = batch.as_slice() else {
        panic!("one new-grade alert expected");
    };
    assert_eq!(grades.len(), 1);
    assert_eq!(grades[0].subject, "Dansk");

    // Switched off: a further grade is recorded silently ...
    poller.set_alert_options(AlertOptions {
        grades: false,
        ..AlertOptions::default()
    });
    work.statistics = stats(vec![
        grade("Matematik", "10", None),
        grade("Dansk", "7", Some("2026-12-10T00:00:00")),
        grade("Fysik", "4", Some("2026-12-11T00:00:00")),
    ]);
    *source.work.lock().unwrap() = work;
    poller.sync(now, &mut rng).await.unwrap();
    assert!(drain(&mut receiver).is_empty());
    // ... so turning it back on does not announce it.
    poller.set_alert_options(AlertOptions::default());
    poller.sync(now, &mut rng).await.unwrap();
    assert!(drain(&mut receiver).is_empty());
}

#[tokio::test]
async fn a_failed_statistics_call_does_not_touch_the_grade_baseline() {
    let (mut poller, source, mut receiver) = poller(WorkUpdate {
        statistics: None,
        ..WorkUpdate::default()
    });
    let mut rng = StdRng::seed_from_u64(3);
    let now = datetime("2026-12-10T10:00:00");
    poller.sync(now, &mut rng).await.unwrap();
    assert!(!poller.cache().grades_seeded().unwrap());
    *source.work.lock().unwrap() = WorkUpdate {
        statistics: stats(vec![grade("Matematik", "10", None)]),
        ..WorkUpdate::default()
    };
    poller.sync(now, &mut rng).await.unwrap();
    assert!(drain(&mut receiver).is_empty(), "the first real list seeds");
}

#[tokio::test]
async fn the_weekly_preview_is_sent_once_on_sunday_evening_and_skipped_when_empty() {
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-16T10:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    let (mut poller, source, mut receiver) = poller(work);
    let mut rng = StdRng::seed_from_u64(4);

    poller
        .sync(datetime("2026-12-13T18:30:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty(), "not yet 19:00");
    poller
        .sync(datetime("2026-12-13T19:05:00"), &mut rng)
        .await
        .unwrap();
    let batch = drain(&mut receiver);
    let [Alert::Weekly { preview, .. }] = batch.as_slice() else {
        panic!("one weekly preview expected");
    };
    assert_eq!(preview.deadlines, 1);
    assert_eq!(preview.week_start, date("2026-12-14"));
    poller
        .sync(datetime("2026-12-13T19:15:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty(), "never twice");

    // A week with nothing in it stays silent.
    *source.work.lock().unwrap() = WorkUpdate::default();
    poller
        .sync(datetime("2026-12-20T19:05:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());

    // The toggle off: nothing, even with content.
    *source.work.lock().unwrap() = WorkUpdate {
        assignments: vec![assignment(
            "b",
            "2026-12-23T10:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    poller.set_alert_options(AlertOptions {
        weekly: false,
        ..AlertOptions::default()
    });
    poller
        .sync(datetime("2026-12-20T19:10:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
}

#[tokio::test]
async fn a_paused_poller_delivers_nothing_and_records_nothing_until_it_is_unpaused() {
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-11T12:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    let (mut poller, _source, mut receiver) = poller(work);
    let mut rng = StdRng::seed_from_u64(8);
    poller.set_alert_options(AlertOptions {
        paused: true,
        ..AlertOptions::default()
    });

    // The evening reminder comes due while notifications are paused.
    poller
        .sync(datetime("2026-12-10T18:00:10"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
    assert!(
        poller
            .cache()
            .load_announced(KIND_DEADLINE)
            .unwrap()
            .is_empty(),
        "a paused alert is not announced, so it is not lost either"
    );

    // Unpausing still delivers it, exactly once.
    poller.set_alert_options(AlertOptions::default());
    poller
        .sync(datetime("2026-12-10T18:30:00"), &mut rng)
        .await
        .unwrap();
    let delivered = drain(&mut receiver);
    assert!(matches!(
        delivered.as_slice(),
        [Alert::Deadlines {
            stage: DeadlineStage::Evening,
            ..
        }]
    ));
    assert_eq!(
        poller.cache().load_announced(KIND_DEADLINE).unwrap().len(),
        1
    );
    poller
        .sync(datetime("2026-12-10T18:40:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty(), "and only once");
}

#[tokio::test]
async fn a_reminder_that_expired_while_paused_is_never_delivered_afterwards() {
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-11T12:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    let (mut poller, _source, mut receiver) = poller(work);
    let mut rng = StdRng::seed_from_u64(9);
    poller.set_alert_options(AlertOptions {
        paused: true,
        ..AlertOptions::default()
    });
    for now in ["2026-12-10T18:00:10", "2026-12-11T09:00:00"] {
        poller.sync(datetime(now), &mut rng).await.unwrap();
    }

    // Unpaused after the deadline: the evening and the "soon" stage both passed, so there is
    // nothing left to say — and nothing is recorded that would suppress a future reminder.
    poller.set_alert_options(AlertOptions::default());
    poller
        .sync(datetime("2026-12-11T12:30:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
    assert!(
        poller
            .cache()
            .load_announced(KIND_DEADLINE)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn only_the_latest_stage_survives_a_pause_that_ends_before_the_deadline() {
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-11T12:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    let (mut poller, _source, mut receiver) = poller(work);
    let mut rng = StdRng::seed_from_u64(10);
    poller.set_alert_options(AlertOptions {
        paused: true,
        ..AlertOptions::default()
    });
    poller
        .sync(datetime("2026-12-10T18:00:10"), &mut rng)
        .await
        .unwrap();
    poller
        .sync(datetime("2026-12-11T09:00:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());

    // Unpaused at 10:00 on the deadline day: the evening reminder is stale, the three-hours-
    // before one is still relevant, and only it is shown (and recorded).
    poller.set_alert_options(AlertOptions::default());
    poller
        .sync(datetime("2026-12-11T10:00:00"), &mut rng)
        .await
        .unwrap();
    let delivered = drain(&mut receiver);
    assert!(matches!(
        delivered.as_slice(),
        [Alert::Deadlines {
            stage: DeadlineStage::Soon,
            ..
        }]
    ));
}

#[tokio::test]
async fn a_weekly_preview_missed_while_paused_is_sent_late_only_inside_its_window() {
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-16T10:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    let (mut poller, source, mut receiver) = poller(work);
    let mut rng = StdRng::seed_from_u64(11);

    // Sunday 19:05 with notifications paused: the preview is neither shown nor recorded.
    poller.set_alert_options(AlertOptions {
        paused: true,
        ..AlertOptions::default()
    });
    poller
        .sync(datetime("2026-12-13T19:05:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
    assert!(
        poller
            .cache()
            .load_announced(KIND_WEEKLY)
            .unwrap()
            .is_empty()
    );

    // Unpaused on Monday morning, still inside the window: it is delivered once.
    poller.set_alert_options(AlertOptions::default());
    poller
        .sync(datetime("2026-12-14T06:00:00"), &mut rng)
        .await
        .unwrap();
    let delivered = drain(&mut receiver);
    assert!(matches!(
        delivered.as_slice(),
        [Alert::Weekly { preview, .. }] if preview.week_start == date("2026-12-14")
    ));
    poller
        .sync(datetime("2026-12-14T06:30:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());

    // The next week, paused through the whole window and unpaused after 07:00 on Monday: the
    // preview has expired, so it is not sent at all.
    *source.work.lock().unwrap() = WorkUpdate {
        assignments: vec![assignment(
            "b",
            "2026-12-23T10:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };
    poller.set_alert_options(AlertOptions {
        paused: true,
        ..AlertOptions::default()
    });
    poller
        .sync(datetime("2026-12-20T19:05:00"), &mut rng)
        .await
        .unwrap();
    poller.set_alert_options(AlertOptions::default());
    poller
        .sync(datetime("2026-12-21T07:30:00"), &mut rng)
        .await
        .unwrap();
    assert!(drain(&mut receiver).is_empty());
    assert!(
        !poller
            .cache()
            .load_announced(KIND_WEEKLY)
            .unwrap()
            .contains(&date("2026-12-21").to_string())
    );
}

/// Every message the poller sent, in order, so a test can assert the whole batch (an expiry
/// must not be accompanied by reminders).
fn all_messages(receiver: &mut mpsc::Receiver<PollMessage>) -> Vec<PollMessage> {
    let mut messages = Vec::new();
    while let Ok(message) = receiver.try_recv() {
        messages.push(message);
    }
    messages
}

/// A source whose schedule call always answers 401.
#[derive(Clone, Copy)]
struct Expired;

impl ScheduleSource for Expired {
    fn fetch(
        &self,
        _from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        // Nothing of `self` is captured: every call answers the same 401.
        let answer = Err(SourceError::Unauthorized);
        async move { answer }
    }

    fn fetch_work(
        &self,
        _from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<WorkUpdate, SourceError>> + Send {
        let answer = Ok(WorkUpdate::default());
        async move { answer }
    }
}

#[tokio::test]
async fn an_unauthorized_poll_signals_the_expiry_and_sends_no_reminders() {
    let (sender, mut receiver) = mpsc::channel(32);
    let mut poller = Poller::new(Expired, Cache::open_in_memory().unwrap(), sender);
    // A reminder is due at this moment: the expiry must win and it must not be sent.
    poller
        .cache()
        .save_work(&WorkUpdate {
            assignments: vec![assignment(
                "a",
                "2026-12-11T12:00:00",
                AssignmentStatus::NotHandedIn,
            )],
            ..WorkUpdate::default()
        })
        .unwrap();
    let mut rng = StdRng::seed_from_u64(5);

    assert_eq!(
        poller
            .sync(datetime("2026-12-10T18:00:10"), &mut rng)
            .await
            .unwrap(),
        PollOutcome::SessionExpired
    );
    assert!(poller.is_paused());
    assert_eq!(poller.pause_reason(), Some(PauseReason::SessionExpired));
    assert_eq!(
        all_messages(&mut receiver),
        vec![PollMessage::SessionExpired],
        "exactly one expiry, and no reminder"
    );

    // Paused: the next sync neither fetches nor reminds.
    assert_eq!(
        poller
            .sync(datetime("2026-12-10T18:20:00"), &mut rng)
            .await
            .unwrap(),
        PollOutcome::Paused {
            reason: PauseReason::SessionExpired
        }
    );
    assert!(all_messages(&mut receiver).is_empty());
}

#[tokio::test]
async fn a_fresh_poller_over_the_same_cache_sends_a_delivered_reminder_no_second_time() {
    let dir = std::env::temp_dir().join(format!("lectica-alerts-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.db");
    let work = WorkUpdate {
        assignments: vec![assignment(
            "a",
            "2026-12-11T12:00:00",
            AssignmentStatus::NotHandedIn,
        )],
        ..WorkUpdate::default()
    };

    {
        let (sender, mut receiver) = mpsc::channel(32);
        let source = Source {
            work: Arc::new(Mutex::new(work.clone())),
        };
        let mut poller = Poller::new(source, Cache::open(&path).unwrap(), sender);
        poller
            .sync(
                datetime("2026-12-10T18:00:10"),
                &mut StdRng::seed_from_u64(6),
            )
            .await
            .unwrap();
        assert_eq!(drain(&mut receiver).len(), 1, "the reminder is delivered");
    }

    // A restart over the same database: the announced row survives, so the reminder does not.
    let (sender, mut receiver) = mpsc::channel(32);
    let source = Source {
        work: Arc::new(Mutex::new(work)),
    };
    let mut poller = Poller::new(source, Cache::open(&path).unwrap(), sender);
    poller
        .sync(
            datetime("2026-12-10T18:30:00"),
            &mut StdRng::seed_from_u64(7),
        )
        .await
        .unwrap();
    assert!(
        drain(&mut receiver).is_empty(),
        "a delivered reminder never repeats after a restart"
    );
    drop(poller);
    let _ = std::fs::remove_dir_all(&dir);
}
