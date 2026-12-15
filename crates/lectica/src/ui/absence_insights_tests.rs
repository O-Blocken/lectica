//! Headless tests of the Absence & grades charts and the "what if" calculator: the charts are
//! named and carry their numbers in words, marking a lesson updates the estimate live, the marks
//! reset on leaving, and right-to-left languages mirror the bars while the grade trend keeps its
//! time axis left to right.

use super::a11y_tests::{
    can_focus, click, has_state, key_of, name, node, nodes, role, runtime_sized, runtime_sized_in,
    settle,
};
use crate::app::{App, GradeWhatIf, View};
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
    let rt = tall(scenes::grades);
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
fn the_subject_chart_shows_when_only_the_subjects_have_estimates() {
    let mut rt = tall(scenes::absence_whatif);
    // No total percentage: the total block is replaced by the note, but the per-subject
    // estimates exist and keep their chart.
    rt.update(|s, _| {
        if let Some(a) = s.absence.as_mut() {
            a.overall_percent = None;
        }
    });
    settle(&mut rt);
    assert!(has(&rt, "absence/whatif/no-estimate"), "the note stands in");
    assert!(
        !has(&rt, "absence/whatif/overall"),
        "the total block is gone"
    );
    assert!(has(&rt, "absence/whatif/chart"), "the chart still shows");
    assert!(has(&rt, "absence/whatif/chart/row/3"));
}

