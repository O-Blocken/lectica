//! Headless tests of the Absence & grades view: navigation and the shortcut, the figures and their
//! order on screen, accessible names in English and Danish, every empty state and its button, the
//! exams (with and without the Microsoft account), missing and odd values, the schedule's exam
//! marker, and no cut text across window sizes, text scales and languages.

use super::a11y_tests::{
    click, focused_key, key_of, name, node, node_by_key, nodes, press, role, runtime_for,
    runtime_in, runtime_sized, runtime_sized_in, settle, tab, tab_order,
};
use super::view;
use crate::app::{self, App, MicrosoftStatus, View};
use crate::demo;
use crate::scenes;
use crate::settings::LanguagePref;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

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

/// Keys of the per-subject rows, top to bottom.
fn subject_rows(rt: &Runtime<App>) -> Vec<String> {
    let mut rows: Vec<ElementInfo> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.key.as_deref().is_some_and(|k| {
                    k.strip_prefix("absence/subject/")
                        .is_some_and(|rest| !rest.contains('/'))
                })
        })
        .collect();
    rows.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    rows.into_iter().filter_map(|e| e.key).collect()
}

/// A tall window, so the whole page is laid out at once.
fn tall(scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized(scene, (1100.0, 2600.0))
}

fn tall_in(language: LanguagePref, scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized_in(language, scene, (1100.0, 2600.0))
}

/// Whether any text equal to `wanted` sits inside the vertical band of the element at `key`.
fn text_inside(rt: &Runtime<App>, key: &str, wanted: &str) -> bool {
    let Some(row) = element(rt, key) else {
        return false;
    };
    rt.elements().into_iter().any(|e| {
        !e.exiting
            && e.text.as_deref() == Some(wanted)
            && e.rect[1] >= row.rect[1]
            && e.rect[1] < row.rect[1] + row.rect[3]
    })
}

// --- navigation -----------------------------------------------------------------------------------

#[test]
fn six_opens_absence_and_seven_grades_and_the_sidebar_says_so() {
    let mut rt = runtime_for(scenes::week);
    for (digit, view, key, spoken, title) in [
        (
            "6",
            View::Absence,
            "nav/absence",
            "Absence (press 6)",
            "Absence",
        ),
        (
            "7",
            View::Grades,
            "nav/grades",
            "Grades (press 7)",
            "Grades",
        ),
    ] {
        rt.key(KeyEvent {
            key: Key::Text(digit.to_owned()),
            mods: Mods::default(),
        });
        settle(&mut rt);
        assert_eq!(rt.state.view, view);
        let t = rt.accessibility_json();
        assert_eq!(name(node(&t, key)), spoken);
        assert_eq!(text_of(&rt, "topbar/title"), title);
        assert_eq!(
            node(&t, key)["current"].as_str(),
            Some("page"),
            "the open view is the current page"
        );
    }
}

#[test]
fn the_sidebar_names_the_views_in_danish() {
    let rt = runtime_in(LanguagePref::Danish, scenes::absence);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "nav/absence")), "Fravær (tryk 6)");
    assert_eq!(name(node(&t, "nav/grades")), "Karakterer (tryk 7)");
    assert_eq!(text_of(&rt, "topbar/title"), "Fravær");
}

#[test]
fn the_rail_keeps_the_full_name_in_the_tooltip() {
    let mut rt = runtime_for(scenes::week_rail);
    rt.update(|s, _| s.set_view(View::Absence));
    settle(&mut rt);
    let e = element(&rt, "nav/absence").expect("rail item");
    assert_eq!(e.help.as_deref(), Some("Absence (press 6)"));
    let e = element(&rt, "nav/grades").expect("rail item");
    assert_eq!(e.help.as_deref(), Some("Grades (press 7)"));
}

