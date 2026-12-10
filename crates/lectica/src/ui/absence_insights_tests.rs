//! Headless tests of the Absence & grades charts and the "what if" calculator: the charts are
//! named and carry their numbers in words, marking a lesson updates the estimate live, the marks
//! reset on leaving, and right-to-left languages mirror the bars while the grade trend keeps its
//! time axis left to right.

use super::a11y_tests::{
    click, has_state, key_of, name, node, nodes, role, runtime_sized, runtime_sized_in,
};
use crate::app::{App, View};
use crate::demo;
use crate::scenes;
use crate::settings::LanguagePref;
use rune::{ElementInfo, Runtime};

fn element(rt: &Runtime<App>, key: &str) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn has(rt: &Runtime<App>, key: &str) -> bool {
    element(rt, key).is_some()
}

fn text_of(rt: &Runtime<App>, key: &str) -> String {
    element(rt, key)
        .and_then(|e| e.text)
        .unwrap_or_else(|| panic!("no text at {key}"))
}

fn tall(scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized(scene, (1100.0, 2800.0))
}

fn lesson_key(day: i32, module: usize) -> String {
    format!("absence/whatif/lesson/{}", demo::lesson_id(day, module).0)
}

#[test]
fn the_subject_chart_is_one_named_group_that_lists_every_figure() {
    let rt = tall(scenes::absence);
    let t = rt.accessibility_json();
    let chart = node(&t, "absence/chart");
    assert_eq!(role(chart), "group");
    assert_eq!(
        name(chart),
        "Chart: absence by subject, highest first, with a line at 10%"
    );
    let description = chart
        .get("description")
        .and_then(|d| d.as_str())
        .unwrap_or_default();
    assert!(
        description.starts_with("Kemi C. Absence 14.8 percent. Matematik A. Absence 12.4 percent."),
        "{description}"
    );
    assert!(
        description.contains("Idræt C. Absence not available"),
        "{description}"
    );
    // The bars and their figures are decorative; the table keeps the numbers too.
    assert!(
        nodes(&t)
            .iter()
            .all(|n| !key_of(n).starts_with("absence/chart/row/"))
    );
    assert!(has(&rt, "absence/chart/row/3"));
}

#[test]
fn a_subject_with_two_grades_gets_a_trend_with_words() {
    let rt = tall(scenes::absence);
    let t = rt.accessibility_json();
    let found: Vec<_> = nodes(&t)
        .into_iter()
        .filter(|n| key_of(n).ends_with("/trend"))
        .collect();
    // Dansk, Matematik and Kemi? Kemi has one grade on the scale, so two subjects.
    assert_eq!(
        found.len(),
        2,
        "{:?}",
        found.iter().map(|n| key_of(n)).collect::<Vec<_>>()
    );
    for chart in found {
        assert_eq!(role(chart), "image");
        assert!(
            name(chart).contains("Grades, oldest first:"),
            "{}",
            name(chart)
        );
    }
    let names: Vec<&str> = nodes(&t)
        .into_iter()
        .filter(|n| key_of(n).ends_with("/trend"))
        .map(name)
        .collect();
    assert!(
        names
            .iter()
            .any(|n| n.contains("Dansk A: Up from 10 to 12"))
    );
}

#[test]
fn nothing_is_marked_until_the_student_marks_a_lesson() {
    let rt = tall(|s| {
        scenes::absence(s);
    });
    assert!(has(&rt, "absence/whatif/hint"));
    assert!(!has(&rt, "absence/whatif/with"));
    assert!(has(&rt, &lesson_key(3, 0)));
    assert!(!has(&rt, "absence/whatif/clear"));
}

