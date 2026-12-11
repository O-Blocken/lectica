//! `rune::Runtime` tests for the command palette: opening, filtering, the keyboard, running
//! every kind of result, the combobox and listbox semantics, focus, the phone's search button
//! and the layout in every language.

use super::a11y_tests::{
    focused_key, has_state, node, nodes, press, press_with, runtime_sized, runtime_sized_in,
    settle, shift_tab, tab,
};
use super::palette::{CLOSE_KEY, INPUT_KEY, LIST_KEY, OPEN_KEY, PANEL_KEY};
use crate::app::{App, Mode, View};
use crate::palette::{Target, option_key, results};
use crate::scenes;
use crate::settings::LanguagePref;
use rune::{ElementInfo, Key, Mods, Runtime};

const DESKTOP: (f32, f32) = (1100.0, 720.0);
const PHONE: (f32, f32) = (412.0, 915.0);

fn ctrl_k() -> Mods {
    Mods {
        cmd: true,
        ctrl: true,
        ..Mods::default()
    }
}

fn runtime(scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized(scene, DESKTOP)
}

/// A schedule with Microsoft connected, so work and grades can be found, palette closed.
fn connected(s: &mut App) {
    scenes::palette(s);
    s.close_palette();
}

fn open(rt: &mut Runtime<App>) {
    press_with(rt, Key::Text("k".to_owned()), ctrl_k());
}

fn type_text(rt: &mut Runtime<App>, text: &str) {
    for c in text.chars() {
        press(rt, Key::Text(c.to_string()));
    }
}

fn element(rt: &Runtime<App>, key: &str) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn has(rt: &Runtime<App>, key: &str) -> bool {
    element(rt, key).is_some()
}

/// How the accessibility tree spells the roles the palette uses.
const COMBOBOX: &str = "editable-combo-box";
const LISTBOX: &str = "list-box";
const OPTION: &str = "list-box-option";

/// The accessible names of the options on screen, in order.
fn option_names(rt: &Runtime<App>) -> Vec<String> {
    let tree = rt.accessibility_json();
    nodes(&tree)
        .into_iter()
        .filter(|n| super::a11y_tests::role(n) == OPTION)
        .map(|n| super::a11y_tests::name(n).to_owned())
        .collect()
}

fn titles(app: &App) -> Vec<String> {
    let (entries, ranked) = results(app);
    ranked.iter().map(|&i| entries[i].title.clone()).collect()
}

// --- opening and closing -------------------------------------------------------------------------

#[test]
fn ctrl_k_opens_the_palette_with_the_field_focused_and_toggles_it_closed() {
    let mut rt = runtime(connected);
    assert!(!has(&rt, PANEL_KEY));
    open(&mut rt);
    assert!(rt.state.palette.open && has(&rt, PANEL_KEY));
    assert_eq!(focused_key(&rt).as_deref(), Some(INPUT_KEY));
    open(&mut rt);
    assert!(!rt.state.palette.open && !has(&rt, PANEL_KEY));
}

#[test]
fn the_shortcut_works_from_every_signed_in_view_but_not_on_the_phone_or_sign_in() {
    for view in [
        View::Assignments,
        View::Changes,
        View::Absence,
        View::Settings,
    ] {
        let mut rt = runtime(connected);
        rt.state.set_view(view);
        settle(&mut rt);
        open(&mut rt);
        assert!(rt.state.palette.open, "{view:?}");
    }
    // Plain `k` and Ctrl+Shift+K are not the shortcut.
    let mut rt = runtime(connected);
    press(&mut rt, Key::Text("k".to_owned()));
    press_with(
        &mut rt,
        Key::Text("k".to_owned()),
        Mods {
            shift: true,
            ..ctrl_k()
        },
    );
    assert!(!rt.state.palette.open);
    // The sign-in screen has no palette.
    let mut rt = runtime(scenes::login_username);
    open(&mut rt);
    assert!(!rt.state.palette.open);
    // The phone layout has a button instead of a shortcut.
    let mut rt = runtime_sized(scenes::phone_day, PHONE);
    open(&mut rt);
    assert!(!rt.state.palette.open);
}