#[test]
fn the_shortcut_does_nothing_behind_the_sheet() {
    let mut rt = runtime_for(scenes::microsoft_code);
    rt.key(KeyEvent {
        key: Key::Text("6".to_owned()),
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Assignments);
}

// --- the figures ----------------------------------------------------------------------------------

#[test]
fn the_total_is_large_and_neutral_below_the_line() {
    let rt = tall(scenes::absence);
    assert_eq!(text_of(&rt, "absence/total"), "8.1%");
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/overall")),
        "Total absence 8.1 percent. below the 10% line. 14 registrations. 5 partial registrations"
    );
    // Registrations and partial registrations are shown; no total hours exist, so none show.
    assert_eq!(text_of(&rt, "absence/stat/registrations"), "14");
    assert_eq!(text_of(&rt, "absence/stat/partial"), "5");
    assert!(!has(&rt, "absence/stat/hours"));
}

#[test]
fn the_total_above_the_line_is_marked_and_says_so_in_words() {
    let mut rt = tall(scenes::absence);
    rt.update(|s, _| {
        if let Some(a) = s.absence.as_mut() {
            a.overall_percent = Some(11.5);
            a.overall_hours = Some(20.5);
        }
    });
    settle(&mut rt);
    assert_eq!(text_of(&rt, "absence/total"), "11.5%");
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("Above 10%"))
    );
    let t = rt.accessibility_json();
    let label = name(node(&t, "absence/overall"));
    assert!(label.contains("above the 10% line"), "{label}");
    assert!(label.ends_with("20 hours 30 minutes"), "{label}");
    assert_eq!(text_of(&rt, "absence/stat/hours"), "20 h 30 min");
}

#[test]
fn a_missing_total_shows_a_dash_and_says_it_is_not_available() {
    let mut rt = tall(scenes::absence);
    rt.update(|s, _| {
        if let Some(a) = s.absence.as_mut() {
            a.overall_percent = None;
        }
    });
    settle(&mut rt);
    assert_eq!(text_of(&rt, "absence/total"), "–");
    let t = rt.accessibility_json();
    assert!(name(node(&t, "absence/overall")).starts_with("Total absence is not available"));
}

#[test]
fn the_total_reads_with_a_decimal_comma_in_danish() {
    let rt = tall_in(LanguagePref::Danish, scenes::absence);
    assert_eq!(text_of(&rt, "absence/total"), "8,1\u{a0}%");
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/overall")),
        "Samlet fravær 8,1 procent. under grænsen på 10\u{a0}%. 14 registreringer. 5 delvise registreringer"
    );
}

#[test]
fn subjects_are_listed_by_percent_highest_first() {
    let rt = tall(scenes::absence);
    // The keys follow the order the API sent (Dansk, Matematik, Engelsk, Kemi, Fysik, Historie,
    // Idræt); the screen order is by percent, and the subject with no figure is last.
    assert_eq!(
        subject_rows(&rt),
        [
            "absence/subject/3",
            "absence/subject/1",
            "absence/subject/0",
            "absence/subject/4",
            "absence/subject/2",
            "absence/subject/5",
            "absence/subject/6",
        ]
    );
}

#[test]
fn a_subject_row_says_everything_in_words() {
    let rt = tall(scenes::absence);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/subject/3")),
        "Kemi C. Absence 14.8 percent. above the 10% line. 7 hours. 3 registrations. 1 partial registration"
    );
    assert_eq!(
        name(node(&t, "absence/subject/2")),
        "Engelsk B. Absence 3.2 percent. 2 hours 15 minutes. 1 registration. 0 partial registrations"
    );
    assert_eq!(role(node(&t, "absence/subject/3")), "list-item");
    assert_eq!(role(node(&t, "absence/subjects")), "list");
    assert_eq!(
        name(node(&t, "absence/subjects")),
        "Absence by subject, highest first"
    );
}

#[test]
fn missing_values_show_dashes_and_are_spoken_as_unavailable() {
    let rt = tall(scenes::absence);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/subject/6")),
        "Idræt C. Absence not available. Hours not available. 0 registrations. 0 partial registrations"
    );
    let row = element(&rt, "absence/subject/6").expect("row");
    let dashes = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.text.as_deref() == Some("–")
                && e.rect[1] >= row.rect[1]
                && e.rect[1] < row.rect[1] + row.rect[3]
        })
        .count();
    assert_eq!(dashes, 2, "percent and hours");
}