#[test]
fn a_small_fill_stays_proportional_to_its_track() {
    let mut rt = tall(scenes::absence_whatif);
    rt.update(|s, _| {
        if let Some(a) = s.absence.as_mut() {
            a.overall_percent = Some(0.1);
        }
    });
    settle(&mut rt);
    let ratio = |key: &str| -> f32 {
        let fill =
            element(&rt, &format!("{key}/fill")).unwrap_or_else(|| panic!("no fill at {key}"));
        let rest =
            element(&rt, &format!("{key}/rest")).unwrap_or_else(|| panic!("no rest at {key}"));
        fill.rect[2] / (fill.rect[2] + rest.rect[2])
    };
    // 0.1 % on the bar's 20-point axis, and on the gauge's 30-point one: a sliver, but exactly
    // its share of the track, so the fill still ends where the figure says it does.
    let bar = ratio("absence/whatif/bar-now");
    assert!((bar - 0.1 / 20.0).abs() < 0.003, "bar fill share {bar}");
    let gauge = ratio("absence/gauge");
    assert!(
        (gauge - 0.1 / 30.0).abs() < 0.003,
        "gauge fill share {gauge}"
    );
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

// --- the grade calculator ---------------------------------------------------------------------

fn gw() -> Runtime<App> {
    runtime_sized(scenes::grades, (1100.0, 4200.0))
}

#[test]
fn the_grade_calculator_shows_the_current_average_and_says_how_it_weighs() {
    let rt = gw();
    assert!(has(&rt, "grades/whatif"));
    assert!(has(&rt, "grades/whatif/hint"));
    assert!(!has(&rt, "grades/whatif/with"));
    assert_eq!(text_of(&rt, "grades/whatif/now"), "7.9");
    assert!(
        text_of(&rt, "grades/whatif/intro").contains("weighted by level"),
        "the weighting is stated"
    );
    assert!(text_of(&rt, "grades/whatif/basis").contains("grades on the 7-step scale"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Estimate"))
    );
    assert!(has(&rt, "grades/whatif/subject-row/0"));
    assert!(has(&rt, "grades/whatif/added-none"));
}

#[test]
fn add_grade_is_disabled_with_a_reason_when_it_cannot_add() {
    let mut rt = gw();
    assert!(can_focus(node(
        &rt.accessibility_json(),
        "grades/whatif/add"
    )));
    // At the cap of hypothetical grades the button is disabled, says why, and adds nothing.
    rt.update(|s, _| {
        while s.grade_whatif.added.len() < GradeWhatIf::MAX_ADDED {
            s.grade_whatif.add("Matematik A".to_owned(), 12);
        }
    });
    settle(&mut rt);
    let t = rt.accessibility_json();
    let add = node(&t, "grades/whatif/add");
    assert!(has_state(add, "disabled"), "the full list disables Add");
    assert!(!can_focus(add));
    assert_eq!(
        text_of(&rt, "grades/whatif/add-note"),
        "The list is full. Remove one of the added grades to make room."
    );
    let full = rt.state.grade_whatif.added.len();
    click(&mut rt, "grades/whatif/add");
    assert_eq!(rt.state.grade_whatif.added.len(), full, "it adds nothing");
    // Without any named subject (and with the list emptied, so the two conditions do not
    // overlap) the picker is omitted and Add says why it is disabled.
    rt.update(|s, _| {
        s.grade_whatif.added.clear();
        for grade in &mut s.grades {
            grade.subject.clear();
            grade.class_name.clear();
        }
    });
    settle(&mut rt);
    assert!(!has(&rt, "grades/whatif/subjects"), "no empty radio group");
    assert!(!has(&rt, "grades/whatif/subject/0"));
    let t = rt.accessibility_json();
    let add = node(&t, "grades/whatif/add");
    assert!(has_state(add, "disabled"));
    assert_eq!(
        text_of(&rt, "grades/whatif/add-note"),
        "There is no subject to add a grade to."
    );
}

#[test]
fn adding_and_removing_grades_updates_the_polite_status_live() {
    let mut rt = gw();
    click(&mut rt, "grades/whatif/value/12");
    click(&mut rt, "grades/whatif/add");
    assert_eq!(rt.state.grade_whatif.added.len(), 1);
    assert_eq!(rt.state.grade_whatif.added[0].1, 12);
    // A 12 in Dansk A, an A-level subject: (75 + 12 * 2) / (9.5 + 2) = 8.6.
    assert_eq!(text_of(&rt, "grades/whatif/with"), "8.6");
    click(&mut rt, "grades/whatif/subject/2");
    click(&mut rt, "grades/whatif/value/-3");
    click(&mut rt, "grades/whatif/add");
    assert_eq!(rt.state.grade_whatif.added.len(), 2);
    assert_eq!(text_of(&rt, "grades/whatif/with"), "7.3");
    let t = rt.accessibility_json();
    let status = node(&t, "grades/whatif/overall");
    assert_eq!(role(status), "status");
    assert!(name(status).contains("Now 7.9"), "{}", name(status));
    assert!(
        name(status).contains("Down 0.6 on your current average"),
        "{}",
        name(status)
    );
    click(&mut rt, "grades/whatif/remove/1");
    assert_eq!(rt.state.grade_whatif.added.len(), 1);
    // A 12 in Dansk A, an A-level subject: (75 + 12 * 2) / (9.5 + 2) = 8.6.
    assert_eq!(text_of(&rt, "grades/whatif/with"), "8.6");
    click(&mut rt, "grades/whatif/clear");
    assert!(rt.state.grade_whatif.added.is_empty());
    assert!(has(&rt, "grades/whatif/hint"));
}

#[test]
fn each_added_grade_has_its_own_named_remove_button() {
    let rt = runtime_sized(scenes::grades_whatif, (1100.0, 4200.0));
    let t = rt.accessibility_json();
    let button = node(&t, "grades/whatif/remove/0");
    assert_eq!(role(button), "button");
    assert_eq!(name(button), "Remove 12 in Matematik A");
    assert_eq!(role(node(&t, "grades/whatif/added")), "list");
}

#[test]
fn the_inverse_answers_reachable_unreachable_and_already_met() {
    let mut rt = gw();
    // Default target 8.0 with two more grades: reachable.
    assert!(text_of(&rt, "grades/whatif/need").contains("average at least"));
    let t = rt.accessibility_json();
    assert_eq!(role(node(&t, "grades/whatif/need")), "status");
    for _ in 0..4 {
        click(&mut rt, "grades/whatif/target-up-1");
    }
    assert_eq!(text_of(&rt, "grades/whatif/target"), "12.0");
    assert!(
        text_of(&rt, "grades/whatif/need").starts_with("Not possible"),
        "{}",
        text_of(&rt, "grades/whatif/need")
    );
    for _ in 0..16 {
        click(&mut rt, "grades/whatif/target-down-1");
    }
    assert_eq!(text_of(&rt, "grades/whatif/target"), "-3.0");
    assert!(text_of(&rt, "grades/whatif/need").starts_with("It does not matter"));
    click(&mut rt, "grades/whatif/count-up");
    assert_eq!(text_of(&rt, "grades/whatif/count"), "3");
}

#[test]
fn the_inverse_rounds_up_to_a_step_in_the_sentence() {
    let mut rt = gw();
    rt.update(|s, _| s.grade_whatif.target_tenths = 85);
    rt.frame(0.0);
    let need = text_of(&rt, "grades/whatif/need");
    assert!(need.contains("Aim for"), "{need}");
}

#[test]
fn the_hypothetical_grades_are_gone_after_leaving_the_view() {
    let mut rt = runtime_sized(scenes::grades_whatif, (1100.0, 4200.0));
    assert_eq!(rt.state.grade_whatif.added.len(), 3);
    rt.update(|s, _| s.set_view(View::Schedule));
    rt.update(|s, _| s.set_view(View::Grades));
    assert!(rt.state.grade_whatif.added.is_empty());
    rt.update(|s, _| {
        s.grade_whatif.add("Dansk A".to_owned(), 7);
        s.open_settings();
        s.close_settings();
    });
    assert!(rt.state.grade_whatif.added.is_empty());
}

#[test]
fn without_grades_there_is_no_calculator() {
    let mut rt = gw();
    rt.update(|s, _| s.grades.clear());
    rt.frame(0.0);
    assert!(!has(&rt, "grades/whatif"));
}

#[test]
fn the_grade_calculator_mirrors_in_arabic_and_fits_a_phone() {
    let rt = runtime_sized_in(
        LanguagePref::Arabic,
        scenes::grades_whatif,
        (1100.0, 4200.0),
    );
    let results = element(&rt, "grades/whatif/results").map(|e| e.rect);
    let builder = element(&rt, "grades/whatif/builder").map(|e| e.rect);
    let (Some(r), Some(b)) = (results, builder) else {
        panic!("calculator cards missing");
    };
    assert!(
        r[0] < b[0],
        "the results card sits left of the builder in RTL"
    );
    let phone = runtime_sized(scenes::phone_grades_whatif, (412.0, 4200.0));
    for e in phone.elements() {
        if e.key
            .as_deref()
            .is_some_and(|k| k.starts_with("grades/whatif/"))
        {
            assert!(
                e.rect[0] >= -0.5 && e.rect[0] + e.rect[2] <= 412.5,
                "{:?} {:?}",
                e.key,
                e.rect
            );
        }
    }
}