#[test]
fn escape_closes_the_palette_and_focus_returns_to_where_it_was() {
    let mut rt = runtime(scenes::week);
    tab(&mut rt);
    let before = focused_key(&rt).expect("something is focused");
    open(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some(INPUT_KEY));
    type_text(&mut rt, "mat");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.palette.open && !has(&rt, PANEL_KEY));
    assert_eq!(focused_key(&rt), Some(before));
    // A reopened palette starts empty.
    open(&mut rt);
    assert_eq!(rt.state.palette.query.text, "");
}

#[test]
fn the_close_button_and_a_press_outside_close_it() {
    let mut rt = runtime(connected);
    open(&mut rt);
    rt.click(CLOSE_KEY);
    settle(&mut rt);
    assert!(!rt.state.palette.open);
    open(&mut rt);
    // A press in the corner, well outside the dialog.
    rt.pointer_down(20.0, 700.0);
    rt.pointer_up(20.0, 700.0);
    settle(&mut rt);
    assert!(!rt.state.palette.open, "a click outside dismisses");
}

#[test]
fn tab_stays_inside_the_dialog() {
    let mut rt = runtime(connected);
    open(&mut rt);
    let mut seen = Vec::new();
    for _ in 0..4 {
        tab(&mut rt);
        seen.push(focused_key(&rt).unwrap_or_default());
    }
    assert_eq!(seen, [CLOSE_KEY, INPUT_KEY, CLOSE_KEY, INPUT_KEY]);
    shift_tab(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some(CLOSE_KEY));
    // The window's shortcuts are out of play while it is open.
    press(&mut rt, Key::Text("3".to_owned()));
    assert_eq!(rt.state.view, View::Schedule);
}

// --- what is listed ---------------------------------------------------------------------------------

#[test]
fn an_empty_query_lists_the_views_and_everyday_actions() {
    let mut rt = runtime(connected);
    open(&mut rt);
    let names = option_names(&rt);
    assert_eq!(names.len(), 12, "{names:?}");
    // The views in their number order first.
    assert_eq!(
        names[..7],
        [
            "Dashboard, View",
            "Schedule, View",
            "Assignments, View",
            "Homework, View",
            "Changes, View",
            "Absence, View",
            "Grades, View",
        ]
    );
    assert!(names.contains(&"Settings, View".to_owned()));
    assert!(names.contains(&"Sync now, Action".to_owned()));
    assert!(names.contains(&"Switch to day view, Action".to_owned()));
    assert!(names.contains(&"Open the calendar, Action".to_owned()));
}

#[test]
fn typing_filters_to_lessons_work_and_grades_of_a_subject() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "mat");
    let names = option_names(&rt);
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("Matematik A, Lesson, Tuesday, Dec 8")),
        "{names:?}"
    );
    assert!(names.iter().all(|n| !n.starts_with("Fysik")), "{names:?}");
    assert!(
        names.iter().any(|n| n.contains("Grade")),
        "grades by subject: {names:?}"
    );
    // The filter narrows with every letter and the count is announced politely.
    type_text(&mut rt, "ematik b");
    let names = option_names(&rt);
    assert!(names.iter().all(|n| n.contains("Matematik")), "{names:?}");
    assert!(names.len() < 8);
    let tree = rt.accessibility_json();
    let status = node(&tree, "palette/status");
    assert_eq!(
        super::a11y_tests::name(status),
        format!("{} results", names.len())
    );
}

#[test]
fn a_lesson_is_found_by_its_room_and_its_teacher_code() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "214");
    assert!(
        titles(&rt.state).contains(&"Matematik A".to_owned()),
        "{:?}",
        titles(&rt.state)
    );
    for _ in 0..3 {
        press(&mut rt, Key::Backspace);
    }
    type_text(&mut rt, "abc");
    assert!(titles(&rt.state).contains(&"Matematik A".to_owned()));
    for _ in 0..3 {
        press(&mut rt, Key::Backspace);
    }
    type_text(&mut rt, "zzzz");
    assert!(option_names(&rt).is_empty(), "{:?}", option_names(&rt));
    assert_eq!(
        element(&rt, "palette/empty").and_then(|e| e.text),
        Some("Nothing matches “zzzz”.".to_owned())
    );
    let tree = rt.accessibility_json();
    assert!(
        !has_state(node(&tree, INPUT_KEY), "expanded"),
        "the list is collapsed while nothing matches"
    );
}