#[test]
fn rows_over_the_line_carry_a_badge_and_the_rest_do_not() {
    let rt = tall(scenes::absence);
    assert!(
        text_inside(&rt, "absence/subject/3", "Above 10%"),
        "Kemi C 14.8%"
    );
    assert!(
        text_inside(&rt, "absence/subject/1", "Above 10%"),
        "Matematik A 12.4%"
    );
    assert!(
        !text_inside(&rt, "absence/subject/0", "Above 10%"),
        "Dansk A 7.5%"
    );
    assert!(
        !text_inside(&rt, "absence/subject/6", "Above 10%"),
        "no figure"
    );
}

#[test]
fn the_table_stacks_in_a_narrow_window_and_keeps_every_figure() {
    let rt = runtime_sized(scenes::absence, (700.0, 3200.0));
    assert!(!has(&rt, "absence/subjects/head"), "no column header row");
    let t = rt.accessibility_json();
    assert!(name(node(&t, "absence/subject/3")).starts_with("Kemi C. Absence 14.8 percent"));
    assert!(
        rt.elements()
            .iter()
            .filter_map(|e| e.text.as_deref())
            .any(|t| t == "7 h · 3 registrations · 1 partial registration"),
        "the counts read in one line"
    );
}

// --- grades ---------------------------------------------------------------------------------------

#[test]
fn grades_are_grouped_per_subject_with_the_latest_first() {
    let rt = tall(scenes::grades_history);
    let t = rt.accessibility_json();
    let groups: Vec<&str> = nodes(&t)
        .into_iter()
        .filter(|n| {
            let key = key_of(n);
            key.strip_prefix("grades/")
                .is_some_and(|rest| rest.parse::<usize>().is_ok())
        })
        .map(name)
        .collect();
    assert_eq!(
        groups,
        [
            "Dansk A",
            "Engelsk B",
            "Fysik B",
            "Historie B",
            "Kemi C",
            "Matematik A"
        ]
    );
    // Matematik A: the newest grade (10, term, Dec 4) is the large one, then 7 and the exam.
    assert_eq!(
        name(node(&t, "grades/5/latest")),
        "Latest grade: 10. Term grade. Dec 4, 2026. Comment: God fremgang i algebra. Øv gerne flere opgaver uden hjælpemidler."
    );
    assert_eq!(text_of(&rt, "grades/5/latest-disc"), "10");
    assert_eq!(
        name(node(&t, "grades/5/history")),
        "Earlier grades in Matematik A, newest first"
    );
    assert_eq!(
        name(node(&t, "grades/5/history/0")),
        "7. Term grade. Oct 16, 2026"
    );
    assert_eq!(
        name(node(&t, "grades/5/history/1")),
        "10. Exam grade. Jun 12, 2026. Comment: Mundtlig prøve i andet semester."
    );
    // One grade only: no history list.
    assert!(node_by_key(&t, "grades/2/history").is_none());
}

#[test]
fn the_scale_is_written_as_the_scale_writes_it() {
    let mut rt = tall(scenes::grades_history);
    rt.update(|s, _| {
        for (grade, label) in s.grades.iter_mut().zip(["2", "0", "-3", "\u{2212}3", "12"]) {
            grade.grade_label = label.to_owned();
        }
    });
    settle(&mut rt);
    let digits: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.ends_with("/latest-disc"))
        })
        .filter_map(|e| e.text)
        .collect();
    assert!(digits.contains(&"-3".to_owned()), "{digits:?}");
    assert!(
        digits.iter().any(|d| d == "02" || d == "00"),
        "a single digit becomes two: {digits:?}"
    );
}

#[test]
fn an_empty_label_shows_a_dash_and_an_unmapped_kind_shows_its_code() {
    let rt = tall(scenes::grades_history);
    let t = rt.accessibility_json();
    // Kemi C: the newest is 7; its oldest entry has no label and the code IPR.
    let name_of_old = name(node(&t, "grades/4/history/0"));
    assert!(
        name_of_old.starts_with("No grade given. IPR. "),
        "{name_of_old}"
    );
    assert!(name_of_old.ends_with("Comment: Journal afleveret til tiden."));
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("–"))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some("IPR")),
        "the raw code is the badge"
    );
}

