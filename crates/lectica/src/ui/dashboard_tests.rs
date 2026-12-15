//! The dashboard (key `1`, the start view): its cards, the links from each card to its full
//! view, and the split of grades and exams out of Absence into Grades.

use super::a11y_tests::{click, focused_key, runtime_for, runtime_sized};
use crate::app::{App, View};
use crate::scenes;
use rune::{ElementInfo, Runtime};

const PHONE: (f32, f32) = (412.0, 915.0);
const WIDE: (f32, f32) = (1600.0, 1000.0);

const CARDS: [(&str, View); 6] = [
    ("dashboard/next", View::Schedule),
    ("dashboard/today", View::Schedule),
    ("dashboard/deadlines", View::Assignments),
    ("dashboard/changes", View::Changes),
    ("dashboard/exams", View::Grades),
    ("dashboard/sync", View::Settings),
];

fn element(rt: &Runtime<App>, key: &str) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn has(rt: &Runtime<App>, key: &str) -> bool {
    element(rt, key).is_some()
}

#[test]
fn the_app_starts_on_the_dashboard() {
    assert_eq!(App::fixed_demo().view, View::Dashboard);
    let rt = runtime_for(|_| {});
    assert!(has(&rt, "dashboard/page"));
    let nav = element(&rt, "nav/dashboard");
    assert!(nav.is_some(), "the sidebar lists the dashboard");
}

#[test]
fn every_card_is_shown_and_links_to_its_full_view() {
    for (card, view) in CARDS {
        let mut rt = runtime_for(scenes::dashboard);
        assert!(has(&rt, card), "{card} is on the dashboard");
        let link = element(&rt, &format!("{card}/open"));
        assert!(
            link.as_ref()
                .is_some_and(|l| l.focusable && l.label.as_deref().is_some_and(|n| !n.is_empty())),
            "{card} has a named, focusable link: {link:?}"
        );
        click(&mut rt, &format!("{card}/open"));
        assert_eq!(rt.state.view, view, "{card}/open");
        assert_eq!(
            focused_key(&rt).as_deref(),
            Some(view.key()),
            "focus lands on the opened view's navigation item"
        );
    }
}

#[test]
fn the_phone_dashboard_has_every_card_in_one_column() {
    let rt = runtime_sized(scenes::phone_dashboard, PHONE);
    let mut lefts = Vec::new();
    for (card, _) in CARDS {
        let rect = element(&rt, card).map(|e| e.rect);
        assert!(rect.is_some(), "{card} is on the phone dashboard");
        lefts.extend(rect.map(|r| r[0]));
    }
    assert!(
        lefts.windows(2).all(|w| (w[0] - w[1]).abs() < 1.0),
        "one column: {lefts:?}"
    );
}

#[test]
fn a_wide_window_puts_the_cards_in_two_columns() {
    let rt = runtime_sized(scenes::dashboard, WIDE);
    let left = element(&rt, "dashboard/next").map(|e| e.rect[0]);
    let right = element(&rt, "dashboard/deadlines").map(|e| e.rect[0]);
    assert!(
        matches!((left, right), (Some(l), Some(r)) if r > l + 200.0),
        "{left:?} {right:?}"
    );
}

#[test]
fn a_lesson_on_the_dashboard_opens_its_details() {
    let mut rt = runtime_for(scenes::dashboard);
    let lesson = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .find(|k| k.starts_with("lesson/"));
    let Some(lesson) = lesson else {
        panic!("the dashboard lists a lesson");
    };
    click(&mut rt, &lesson);
    assert!(rt.state.selected.is_some(), "the lesson is selected");
    assert!(has(&rt, "detail"), "its slide-over opens");
}

#[test]
fn a_long_room_never_squeezes_a_long_subject_on_a_phone() {
    // Real names from a school: side by side, the room squeezed the subject to a word per line.
    let rt = runtime_sized(
        |s| {
            scenes::dashboard(s);
            for lesson in s.snapshot.lessons.iter_mut() {
                if lesson.subject == "Idræt C" {
                    lesson.subject = "SOP - info om mundtlig eksamen".to_owned();
                    lesson.rooms = vec!["CAR-C304-stort lokale".to_owned()];
                }
            }
        },
        PHONE,
    );
    let row = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.key.as_deref().is_some_and(|k| k.starts_with("lesson/"))
                && e.label.as_deref().is_some_and(|l| l.contains("SOP - info"))
        })
        .map(|e| e.rect);
    let Some([_, _, _, height]) = row else {
        panic!("the lesson is in Rest of today");
    };
    // Two subject lines and the room line under them, not four or more lines of subject.
    assert!(height <= 64.0, "the row is {height} px tall");
}

#[test]
fn a_deadline_opens_the_assignment_in_its_list() {
    let mut rt = runtime_for(scenes::dashboard);
    let deadline = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .find(|k| k.starts_with("dashboard/deadline/"));
    let Some(deadline) = deadline else {
        panic!("the dashboard lists an open hand-in");
    };
    let id = deadline
        .trim_start_matches("dashboard/deadline/")
        .to_owned();
    click(&mut rt, &deadline);
    assert_eq!(rt.state.view, View::Assignments);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(format!("assignment/{id}").as_str())
    );
}

#[test]
fn without_microsoft_the_deadline_card_says_how_to_connect() {
    let rt = runtime_for(scenes::dashboard_disconnected);
    assert!(has(&rt, "dashboard/deadlines/connect"));
    assert!(!rt.elements().iter().any(|e| {
        e.key
            .as_deref()
            .is_some_and(|k| k.starts_with("dashboard/deadline/"))
    }));
}

#[test]
fn a_quiet_dashboard_keeps_its_empty_states_distinct() {
    let rt = runtime_for(scenes::dashboard_quiet);
    for key in [
        "dashboard/today/none",
        "dashboard/changes/none",
        "dashboard/exams/none",
    ] {
        assert!(has(&rt, key), "{key}");
    }
}

#[test]
fn grades_hold_the_exams_and_absence_keeps_only_absence() {
    let rt = runtime_for(scenes::grades);
    for key in ["grades/exams-section", "grades/section", "grades/whatif"] {
        assert!(has(&rt, key), "Grades shows {key}");
    }
    let rt = runtime_for(scenes::absence);
    assert!(has(&rt, "absence/section"));
    for key in ["grades/exams-section", "grades/section", "grades/whatif"] {
        assert!(!has(&rt, key), "Absence no longer shows {key}");
    }
}

#[test]
fn the_grade_trend_spans_the_card() {
    let rt = runtime_sized(scenes::grades, WIDE);
    let trend = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("grades/") && k.ends_with("/trend"))
        })
        .map(|e| e.rect[2]);
    assert!(trend.is_some_and(|w| w > 500.0), "trend width {trend:?}");
}