#[test]
fn danish_letters_are_found_without_typing_them() {
    let mut rt = runtime(connected);
    rt.state.set_language(LanguagePref::Danish);
    settle(&mut rt);
    open(&mut rt);
    for query in ["idraet", "IDRÆT", "idr"] {
        rt.state.palette.query = rune::TextEdit::new(query);
        assert!(
            titles(&rt.state).iter().any(|t| t == "Idræt C"),
            "{query}: {:?}",
            titles(&rt.state)
        );
    }
}

// --- the keyboard ----------------------------------------------------------------------------------

#[test]
fn arrows_move_the_highlight_and_the_field_names_it_as_its_active_descendant() {
    let mut rt = runtime(connected);
    open(&mut rt);
    let tree = rt.accessibility_json();
    let field = node(&tree, INPUT_KEY);
    assert_eq!(super::a11y_tests::role(field), COMBOBOX);
    assert!(has_state(field, "expanded"), "{field}");
    assert_eq!(rt.state.palette.active, 0);
    assert!(has_state(node(&tree, &option_key(0)), "selected"));
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.palette.active, 1);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.palette.active, 2);
    press(&mut rt, Key::Up);
    assert_eq!(rt.state.palette.active, 1);
    let tree = rt.accessibility_json();
    assert!(has_state(node(&tree, &option_key(1)), "selected"));
    assert!(!has_state(node(&tree, &option_key(0)), "selected"));
    // Focus never leaves the field, so typing goes on.
    assert_eq!(focused_key(&rt).as_deref(), Some(INPUT_KEY));
    // Up from the first wraps to the last, Down from the last to the first.
    rt.state.palette.active = 0;
    press(&mut rt, Key::Up);
    assert_eq!(rt.state.palette.active, 11);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.palette.active, 0);
    press(&mut rt, Key::PageDown);
    assert_eq!(rt.state.palette.active, 6);
    press(&mut rt, Key::PageDown);
    assert_eq!(rt.state.palette.active, 11, "a page stops at the end");
    press(&mut rt, Key::PageUp);
    press(&mut rt, Key::PageUp);
    assert_eq!(rt.state.palette.active, 0);
}

#[test]
fn a_new_query_starts_at_its_best_result() {
    let mut rt = runtime(connected);
    open(&mut rt);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.palette.active, 2);
    type_text(&mut rt, "e");
    assert_eq!(rt.state.palette.active, 0);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Backspace);
    assert_eq!(rt.state.palette.active, 0);
}

#[test]
fn the_active_option_is_named_by_the_field() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "mat");
    press(&mut rt, Key::Down);
    let tree = rt.accessibility_json();
    let field = node(&tree, INPUT_KEY);
    // `activedescendant` points at the highlighted option's accessibility node.
    let json = field.to_string();
    assert!(
        json.contains(&option_key(1)),
        "the field names option 1 as active: {json}"
    );
    assert!(json.contains(LIST_KEY), "and controls the list: {json}");
}

#[test]
fn the_options_have_listbox_semantics_and_positions() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "mat");
    let tree = rt.accessibility_json();
    let list = node(&tree, LIST_KEY);
    assert_eq!(super::a11y_tests::role(list), LISTBOX);
    assert_eq!(super::a11y_tests::name(list), "Results");
    let dialog = node(&tree, PANEL_KEY);
    assert_eq!(super::a11y_tests::role(dialog), "dialog");
    assert_eq!(super::a11y_tests::name(dialog), "Command palette");
    assert!(has_state(dialog, "modal"));
    let options: Vec<_> = nodes(&tree)
        .into_iter()
        .filter(|n| super::a11y_tests::role(n) == OPTION)
        .collect();
    assert!(options.len() >= 3);
    for (i, option) in options.iter().enumerate() {
        assert_eq!(super::a11y_tests::key_of(option), option_key(i));
        assert_eq!(
            option.get("position").and_then(|v| v.as_u64()),
            Some(i as u64 + 1),
            "{option}"
        );
    }
}