#[test]
fn the_average_is_labelled_for_what_it_is() {
    let rt = tall(scenes::grades_history);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "grades/average")),
        "Estimated exam average: 7.9. Weighted like the exam result: A-level subjects count 2, \
         B 1.5 and C 1, using each subject's newest standing grade and any exam grades. An \
         estimate, not your official result."
    );
    // One subject shows no average at all.
    let mut rt = tall(scenes::grades_history);
    rt.update(|s, _| s.grades.retain(|g| g.subject == "Dansk A"));
    settle(&mut rt);
    assert!(!has(&rt, "grades/average"));
    assert!(has(&rt, "grades/0"));
}

#[test]
fn grades_read_in_danish() {
    let rt = tall_in(LanguagePref::Danish, scenes::grades_history);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "grades/0/latest")),
        "Seneste karakter: 12. Standpunktskarakter. 18. nov. 2026. Kommentar: Meget sikker analyse og et stærkt sprog."
    );
    assert!(name(node(&t, "grades/average")).starts_with("Anslået eksamensgennemsnit: 7,9."));
    assert_eq!(
        name(node(&t, "grades/0/history")),
        "Tidligere karakterer i Dansk A, nyeste først"
    );
}

// --- exams ----------------------------------------------------------------------------------------

#[test]
fn upcoming_exams_show_without_the_microsoft_account() {
    let rt = runtime_for(scenes::exams);
    assert_eq!(rt.state.microsoft, MicrosoftStatus::SignedOut);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "grades/exams")),
        "Upcoming tests and exams, soonest first"
    );
    assert_eq!(
        name(node(&t, "grades/exam/demo-exam-1")),
        "Exam: Matematik A. Written. Thu Dec 10, 13:55 to 15:25, Exam. Fri Dec 11, 08:15 to 08:45, Exam. Room 214. Preparation: 112"
    );
    assert_eq!(
        name(node(&t, "grades/exam/demo-exam-2")),
        "Internal test: Engelsk B. Oral. Fri Dec 11, 10:00 to 10:30, Exam. Room B12"
    );
    // The exams come first, then the explanation that grades need the account.
    let exam_y = element(&rt, "grades/exams").map_or(0.0, |e| e.rect[1]);
    let empty_y = element(&rt, "grades/empty").map_or(0.0, |e| e.rect[1]);
    assert!(exam_y < empty_y, "{exam_y} < {empty_y}");
}

#[test]
fn exams_that_are_over_leave_the_list() {
    let mut rt = runtime_for(scenes::exams);
    rt.update(|s, _| {
        s.now = jiff::civil::datetime(2026, 12, 11, 9, 0, 0, 0);
    });
    settle(&mut rt);
    assert!(!has(&rt, "grades/exam/demo-exam-1"), "over by 08:45");
    assert!(has(&rt, "grades/exam/demo-exam-2"));
    rt.update(|s, _| s.snapshot.exams.clear());
    settle(&mut rt);
    assert!(!has(&rt, "grades/exams"));
    assert!(has(&rt, "grades/empty"));
}

#[test]
fn exams_read_in_danish() {
    let rt = runtime_in(LanguagePref::Danish, scenes::exams);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "grades/exam/demo-exam-1")),
        "Eksamen: Matematik A. Skriftlig. tor. 10. dec., 13:55 til 15:25, Eksamen. fre. 11. dec., 08:15 til 08:45, Eksamen. Lokale 214. Forberedelse: 112"
    );
    assert_eq!(
        name(node(&t, "grades/exam/demo-exam-2")),
        "Intern prøve: Engelsk B. Mundtlig. fre. 11. dec., 10:00 til 10:30, Eksamen. Lokale B12"
    );
    assert_eq!(
        name(node(&t, "grades/exams")),
        "Kommende prøver og eksamener, nærmeste først"
    );
}

#[test]
fn an_exam_with_unknown_parts_still_reads_cleanly() {
    let mut rt = runtime_for(scenes::exams);
    rt.update(|s, _| {
        let exam = &mut s.snapshot.exams[0];
        exam.subject.clear();
        exam.exam_type = studica_core::model::ExamType::Unknown;
        exam.evaluation_form = studica_core::model::EvaluationForm::Unknown;
        exam.examination_rooms.clear();
        exam.preparation_rooms.clear();
    });
    settle(&mut rt);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "grades/exam/demo-exam-1")),
        "Exam: Exam. Thu Dec 10, 13:55 to 15:25, Exam. Fri Dec 11, 08:15 to 08:45, Exam"
    );
}