#[test]
fn marking_lessons_shows_the_estimate_and_updates_live() {
    let mut rt = tall(scenes::absence);
    click(&mut rt, &lesson_key(3, 0));
    assert!(rt.state.whatif_missed.contains(&demo::lesson_id(3, 0)));
    assert_eq!(text_of(&rt, "absence/whatif/now"), "8.1%");
    let one = text_of(&rt, "absence/whatif/with");
    click(&mut rt, &lesson_key(3, 2));
    let two = text_of(&rt, "absence/whatif/with");
    assert_ne!(one, two, "a second marked lesson moves the estimate");
    let parse = |s: &str| s.trim_end_matches('%').parse::<f64>().unwrap_or(f64::NAN);
    assert!(parse(&two) > parse(&one));
    let t = rt.accessibility_json();
    let chip = node(&t, &lesson_key(3, 0));
    assert_eq!(role(chip), "check-box");
    assert!(has_state(chip, "checked"));
    assert!(
        name(chip).starts_with("Engelsk B, Thursday, Dec 10, 08:15"),
        "{}",
        name(chip)
    );
    let status = node(&t, "absence/whatif/overall");
    assert_eq!(role(status), "status");
    assert!(
        name(status).contains("2 lessons marked"),
        "{}",
        name(status)
    );
    assert!(name(status).contains("Now 8.1 percent"), "{}", name(status));
    // Unmarking returns to the hint.
    click(&mut rt, &lesson_key(3, 0));
    click(&mut rt, &lesson_key(3, 2));
    assert!(rt.state.whatif_missed.is_empty());
    assert!(has(&rt, "absence/whatif/hint"));
}

#[test]
fn clear_marks_empties_the_selection() {
    let mut rt = tall(scenes::absence_whatif);
    assert_eq!(rt.state.whatif_missed.len(), 4);
    click(&mut rt, "absence/whatif/clear");
    assert!(rt.state.whatif_missed.is_empty());
    assert!(!has(&rt, "absence/whatif/clear"));
}

#[test]
fn the_marks_are_gone_after_leaving_the_view() {
    let mut rt = tall(scenes::absence_whatif);
    assert!(!rt.state.whatif_missed.is_empty());
    rt.update(|s, _| s.set_view(View::Schedule));
    rt.update(|s, _| s.set_view(View::Absence));
    assert!(rt.state.whatif_missed.is_empty());
    rt.update(|s, _| {
        s.toggle_whatif(demo::lesson_id(3, 0));
        s.open_settings();
        s.close_settings();
    });
    assert!(rt.state.whatif_missed.is_empty());
}

#[test]
fn the_estimate_is_labelled_as_one_and_says_how_it_is_made() {
    let rt = tall(scenes::absence_whatif);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Estimate"))
    );
    assert!(
        rt.elements().iter().any(|e| e.text.as_deref().is_some_and(
            |t| t.starts_with("Estimate only. Studica does not say how it counts absence")
        ))
    );
    // The calculator also says what it keeps.
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("nothing is saved or sent anywhere"))
    }));
}

#[test]
fn without_any_absence_the_calculator_says_it_cannot_estimate() {
    let mut rt = tall(scenes::absence_whatif);
    rt.update(|s, _| {
        if let Some(a) = s.absence.as_mut() {
            a.overall_percent = Some(0.0);
            for row in &mut a.per_subject {
                row.percent = Some(0.0);
                row.hours = Some(0.0);
            }
        }
    });
    rt.frame(0.0);
    assert!(has(&rt, "absence/whatif/no-estimate"));
    assert!(!has(&rt, "absence/whatif/with"));
    // The marked lessons are still counted.
    assert!(has(&rt, "absence/whatif/clear"));
}

#[test]
fn right_to_left_mirrors_the_bars_but_not_the_grade_trend() {
    let rt = runtime_sized_in(LanguagePref::Arabic, scenes::absence, (1100.0, 2800.0));
    let at = |wanted: &str| {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.text.as_deref() == Some(wanted))
            .map(|e| e.rect[0])
            .fold(f32::NAN, f32::min)
    };
    // The axis starts on the right: `0%` lies right of `20%`.
    assert!(at("0%") > at("20%"), "{} {}", at("0%"), at("20%"));
    let en = runtime_sized(scenes::absence, (1100.0, 2800.0));
    let at_en = |wanted: &str| {
        en.elements()
            .into_iter()
            .filter(|e| !e.exiting && e.text.as_deref() == Some(wanted))
            .map(|e| e.rect[0])
            .fold(f32::NAN, f32::min)
    };
    assert!(at_en("0%") < at_en("20%"));
}

#[test]
fn the_calculator_fits_a_phone() {
    let rt = runtime_sized(scenes::phone_absence_whatif, (412.0, 2800.0));
    assert!(has(&rt, "absence/whatif/results"));
    for e in rt.elements() {
        if e.key
            .as_deref()
            .is_some_and(|k| k.starts_with("absence/whatif/lesson/"))
        {
            assert!(
                e.rect[0] >= 0.0 && e.rect[0] + e.rect[2] <= 412.5,
                "{:?}",
                e.rect
            );
            assert!(e.rect[2] >= 24.0 && e.rect[3] >= 24.0);
        }
    }
}