// --- running results ---------------------------------------------------------------------------------

#[test]
fn enter_runs_the_highlighted_result() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "assign");
    press(&mut rt, Key::Enter);
    assert!(!rt.state.palette.open);
    assert_eq!(rt.state.view, View::Assignments);
    // Down then Enter runs the second.
    open(&mut rt);
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.view, View::Schedule, "the second view result");
    assert!(!rt.state.palette.open);
}

#[test]
fn enter_with_nothing_found_does_nothing() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "qqqqq");
    press(&mut rt, Key::Enter);
    assert!(rt.state.palette.open);
    assert_eq!(rt.state.view, View::Schedule);
}

#[test]
fn the_views_open_with_their_shortcut_shown() {
    for (query, view) in [
        ("changes", View::Changes),
        ("absence", View::Absence),
        ("settings", View::Settings),
        ("schedule", View::Schedule),
    ] {
        let mut rt = runtime(connected);
        rt.state.set_view(View::Assignments);
        open(&mut rt);
        type_text(&mut rt, query);
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.view, view, "{query}");
    }
}

#[test]
fn a_lesson_jumps_to_its_day_and_opens_its_detail_panel() {
    let mut rt = runtime(connected);
    rt.state.set_view(View::Absence);
    rt.state.set_mode(Mode::Day);
    settle(&mut rt);
    open(&mut rt);
    type_text(&mut rt, "kemi c");
    let (entries, ranked) = results(&rt.state);
    let Target::Lesson { id, day } = entries[ranked[0]].target.clone() else {
        panic!("the best match is a lesson");
    };
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.view, View::Schedule);
    assert_eq!(rt.state.anchor, day, "Day mode lands on the lesson's day");
    assert_eq!(rt.state.selected, Some(id));
    assert!(has(&rt, "detail"), "the detail panel is open");
    assert!(!rt.state.palette.open);
}

#[test]
fn a_lesson_in_week_mode_shows_its_week() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "fysik b");
    press(&mut rt, Key::Enter);
    let selected = rt.state.selected_lesson().expect("a lesson is selected");
    assert_eq!(selected.subject, "Fysik B");
    assert_eq!(
        crate::timeline::week_start(rt.state.anchor),
        crate::timeline::week_start(selected.time.start.date())
    );
    assert!(has(&rt, "detail"));
}

#[test]
fn an_assignment_opens_the_assignments_view_on_its_row() {
    let mut rt = runtime(connected);
    open(&mut rt);
    let title = rt.state.assignments[0].title.clone();
    type_text(&mut rt, &title.to_lowercase());
    let (entries, ranked) = results(&rt.state);
    assert_eq!(entries[ranked[0]].title, title);
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.view, View::Assignments);
    assert!(!rt.state.hide_done);
    let key = format!("assignment/{}", rt.state.assignments[0].id.0);
    assert!(has(&rt, &key));
    assert_eq!(focused_key(&rt), Some(key), "the row is focused");
}

#[test]
fn homework_linked_to_a_lesson_opens_that_lesson() {
    let mut rt = runtime(connected);
    let linked = rt
        .state
        .homework
        .iter()
        .find(|h| h.lesson_id.is_some())
        .expect("demo homework is linked to a lesson")
        .clone();
    open(&mut rt);
    rt.state.palette.query = rune::TextEdit::new(&linked.class_name);
    settle(&mut rt);
    let (entries, ranked) = results(&rt.state);
    let at = ranked
        .iter()
        .position(|&i| matches!(&entries[i].target, Target::Homework(id, _) if *id == linked.id))
        .expect("the homework is listed under its class");
    rt.click(&option_key(at));
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Homework);
    assert_eq!(rt.state.selected, linked.lesson_id);
    assert!(has(&rt, "detail"));
}