#[test]
fn the_schedule_marks_the_days_with_an_exam() {
    let rt = runtime_for(scenes::week);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "day-head/2026-12-10")),
        "Thursday, Dec 10; exam: Matematik A"
    );
    assert_eq!(
        name(node(&t, "day-head/2026-12-11")),
        "Friday, Dec 11; exam: Matematik A, Engelsk B"
    );
    assert_eq!(
        name(node(&t, "day-head/2026-12-09")),
        "Wednesday, Dec 9, today"
    );
    assert!(has(&rt, "day-head/2026-12-10/exam"));
    assert!(has(&rt, "day-head/2026-12-11/exam"));
    assert!(!has(&rt, "day-head/2026-12-09/exam"));
    let marker = element(&rt, "day-head/2026-12-10/exam").expect("marker");
    assert_eq!(marker.help.as_deref(), Some("Exam: Matematik A"));
}

// --- empty states ---------------------------------------------------------------------------------

#[test]
fn not_connected_explains_and_the_button_opens_the_sheet() {
    let mut rt = runtime_for(scenes::absence_empty_disconnected);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/empty-title")),
        "See your absence and grades"
    );
    assert!(
        rt.elements()
            .iter()
            .filter_map(|e| e.text.as_deref())
            .any(|t| t
                == "They live in Studica's Microsoft Teams app, so Lectica needs a second sign-in there.")
    );
    assert_eq!(
        name(node(&t, "absence/connect")),
        "Connect school Microsoft account"
    );
    assert!(!rt.state.ms.open);
    click(&mut rt, "absence/connect");
    assert!(rt.state.ms.open, "the connect sheet opens");
}

#[test]
fn the_empty_state_in_danish() {
    let rt = runtime_in(LanguagePref::Danish, scenes::absence_empty_disconnected);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/empty-title")),
        "Se dit fravær og dine karakterer"
    );
    assert_eq!(
        name(node(&t, "absence/connect")),
        "Forbind skolens Microsoft-konto"
    );
}

#[test]
fn an_expired_session_says_reconnect() {
    let mut rt = runtime_for(scenes::absence_expired_empty);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/empty-title")),
        "Your Microsoft session expired"
    );
    assert_eq!(name(node(&t, "absence/connect")), "Reconnect");
    click(&mut rt, "absence/connect");
    assert!(rt.state.ms.open);
}

#[test]
fn what_was_synced_stays_visible_with_a_banner_when_the_session_expires() {
    let mut rt = tall(scenes::absence_expired);
    assert!(has(&rt, "absence/expired-banner"));
    assert!(has(&rt, "absence/total"), "earlier figures stay on screen");
    assert!(!has(&rt, "grades/section"), "grades have their own view");
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "absence/reconnect")), "Reconnect");
    click(&mut rt, "absence/reconnect");
    assert!(rt.state.ms.open);
    // Grades keep theirs the same way.
    let mut rt = tall(scenes::absence_expired);
    rt.update(|s, _| s.set_view(View::Grades));
    settle(&mut rt);
    assert!(has(&rt, "grades/expired-banner"));
    assert!(has(&rt, "grades/section"));
    click(&mut rt, "grades/reconnect");
    assert!(rt.state.ms.open);
}

#[test]
fn a_pending_sign_in_offers_to_show_the_code() {
    let mut rt = runtime_for(scenes::absence_pending);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "absence/connect")), "Show code");
    assert!(!rt.state.ms.open);
    click(&mut rt, "absence/connect");
    assert!(rt.state.ms.open);
}

#[test]
fn connected_but_not_synced_waits_without_a_button() {
    let rt = runtime_for(scenes::absence_empty_connected);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "absence/empty-title")),
        "Waiting for the first sync"
    );
    assert!(node_by_key(&t, "absence/connect").is_none());
}

#[test]
fn a_half_synced_page_names_what_is_missing() {
    let mut rt = tall(scenes::grades_history);
    assert!(has(&rt, "grades/section"));
    rt.update(|s, _| s.set_view(View::Absence));
    settle(&mut rt);
    assert!(has(&rt, "absence/none"), "absence has not synced yet");
    let mut rt = tall(scenes::absence);
    rt.update(|s, _| {
        s.grades.clear();
        s.set_view(View::Grades);
    });
    settle(&mut rt);
    assert!(has(&rt, "grades/none"), "grades have not synced yet");
    rt.update(|s, _| s.set_view(View::Absence));
    settle(&mut rt);
    assert!(has(&rt, "absence/section"));
}

#[test]
fn disconnecting_clears_absence_and_grades_from_the_screen() {
    let mut rt = runtime_sized(scenes::settings_microsoft, (1100.0, 1300.0));
    rt.update(|s, _| {
        let stats = demo::statistics(demo::fixed_monday());
        s.absence = Some(stats.absence);
        s.grades = stats.grades;
    });
    click(&mut rt, "settings/microsoft");
    assert!(rt.state.absence.is_none());
    assert!(rt.state.grades.is_empty());
}

// --- keyboard and layout --------------------------------------------------------------------------

#[test]
fn the_page_adds_one_tab_stop_for_the_lesson_chips() {
    let shell = [
        "nav/dashboard",
        "nav/schedule",
        "nav/assignments",
        "nav/homework",
        "nav/changes",
        "nav/absence",
        "nav/grades",
        "settings",
        "sync/refresh",
        "logout",
        "sidebar/toggle",
    ];
    let mut rt = runtime_for(scenes::absence);
    let mut expected: Vec<String> = shell.iter().map(|s| (*s).to_owned()).collect();
    // Beyond the shell Absence adds only the lesson chips, as one roving stop (landing on the
    // first coming lesson); the grade calculator's controls live on the Grades view now.
    expected.push("absence/whatif/lesson/demo-2-2".to_owned());
    assert_eq!(tab_order(&mut rt, expected.len()), expected);

    // On Grades those controls follow the shell: its two segmented groups (one stop each, on the
    // selected option), the Add grade button and the inverse's steppers.
    let mut rt = runtime_for(scenes::grades);
    let mut expected: Vec<String> = shell.iter().map(|s| (*s).to_owned()).collect();
    expected.extend(
        [
            "grades/whatif/subject/0",
            "grades/whatif/value/7",
            "grades/whatif/add",
            "grades/whatif/target-down-1",
            "grades/whatif/target-down-tenth",
            "grades/whatif/target-up-tenth",
            "grades/whatif/target-up-1",
            "grades/whatif/count-down",
            "grades/whatif/count-up",
        ]
        .map(str::to_owned),
    );
    assert_eq!(tab_order(&mut rt, expected.len()), expected);

    // With the connect prompt, the one button joins the order after the sidebar.
    let mut rt = runtime_for(scenes::absence_empty_disconnected);
    let order = tab_order(&mut rt, shell.len() + 1);
    assert_eq!(order[shell.len()], "absence/connect");
}

#[test]
fn the_lesson_chips_rove_with_the_arrows_and_space_toggles() {
    let mut rt = runtime_for(scenes::absence);
    // Tab from the sidebar into the chip group lands on its first chip.
    let order = tab_order(&mut rt, 12);
    assert_eq!(order[11], "absence/whatif/lesson/demo-2-2");
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("absence/whatif/lesson/demo-2-2")
    );
    // The arrows rove through the chips in order, across the day boundaries.
    press(&mut rt, Key::Down);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("absence/whatif/lesson/demo-2-3")
    );
    press(&mut rt, Key::Down);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("absence/whatif/lesson/demo-3-0")
    );
    press(&mut rt, Key::Up);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("absence/whatif/lesson/demo-2-3")
    );
    // Space toggles the focused chip; Enter toggles it back.
    press(&mut rt, Key::Text(" ".to_owned()));
    assert_eq!(
        rt.state.whatif_missed,
        [demo::lesson_id(2, 3)].into_iter().collect()
    );
    let t = rt.accessibility_json();
    assert!(super::a11y_tests::has_state(
        node(&t, "absence/whatif/lesson/demo-2-3"),
        "checked"
    ));
    press(&mut rt, Key::Enter);
    assert!(rt.state.whatif_missed.is_empty());
    // One Tab stop: Tab leaves the group for the shell (the grade calculator is on Grades now).
    tab(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("nav/dashboard"));
}