#[test]
fn grades_and_exams_open_grades() {
    let mut rt = runtime(connected);
    let subject = rt.state.grades[0].subject.clone();
    open(&mut rt);
    type_text(&mut rt, &subject.to_lowercase());
    let (entries, ranked) = results(&rt.state);
    let grade = ranked
        .iter()
        .position(|&i| entries[i].target == Target::Grades)
        .expect("a grade result");
    assert!(
        entries[ranked[grade]].detail.starts_with("Latest grade")
            || entries[ranked[grade]].detail.starts_with("Exam"),
        "{:?}",
        entries[ranked[grade]].detail
    );
    rt.state.palette.active = grade;
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.view, View::Grades);
    assert!(!rt.state.palette.open);
}

#[test]
fn a_press_on_a_result_runs_it() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "changes");
    rt.click(&option_key(0));
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Changes);
}

#[test]
fn the_actions_do_what_they_say() {
    // Sync now.
    let mut rt = runtime(connected);
    rt.state.last_sync = None;
    open(&mut rt);
    type_text(&mut rt, "sync");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.last_sync, Some(rt.state.now));

    // Week and Day toggle, and Today (from another view and another week).
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "day view");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.mode, Mode::Day);
    open(&mut rt);
    type_text(&mut rt, "week view");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.mode, Mode::Week);
    rt.state.set_view(View::Changes);
    rt.state.step(1);
    open(&mut rt);
    type_text(&mut rt, "today");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.view, View::Schedule);
    assert!(rt.state.is_on_today());

    // The calendar picker, focused on its day.
    open(&mut rt);
    type_text(&mut rt, "calendar");
    press(&mut rt, Key::Enter);
    assert!(rt.state.picker.open && !rt.state.palette.open);
    assert!(has(&rt, "picker"));
    assert!(
        focused_key(&rt).is_some_and(|k| k.starts_with("picker/day/")),
        "{:?}",
        focused_key(&rt)
    );
}

#[test]
fn the_language_action_switches_the_language_at_once() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "language dansk");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.settings.language, LanguagePref::Danish);
    assert_eq!(
        rt.state.tr().find_locale("da"),
        Some(rt.state.tr().locale())
    );
    // The language in use is not offered again; others are found by their own name.
    open(&mut rt);
    type_text(&mut rt, "sprog dansk");
    assert!(titles(&rt.state).is_empty(), "{:?}", titles(&rt.state));
    rt.state.palette.query = rune::TextEdit::new("sprog العربية");
    settle(&mut rt);
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.settings.language, LanguagePref::Arabic);
}

// --- the phone ----------------------------------------------------------------------------------------

#[test]
fn the_phone_top_bar_has_a_search_button_that_opens_the_palette_full_screen() {
    let mut rt = runtime_sized(scenes::phone_day, PHONE);
    assert!(has(&rt, OPEN_KEY));
    let tree = rt.accessibility_json();
    let button = node(&tree, OPEN_KEY);
    assert_eq!(super::a11y_tests::role(button), "button");
    assert_eq!(super::a11y_tests::name(button), "Search");
    let rect = element(&rt, OPEN_KEY).expect("button").rect;
    assert!(rect[2] >= 44.0 && rect[3] >= 44.0, "touch target: {rect:?}");

    rt.click(OPEN_KEY);
    settle(&mut rt);
    assert!(rt.state.palette.open);
    let card = element(&rt, PANEL_KEY).expect("dialog").rect;
    assert!(
        card[0].abs() < 1.0 && (card[2] - PHONE.0).abs() < 1.0 && (card[3] - PHONE.1).abs() < 1.0,
        "full screen: {card:?}"
    );
    assert_eq!(focused_key(&rt).as_deref(), Some(INPUT_KEY));
    // A tap runs a result and the sheet goes away.
    rt.state.palette.query = rune::TextEdit::new("assign");
    settle(&mut rt);
    rt.click(&option_key(0));
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Assignments);
    assert!(!has(&rt, PANEL_KEY));
}

#[test]
fn the_desktop_has_no_search_button_and_the_phone_closes_with_back() {
    let rt = runtime(connected);
    assert!(!has(&rt, OPEN_KEY));
    let mut rt = runtime_sized(scenes::phone_palette, PHONE);
    assert!(rt.state.palette.open);
    // Android's Back arrives as Escape.
    press(&mut rt, Key::Escape);
    assert!(!rt.state.palette.open);
    assert_eq!(rt.state.view, View::Schedule);
}