#[test]
fn page_down_scrolls_the_long_page() {
    let mut rt = runtime_for(scenes::absence);
    let before = element(&rt, "absence/total").map_or(0.0, |e| e.rect[1]);
    press(&mut rt, Key::PageDown);
    let after = element(&rt, "absence/total").map_or(0.0, |e| e.rect[1]);
    assert!(after < before, "{before} -> {after}");
}

#[test]
fn the_view_fits_every_window_without_cut_text() {
    for (scene_name, scene) in [
        ("absence", scenes::absence as fn(&mut App)),
        (
            "absence-empty-disconnected",
            scenes::absence_empty_disconnected,
        ),
        ("absence-expired", scenes::absence_expired),
        ("grades-history", scenes::grades_history),
        ("exams", scenes::exams),
    ] {
        for language in [LanguagePref::English, LanguagePref::Danish] {
            // The smallest window at 100% and 150% text, the common one at 125%, big ones.
            for (size, scale) in [
                ((900.0_f32, 600.0_f32), 1.0_f32),
                ((900.0, 600.0), 1.5),
                ((1100.0, 720.0), 1.25),
                ((1920.0, 1080.0), 1.0),
                ((2048.0, 1152.0), 1.25),
                ((2560.0, 1440.0), 1.0),
            ] {
                let mut app = App::fixed_demo();
                scene(&mut app);
                if language != LanguagePref::English {
                    app.set_language(language);
                }
                let env = Env {
                    system_dark: true,
                    scale: 1.0,
                };
                let mut rt = Runtime::new(app, view, size, env);
                rt.on_key = Some(app::on_key);
                rt.poll = Some(app::poll);
                rt.set_system_text_scale(scale);
                rt.frame(0.0);
                settle(&mut rt);
                for e in rt
                    .elements()
                    .iter()
                    .filter(|e| !e.exiting && e.text.is_some())
                {
                    assert!(
                        !e.text_cut,
                        "{scene_name} {language:?} x{scale} {size:?}: {:?} is cut",
                        e.text
                    );
                    assert!(
                        e.rect[0] + e.rect[2] <= size.0 / scale + 0.5,
                        "{scene_name} {language:?} x{scale} {size:?}: {:?} leaves the window ({:?})",
                        e.text,
                        e.rect
                    );
                }
            }
        }
    }
}

#[test]
fn rows_never_overlap_and_text_stays_inside_its_row() {
    for size in [(1100.0_f32, 2600.0_f32), (1920.0, 3200.0), (700.0, 3400.0)] {
        let rt = runtime_sized(scenes::absence, size);
        let rows: Vec<ElementInfo> = rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key.as_deref().is_some_and(|k| {
                        k.strip_prefix("absence/subject/")
                            .is_some_and(|rest| !rest.contains('/'))
                    })
            })
            .collect();
        assert_eq!(rows.len(), 7);
        for row in &rows {
            for text in rt.elements().iter().filter(|e| {
                !e.exiting
                    && e.text.is_some()
                    && e.rect[1] >= row.rect[1]
                    && e.rect[1] + e.rect[3] <= row.rect[1] + row.rect[3]
                    && e.rect[0] >= row.rect[0]
                    && e.rect[0] <= row.rect[0] + row.rect[2]
            }) {
                assert!(
                    text.rect[0] + text.rect[2] <= row.rect[0] + row.rect[2] + 0.5,
                    "{size:?}: {:?} spills out of {:?}",
                    text.text,
                    row.key
                );
            }
        }
        let mut sorted = rows.clone();
        sorted.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
        for pair in sorted.windows(2) {
            assert!(
                pair[0].rect[1] + pair[0].rect[3] <= pair[1].rect[1] + 0.5,
                "{size:?}: rows overlap"
            );
        }
    }
}