// --- every language --------------------------------------------------------------------------------------

#[test]
fn every_language_lays_the_palette_out_inside_the_window() {
    for language in LanguagePref::LANGUAGES {
        for (scene, size) in [
            (scenes::palette_query as fn(&mut App), DESKTOP),
            (scenes::phone_palette_query as fn(&mut App), PHONE),
        ] {
            let rt = runtime_sized_in(language, scene, size);
            let card = element(&rt, PANEL_KEY).expect("dialog").rect;
            assert!(
                card[0] >= -0.5
                    && card[1] >= -0.5
                    && card[0] + card[2] <= size.0 + 0.5
                    && card[1] + card[3] <= size.1 + 0.5,
                "{language:?} {size:?}: {card:?}"
            );
            let field = element(&rt, INPUT_KEY).expect("field").rect;
            assert!(field[2] > 120.0, "{language:?}: {field:?}");
        }
    }
}

#[test]
fn right_to_left_languages_mirror_the_palette() {
    let rt = runtime_sized_in(LanguagePref::Arabic, scenes::palette_query, DESKTOP);
    let field = element(&rt, INPUT_KEY).expect("field").rect;
    let close = element(&rt, CLOSE_KEY).expect("close").rect;
    assert!(close[0] < field[0], "the close button leads at the left");
    let rt = runtime_sized_in(LanguagePref::English, scenes::palette_query, DESKTOP);
    let field = element(&rt, INPUT_KEY).expect("field").rect;
    let close = element(&rt, CLOSE_KEY).expect("close").rect;
    assert!(close[0] > field[0]);
}

#[test]
fn matching_follows_the_language_of_the_catalogs() {
    // Danish titles of the views, found without their accents or their case.
    let mut rt = runtime_sized_in(LanguagePref::Danish, connected, DESKTOP);
    open(&mut rt);
    for (query, expected) in [("FRAV", "Fravær og karakterer"), ("indst", "Indstillinger")] {
        rt.state.palette.query = rune::TextEdit::new(query);
        let found = titles(&rt.state);
        assert!(
            found
                .iter()
                .any(|t| t.starts_with(expected.split(' ').next().unwrap_or(""))),
            "{query}: {found:?}"
        );
    }
}

// --- findings from review -----------------------------------------------------------------------------

/// The dialogs on screen, by key.
fn dialogs(rt: &Runtime<App>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| e.role == "dialog" && !e.exiting)
        .filter_map(|e| e.key)
        .collect()
}

#[test]
fn opening_the_palette_replaces_the_lesson_detail_and_the_calendar() {
    // The lesson slide-over is a modal dialog too: two stacked dialogs would split Escape and
    // focus return between them.
    let mut rt = runtime(scenes::detail);
    assert_eq!(dialogs(&rt), ["detail"]);
    open(&mut rt);
    assert!(rt.state.palette.open);
    assert!(rt.state.selected.is_none(), "the detail closed");
    assert_eq!(dialogs(&rt), [PANEL_KEY], "only the palette is a dialog");
    press(&mut rt, Key::Escape);
    assert!(dialogs(&rt).is_empty(), "{:?}", dialogs(&rt));

    let mut rt = runtime(scenes::picker);
    assert_eq!(dialogs(&rt), ["picker"]);
    open(&mut rt);
    assert_eq!(dialogs(&rt), [PANEL_KEY]);
    assert!(!rt.state.picker.open);
}

#[test]
fn signing_out_or_expiring_closes_an_open_palette() {
    let mut rt = runtime(connected);
    open(&mut rt);
    type_text(&mut rt, "mat");
    assert!(rt.state.palette.open);
    rt.state.open_login();
    settle(&mut rt);
    assert!(!rt.state.palette.open && rt.state.palette.query.text.is_empty());
    assert!(!has(&rt, PANEL_KEY));
    assert!(has(&rt, "login/card"), "the sign-in screen is up");
}

#[test]
fn choosing_settings_in_the_palette_remembers_where_escape_goes_back_to() {
    let mut rt = runtime(connected);
    rt.state.set_view(View::Assignments);
    settle(&mut rt);
    open(&mut rt);
    type_text(&mut rt, "settings");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.view, View::Settings);
    assert_eq!(rt.state.settings_from, View::Assignments);
    press(&mut rt, Key::Escape);
    assert_eq!(
        rt.state.view,
        View::Assignments,
        "Escape returns to where it was opened"
    );
}

#[test]
fn the_corpus_is_listed_once_per_open_and_only_re_ranked_per_query() {
    let mut rt = runtime(connected);
    open(&mut rt);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.state.palette_builds(),
        (1, 1),
        "frames do not rebuild it"
    );
    type_text(&mut rt, "mat");
    // Three edits rank three times; the entries stay.
    assert_eq!(rt.state.palette_builds(), (1, 4));
    for _ in 0..3 {
        press(&mut rt, Key::Down);
    }
    press(&mut rt, Key::PageDown);
    press(&mut rt, Key::Up);
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.palette_builds(), (1, 4), "moving does not re-rank");
    // The cache answers exactly what a fresh computation does.
    let (entries, ranked) = rt.state.palette_results();
    let (fresh_entries, fresh_ranked) = results(&rt.state);
    assert_eq!(*entries, fresh_entries);
    assert_eq!(*ranked, fresh_ranked);
    // Enter runs the highlighted result and closes the palette, dropping the cache.
    press(&mut rt, Key::Enter);
    assert!(!rt.state.palette.open);
    assert_eq!(rt.state.palette_builds(), (0, 0));
    // A reopened palette lists again, from the data as it is then.
    open(&mut rt);
    assert_eq!(rt.state.palette_builds(), (1, 1));
}

#[test]
fn the_corpus_follows_the_data_changing_under_an_open_palette() {
    let mut rt = runtime(connected);
    open(&mut rt);
    let before = rt.state.palette_results().0.len();
    let Some(lesson) = rt.state.snapshot.lessons.first().cloned() else {
        panic!("the demo has lessons");
    };
    let mut extra = lesson;
    extra.id = studica_core::model::LessonId("extra-lesson".to_owned());
    rt.state.snapshot.lessons.push(extra);
    assert_eq!(rt.state.palette_results().0.len(), before + 1);
    assert_eq!(rt.state.palette_builds().0, 2);
}

#[test]
fn the_desktop_card_and_its_footer_stay_inside_a_short_zoomed_window() {
    for (scene, size) in [
        (scenes::palette as fn(&mut App), (900.0_f32, 600.0_f32)),
        (scenes::palette_query, (900.0, 600.0)),
        (scenes::palette_query, DESKTOP),
        (scenes::palette_empty, (900.0, 600.0)),
    ] {
        for scale in [1.0_f32, 1.25, 1.5] {
            let mut rt = runtime_sized(scene, size);
            rt.set_system_text_scale(scale);
            settle(&mut rt);
            let window_h = size.1 / rt.zoom();
            let card = element(&rt, PANEL_KEY).expect("dialog").rect;
            assert!(
                card[1] >= -0.5 && card[1] + card[3] <= window_h + 0.5,
                "{size:?} at {scale}: the card {card:?} leaves the {window_h} pt window"
            );
            for key in ["palette/status", "palette/input", CLOSE_KEY] {
                let Some(e) = element(&rt, key) else { continue };
                assert!(
                    e.rect[1] >= card[1] - 0.5 && e.rect[1] + e.rect[3] <= card[1] + card[3] + 0.5,
                    "{size:?} at {scale}: {key} {:?} sits outside the card {card:?}",
                    e.rect
                );
            }
            // The footer's hint is whole and inside the window, whatever the list gave up.
            let hint = element(&rt, "palette/hint").expect("hint");
            assert!(!hint.text_cut, "{size:?} at {scale}: the hint is cut");
            assert!(
                hint.rect[1] + hint.rect[3] <= window_h + 0.5,
                "{size:?} at {scale}: the hint {:?} is clipped",
                hint.rect
            );
        }
    }
}
