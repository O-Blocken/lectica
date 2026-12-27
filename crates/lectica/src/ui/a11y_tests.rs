//! Accessibility checks: names, roles, states, focus order and target sizes of the non-login
//! views, read from Rune's accessibility tree (`Runtime::accessibility_json`, the same nested
//! JSON `--tree` writes) and from element info.

use super::theme::Theme;
use super::view;
use crate::app::{self, App, Mode, View};
use crate::i18n;
use crate::scenes;
use crate::settings::LanguagePref;
use crate::timeline;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use serde_json::Value;

const VIEWPORT: (f32, f32) = (1100.0, 720.0);

/// Every non-login scene: the views a signed-in student sees.
fn views() -> impl Iterator<Item = &'static (&'static str, fn(&mut App))> {
    scenes::ALL
        .iter()
        .filter(|(name, _)| !name.starts_with("login"))
}

fn no_lessons(s: &mut App) {
    scenes::day(s);
    s.snapshot.lessons.clear();
}

fn rail_with_expired_session(s: &mut App) {
    scenes::week_rail(s);
    s.session = app::Session::Expired;
}

/// Every lesson shortened to 45 minutes, too short for the badge line.
fn short_lessons(s: &mut App) {
    scenes::week(s);
    for lesson in &mut s.snapshot.lessons {
        if let Some(end) = timeline::add_minutes(lesson.time.start, 45) {
            lesson.time.end = end;
        }
    }
}

pub(super) fn runtime_sized(scene: fn(&mut App), size: (f32, f32)) -> Runtime<App> {
    runtime_sized_in(LanguagePref::English, scene, size)
}

/// The same, in an explicit interface language (Danish accessibility names need this).
pub(super) fn runtime_sized_in(
    language: LanguagePref,
    scene: fn(&mut App),
    size: (f32, f32),
) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    // `App::fixed_demo` is English already; only a forced language needs switching (which also
    // records the preference in `settings`).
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
    rt.frame(0.0);
    rt
}

pub(super) fn runtime_for(scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized(scene, VIEWPORT)
}

pub(super) fn runtime_in(language: LanguagePref, scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized_in(language, scene, VIEWPORT)
}

pub(super) fn settle(rt: &mut Runtime<App>) {
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
}

pub(super) fn press_with(rt: &mut Runtime<App>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}

pub(super) fn press(rt: &mut Runtime<App>, key: Key) {
    press_with(rt, key, Mods::default());
}

pub(super) fn tab(rt: &mut Runtime<App>) {
    press(rt, Key::Tab);
}

pub(super) fn shift_tab(rt: &mut Runtime<App>) {
    let mods = Mods {
        shift: true,
        ..Mods::default()
    };
    press_with(rt, Key::Tab, mods);
}

pub(super) fn click(rt: &mut Runtime<App>, key: &str) {
    rt.click(key);
    settle(rt);
}

pub(super) fn focused(rt: &Runtime<App>) -> Option<ElementInfo> {
    rt.elements().into_iter().find(|e| e.focused && !e.exiting)
}

pub(super) fn focused_key(rt: &Runtime<App>) -> Option<String> {
    focused(rt).and_then(|e| e.key)
}

/// Tabs `n` times and returns the key focused after each press.
pub(super) fn tab_order(rt: &mut Runtime<App>, n: usize) -> Vec<String> {
    (0..n)
        .map(|_| {
            tab(rt);
            focused_key(rt).unwrap_or_default()
        })
        .collect()
}

// --- accessibility tree helpers -----------------------------------------------------------------

pub(super) fn walk<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(node);
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            walk(child, out);
        }
    }
}

pub(super) fn nodes(tree: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    walk(tree, &mut out);
    out
}

pub(super) fn key_of(node: &Value) -> &str {
    node.get("key").and_then(Value::as_str).unwrap_or("")
}

pub(super) fn node_by_key<'a>(tree: &'a Value, key: &str) -> Option<&'a Value> {
    nodes(tree).into_iter().find(|n| key_of(n) == key)
}

pub(super) fn node<'a>(tree: &'a Value, key: &str) -> &'a Value {
    node_by_key(tree, key).unwrap_or_else(|| panic!("no accessibility node keyed {key}"))
}

pub(super) fn name(node: &Value) -> &str {
    node.get("name").and_then(Value::as_str).unwrap_or("")
}

pub(super) fn role(node: &Value) -> &str {
    node.get("role").and_then(Value::as_str).unwrap_or("")
}

pub(super) fn level(node: &Value) -> Option<u64> {
    node.get("level").and_then(Value::as_u64)
}

fn is_current_page(node: &Value) -> bool {
    node.get("current").and_then(Value::as_str) == Some("page")
}

pub(super) fn has_state(node: &Value, state: &str) -> bool {
    node.get("states")
        .and_then(Value::as_array)
        .is_some_and(|s| s.iter().any(|v| v.as_str() == Some(state)))
}

pub(super) fn description(node: &Value) -> &str {
    node.get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
}

pub(super) fn can_focus(node: &Value) -> bool {
    node.get("actions")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("focus")))
}

fn lesson_name(tree: &Value, id: &str) -> String {
    name(node(tree, &format!("lesson/{id}"))).to_owned()
}

// --- names, roles and states ----------------------------------------------------------------------

#[test]
fn every_focusable_control_in_every_view_has_a_name() {
    for language in [LanguagePref::English, LanguagePref::Danish] {
        for (scene_name, scene) in views() {
            let rt = runtime_in(language, *scene);
            let tree = rt.accessibility_json();
            for n in nodes(&tree).into_iter().filter(|n| can_focus(n)) {
                assert!(
                    !name(n).trim().is_empty(),
                    "{scene_name} ({language:?}): focusable {:?} ({}) has no accessible name",
                    n.get("key"),
                    role(n)
                );
            }
        }
    }
}

#[test]
fn lesson_blocks_say_their_state_in_words() {
    let rt = runtime_for(scenes::week);
    let t = rt.accessibility_json();
    // Plain lesson: subject, day, spoken time range, room, teacher.
    assert_eq!(
        lesson_name(&t, "demo-1-2"),
        "Matematik A, Tuesday, 12:10 to 13:40, room 214, teacher ABC"
    );
    // Cancelled, added, room changed, time changed, teacher changed, the lesson in progress.
    let cancelled = lesson_name(&t, "demo-3-1");
    assert!(cancelled.ends_with("teacher JKL, cancelled"), "{cancelled}");
    assert!(lesson_name(&t, "demo-3-3").contains("new lesson"));
    let room = lesson_name(&t, "demo-2-2");
    assert!(room.contains("room changed from B12 to C04"), "{room}");
    let time = lesson_name(&t, "demo-1-3");
    assert!(time.contains("time changed, was 13:55 to 15:25"), "{time}");
    let teacher = lesson_name(&t, "demo-4-1");
    assert!(
        teacher.contains("teacher changed from MNO to STU"),
        "{teacher}"
    );
    let current = lesson_name(&t, "demo-2-1");
    assert!(current.contains("in progress"), "{current}");
    assert!(lesson_name(&t, "demo-0-1").contains("homework attached"));
    // The in-progress marker is only for the lesson under the clock.
    assert!(!lesson_name(&t, "demo-2-0").contains("in progress"));
    // Every lesson is a button, and none is named with a symbol a reader would spell out.
    let lessons: Vec<_> = nodes(&t)
        .into_iter()
        .filter(|n| key_of(n).starts_with("lesson/"))
        .collect();
    assert_eq!(lessons.len(), rt.state.snapshot.lessons.len());
    for n in lessons {
        assert_eq!(role(n), "button", "{}", name(n));
        assert!(
            !name(n).contains(['→', '–', '·']),
            "spoken label has symbols: {}",
            name(n)
        );
    }
}

#[test]
fn the_week_grid_is_a_list_of_lessons_per_day_under_day_headings() {
    let rt = runtime_for(scenes::week);
    let t = rt.accessibility_json();
    let wed = node(&t, "day/2026-12-09");
    assert_eq!(role(wed), "list");
    assert_eq!(name(wed), "Wednesday, Dec 9, today: 4 lessons");
    assert_eq!(name(node(&t, "day/2026-12-07")), "Monday, Dec 7: 4 lessons");
    // Lessons sit in list items of their day's list.
    let items = wed
        .get("children")
        .and_then(Value::as_array)
        .map_or(0, |c| c.iter().filter(|n| role(n) == "list-item").count());
    assert_eq!(items, 4);
    // One heading per day (today's says so), level 2 under the level-1 title.
    let head = node(&t, "day-head/2026-12-09");
    assert_eq!(role(head), "heading");
    assert_eq!(name(head), "Wednesday, Dec 9, today");
    assert_eq!(level(head), Some(2));
    assert_eq!(
        name(node(&t, "day-head/2026-12-10")),
        "Thursday, Dec 10; exam: Matematik A"
    );
    let title = node(&t, "topbar/title");
    assert_eq!(role(title), "heading");
    assert_eq!(level(title), Some(1));
    // The hour labels are decoration (every lesson names its own time).
    assert!(
        !nodes(&t)
            .iter()
            .any(|n| role(n) == "label" && name(n).ends_with(":00")),
        "gutter hours are hidden from assistive technology"
    );
}

#[test]
fn an_empty_day_is_named_as_such() {
    let rt = runtime_for(no_lessons);
    let t = rt.accessibility_json();
    let col = node(&t, "day/2026-12-09");
    assert_eq!(role(col), "group");
    assert_eq!(name(col), "Wednesday, Dec 9, today: no lessons");
}

#[test]
fn landmarks_frame_every_view() {
    for (scene_name, scene) in views() {
        let rt = runtime_for(*scene);
        let t = rt.accessibility_json();
        let all = nodes(&t);
        let count = |r: &str| all.iter().filter(|n| role(n) == r).count();
        // `phone-` and `-light` variants frame the same way as the plain scene.
        let base = scene_name
            .trim_start_matches("phone-")
            .trim_end_matches("-light");
        if base.ends_with("detail")
            || base.starts_with("microsoft-")
            || base.starts_with("picker")
            || base.contains("palette")
        {
            // The modal dialog is all assistive technology sees while it is open.
            assert_eq!(count("dialog"), 1);
            assert_eq!(count("main") + count("banner") + count("navigation"), 0);
            continue;
        }
        if base.starts_with("logout") {
            // The Log out confirmation is an alert dialog, modal the same way.
            assert_eq!(count("alert-dialog"), 1, "{scene_name}");
            assert_eq!(count("main") + count("banner") + count("navigation"), 0);
            continue;
        }
        assert_eq!(count("navigation"), 1, "{scene_name}");
        assert_eq!(count("banner"), 1, "{scene_name}");
        let main = all
            .iter()
            .find(|n| role(n) == "main")
            .unwrap_or_else(|| panic!("{scene_name}: no main landmark"));
        assert_eq!(
            name(main),
            i18n::t(rt.state.tr(), rt.state.view.title_key()),
            "{scene_name}"
        );
        let nav = all.iter().find(|n| role(n) == "navigation");
        assert_eq!(
            nav.map(|n| name(n).to_owned()),
            Some(i18n::t(rt.state.tr(), crate::i18n::k::NAV_PRIMARY_VIEWS)),
            "{scene_name}"
        );
    }
}

#[test]
fn navigation_and_the_toggle_expose_which_one_is_selected() {
    let mut rt = runtime_for(scenes::week);
    let t = rt.accessibility_json();
    assert!(is_current_page(node(&t, "nav/schedule")));
    assert!(!is_current_page(node(&t, "nav/assignments")));
    assert!(!is_current_page(node(&t, "nav/changes")));
    assert_eq!(role(node(&t, "nav/schedule")), "link");
    // Names carry the shortcut and, on Changes, the high-priority count the dot stands for.
    assert_eq!(name(node(&t, "nav/schedule")), "Schedule (press 2)");
    assert_eq!(
        name(node(&t, "nav/changes")),
        "Changes, 4 high priority (press 5)"
    );
    assert_eq!(name(node(&t, "nav/dashboard")), "Dashboard (press 1)");

    let group = node(&t, "topbar/segmented");
    assert_eq!(role(group), "radio-group");
    assert_eq!(name(group), "Schedule range");
    assert!(has_state(node(&t, "mode/week"), "checked"));
    assert!(!has_state(node(&t, "mode/day"), "checked"));

    click(&mut rt, "mode/day");
    let t = rt.accessibility_json();
    assert!(has_state(node(&t, "mode/day"), "checked"));
    assert!(!has_state(node(&t, "mode/week"), "checked"));

    click(&mut rt, "nav/changes");
    let t = rt.accessibility_json();
    assert!(is_current_page(node(&t, "nav/changes")));
    assert!(!is_current_page(node(&t, "nav/schedule")));
    // Settings is the current page while it is open.
    click(&mut rt, "settings");
    let t = rt.accessibility_json();
    assert!(is_current_page(node(&t, "settings")));
}

#[test]
fn the_rail_names_every_icon_only_button() {
    let rt = runtime_for(scenes::week_rail);
    let t = rt.accessibility_json();
    let expected = [
        ("nav/dashboard", "Dashboard (press 1)"),
        ("nav/schedule", "Schedule (press 2)"),
        ("nav/assignments", "Assignments (press 3)"),
        ("nav/homework", "Homework (press 4)"),
        ("nav/changes", "Changes, 4 high priority (press 5)"),
        ("nav/absence", "Absence (press 6)"),
        ("nav/grades", "Grades (press 7)"),
        ("settings", "Settings"),
        ("sync/refresh", "Sync now (R)"),
        ("logout", "Log out of Lectica"),
        ("sidebar/toggle", "Expand sidebar"),
    ];
    let elements = rt.elements();
    for (key, label) in expected {
        let n = node(&t, key);
        assert_eq!(name(n), label, "{key}");
        assert!(can_focus(n), "{key} is focusable");
        // The visible tooltip says it too, for sighted keyboard users.
        let e = elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("{key}"));
        assert!(e.help.as_deref().is_some_and(|h| !h.is_empty()), "{key}");
    }
}

#[test]
fn the_sync_stamp_is_a_polite_status_message() {
    let rt = runtime_for(scenes::week);
    let t = rt.accessibility_json();
    let status = node(&t, "sync/status");
    assert_eq!(role(status), "status");
    assert!(has_state(status, "live-polite"));
    // The view title announces a new week, day or view as well.
    assert!(has_state(node(&t, "topbar/title"), "live-polite"));
}

#[test]
fn the_rail_session_button_names_the_state_and_changes_shape() {
    let rt = runtime_for(rail_with_expired_session);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "session")), "Session expired. Sign in again");
}

#[test]
fn the_change_log_reads_in_order_and_says_the_priority() {
    let rt = runtime_for(scenes::changes);
    let t = rt.accessibility_json();
    let all = nodes(&t);
    let entries: Vec<_> = all
        .iter()
        .filter(|n| key_of(n).starts_with("change/"))
        .collect();
    assert_eq!(entries.len(), rt.state.changes.len());
    for (i, (n, entry)) in entries.iter().zip(&rt.state.changes).enumerate() {
        assert_eq!(key_of(n), format!("change/{i}"), "entries are in log order");
        let word = if entry.event.priority() == studica_core::model::Priority::High {
            "high priority"
        } else {
            "low priority"
        };
        assert!(name(n).contains(word), "{i}: {}", name(n));
        assert!(name(n).contains("Detected"), "{}", name(n));
        assert!(!name(n).contains(['→', '–', '·', '“']), "{}", name(n));
    }
    assert_eq!(
        name(entries[0]),
        "Fysik B, room changed, high priority. Wednesday 12:10 to 13:40, room changed from B12 to C04. Detected Today 08:02"
    );
    // Entries are list items of a per-day list under a day heading, newest day first.
    let headings: Vec<_> = all
        .iter()
        .filter(|n| role(n) == "heading" && level(n) == Some(2))
        .map(|n| name(n).to_owned())
        .collect();
    assert_eq!(headings, ["Today", "Yesterday", "Monday, Dec 7"]);
    assert_eq!(all.iter().filter(|n| role(n) == "list").count(), 3);
    assert_eq!(
        all.iter().filter(|n| role(n) == "list-item").count(),
        entries.len()
    );
}

#[test]
fn settings_switches_have_names_descriptions_and_state() {
    let mut rt = runtime_for(scenes::settings);
    let t = rt.accessibility_json();
    let switches = [
        ("settings/pause-notifications", "Pause notifications", false),
        (
            "settings/start-with-os",
            "Start Lectica when I log in",
            false,
        ),
        (
            "settings/software-renderer",
            "Use software rendering",
            false,
        ),
        (
            "settings/ai-access",
            "Let AI assistants read your school data",
            false,
        ),
        ("settings/week-view", "Week view by default", true),
    ];
    for (key, label, on) in switches {
        let n = node(&t, key);
        assert_eq!(role(n), "switch", "{key}");
        assert_eq!(name(n), label);
        assert!(description(n).len() > 20, "{key} has a description");
        assert_eq!(has_state(n, "checked"), on, "{key}");
    }
    // Sections are named groups under level-2 headings; the page title is level 1.
    for section in [
        "notifications",
        "startup",
        "appearance",
        "language",
        "schedule",
        "session",
        "graphics",
        "about",
    ] {
        let g = node(&t, &format!("settings/section/{section}"));
        assert_eq!(role(g), "group");
        assert!(name(g).eq_ignore_ascii_case(section), "{}", name(g));
    }
    assert_eq!(level(node(&t, "topbar/title")), Some(1));
    assert_eq!(role(node(&t, "settings/sign-out")), "button");
    assert_eq!(name(node(&t, "settings/sign-out")), "Sign out");

    click(&mut rt, "settings/pause-notifications");
    let t = rt.accessibility_json();
    assert!(has_state(
        node(&t, "settings/pause-notifications"),
        "checked"
    ));
    assert!(rt.state.settings.notifications_paused);
    // Enter and Space both flip a focused switch.
    let mut rt = runtime_for(scenes::settings);
    let order = tab_order(&mut rt, 13);
    assert_eq!(
        order.last().map(String::as_str),
        Some("settings/pause-notifications")
    );
    press(&mut rt, Key::Enter);
    assert!(rt.state.settings.notifications_paused, "Enter flips it");
    press(&mut rt, Key::Text(" ".into()));
    assert!(!rt.state.settings.notifications_paused, "Space flips it");
}

#[test]
fn the_slide_over_is_a_named_modal_dialog_and_hides_the_page() {
    let rt = runtime_for(scenes::detail);
    let t = rt.accessibility_json();
    let dialog = node(&t, "detail");
    assert_eq!(role(dialog), "dialog");
    assert_eq!(name(dialog), "Lesson details: Fysik B");
    assert!(has_state(dialog, "modal"), "{dialog}");
    // Everything outside the modal dialog is out of the accessibility tree.
    assert!(node_by_key(&t, "nav/schedule").is_none());
    assert!(node_by_key(&t, "lesson/demo-0-0").is_none());
    // Heading levels: the subject is a level-2 title; its sections are level 3.
    let all = nodes(&t);
    let headings: Vec<_> = all
        .iter()
        .filter(|n| role(n) == "heading")
        .map(|n| (name(n).to_owned(), level(n)))
        .collect();
    assert!(
        headings.contains(&("Fysik B".to_owned(), Some(2))),
        "{headings:?}"
    );
    for section in ["Note", "Homework", "Change history"] {
        assert!(
            headings.contains(&(section.to_owned(), Some(3))),
            "{section}: {headings:?}"
        );
    }
    // The change history is a list; its entries are said without arrows or dashes.
    assert!(all.iter().any(|n| role(n) == "list"));
    let items = all.iter().filter(|n| role(n) == "list-item").count();
    assert_eq!(items, rt.state.history(&crate::demo::lesson_id(2, 2)).len());
    for n in &all {
        assert!(
            !(role(n) == "label" && name(n).contains(['→', '–'])),
            "history text read with symbols: {}",
            name(n)
        );
    }
}

// --- focus ------------------------------------------------------------------------------------------

#[test]
fn tab_order_follows_the_visual_order_of_the_schedule() {
    let mut rt = runtime_for(scenes::week);
    let mut expected: Vec<String> = [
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
        // The segmented control is one Tab stop (arrows choose Week or Day).
        "mode/week",
        "period/prev",
        "period/today",
        "period/next",
        "period/calendar",
    ]
    .map(str::to_owned)
    .to_vec();
    // Then every lesson, day by day and earliest first.
    let mut lessons: Vec<_> = rt.state.snapshot.lessons.iter().collect();
    lessons.sort_by_key(|l| (l.time.start, l.id.0.clone()));
    expected.extend(lessons.iter().map(|l| format!("lesson/{}", l.id.0)));
    let order = tab_order(&mut rt, expected.len());
    assert_eq!(order, expected);
    // The ring wraps rather than trapping, and Shift+Tab walks it backwards.
    tab(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("nav/dashboard"));
    shift_tab(&mut rt);
    assert_eq!(
        focused_key(&rt).as_deref(),
        expected.last().map(String::as_str)
    );
    shift_tab(&mut rt);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(expected[expected.len() - 2].as_str())
    );
}

#[test]
fn tab_order_in_the_other_views() {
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
    let mut rt = runtime_for(scenes::changes);
    let expected: Vec<String> = shell
        .iter()
        .map(|s| (*s).to_owned())
        .chain((0..rt.state.changes.len()).map(|i| format!("change/{i}")))
        .collect();
    assert_eq!(tab_order(&mut rt, expected.len()), expected);

    let mut rt = runtime_for(scenes::settings);
    let expected: Vec<String> = shell
        .iter()
        .map(|s| (*s).to_owned())
        .chain(
            [
                "settings/back",
                "settings/pause-notifications",
                "settings/notify-deadlines",
                "settings/notify-grades",
                "settings/notify-grade-values",
                "settings/notify-weekly",
                "settings/start-with-os",
                // The appearance and language radio groups are one Tab stop each (on the
                // selected option).
                "settings/theme/system",
                "settings/language/system",
                "settings/week-view",
                "settings/sign-out",
                "settings/microsoft",
                "settings/calendar-export",
                "settings/calendar-deadlines",
                "settings/ai-access",
                "settings/software-renderer",
            ]
            .map(str::to_owned),
        )
        .collect();
    assert_eq!(tab_order(&mut rt, expected.len()), expected);

    // The rail keeps the same order, icon by icon.
    let mut rt = runtime_for(scenes::week_rail);
    assert_eq!(
        tab_order(&mut rt, shell.len()),
        shell.map(str::to_owned).to_vec()
    );
}

#[test]
fn the_segmented_toggle_is_one_tab_stop_that_arrows_operate() {
    let mut rt = runtime_for(scenes::week);
    let order = tab_order(&mut rt, 12);
    assert_eq!(order.last().map(String::as_str), Some("mode/week"));
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.mode, Mode::Day, "Right selects Day");
    assert_eq!(focused_key(&rt).as_deref(), Some("mode/day"));
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.mode, Mode::Week, "Left selects Week");
    assert_eq!(focused_key(&rt).as_deref(), Some("mode/week"));
    // One stop: Tab leaves the group.
    tab(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("period/prev"));
}

#[test]
fn a_click_on_the_toggle_leaves_left_and_right_stepping_the_period() {
    let mut rt = runtime_for(scenes::week);
    click(&mut rt, "mode/day");
    assert_eq!(rt.state.mode, Mode::Day);
    let before = rt.state.anchor;
    press(&mut rt, Key::Right);
    assert_eq!(
        rt.state.mode,
        Mode::Day,
        "Right does not flip the toggle back"
    );
    assert_eq!(rt.state.anchor, timeline::step_school_day(before, 1));
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.anchor, before);
}

#[test]
fn enter_and_space_open_a_lesson_and_focus_moves_in_then_back() {
    let mut rt = runtime_for(scenes::week);
    // Tab to the second lesson of Monday.
    let order = tab_order(&mut rt, 18);
    assert_eq!(order.last().map(String::as_str), Some("lesson/demo-0-1"));
    press(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.selected.as_ref().map(|i| i.0.as_str()),
        Some("demo-0-1")
    );
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("detail/close"),
        "focus moves into the dialog"
    );
    // Tab cannot leave the dialog, and Escape is the way out.
    for _ in 0..4 {
        tab(&mut rt);
        let f = focused_key(&rt).unwrap_or_default();
        assert!(f.starts_with("detail/"), "focus escaped to {f}");
    }
    press(&mut rt, Key::Escape);
    assert!(rt.state.selected.is_none());
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("lesson/demo-0-1"),
        "focus returns to the lesson"
    );
    // Space opens it too, and the close button returns focus the same way.
    press(&mut rt, Key::Text(" ".into()));
    assert!(rt.state.selected.is_some());
    press(&mut rt, Key::Enter);
    assert!(
        rt.state.selected.is_none(),
        "Enter presses the focused close button"
    );
    assert_eq!(focused_key(&rt).as_deref(), Some("lesson/demo-0-1"));
}

#[test]
fn focus_returns_to_the_change_entry_after_the_slide_over() {
    let mut rt = runtime_for(scenes::changes);
    let order = tab_order(&mut rt, 13);
    assert_eq!(order.last().map(String::as_str), Some("change/1"));
    press(&mut rt, Key::Enter);
    assert!(rt.state.selected.is_some());
    assert_eq!(focused_key(&rt).as_deref(), Some("detail/close"));
    press(&mut rt, Key::Escape);
    assert_eq!(focused_key(&rt).as_deref(), Some("change/1"));
    // A pointer open and close ends on the lesson too.
    let mut rt = runtime_for(scenes::week);
    click(&mut rt, "lesson/demo-2-2");
    assert_eq!(focused_key(&rt).as_deref(), Some("detail/close"));
    click(&mut rt, "detail/close");
    assert_eq!(focused_key(&rt).as_deref(), Some("lesson/demo-2-2"));
}

#[test]
fn keyboard_focus_scrolls_a_lesson_into_view() {
    // A short window: the afternoon lessons start below the fold.
    let mut rt = runtime_sized(scenes::week, (1100.0, 400.0));
    let order = tab_order(&mut rt, 20);
    assert_eq!(order.last().map(String::as_str), Some("lesson/demo-0-3"));
    let f = focused(&rt).expect("a focused lesson");
    assert!(
        f.visible[3] >= f.rect[3] - 0.5,
        "focused lesson is clipped: {f:?}"
    );
}

#[test]
fn the_slide_over_scrolls_from_the_keyboard() {
    let mut rt = runtime_sized(scenes::detail, (1100.0, 300.0));
    let top = |rt: &Runtime<App>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("detail/history/1"))
            .map_or(f32::MAX, |e| e.rect[1])
    };
    let before = top(&rt);
    press(&mut rt, Key::PageDown);
    assert!(top(&rt) < before, "PageDown scrolls the panel under focus");
}

#[test]
fn escape_and_back_leave_settings() {
    let mut rt = runtime_for(scenes::week);
    click(&mut rt, "settings");
    assert_eq!(rt.state.view, View::Settings);
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.view, View::Schedule);
    click(&mut rt, "settings");
    click(&mut rt, "settings/back");
    assert_eq!(rt.state.view, View::Schedule);
}

// --- target size, the ring, motion, text size ----------------------------------------------------------

#[test]
fn every_focusable_control_is_at_least_24_points_square() {
    for (scene_name, scene) in views() {
        let rt = runtime_for(*scene);
        for e in rt
            .elements()
            .into_iter()
            .filter(|e| e.focusable && !e.exiting && !e.inert)
        {
            assert!(
                e.rect[2] >= 24.0 && e.rect[3] >= 24.0,
                "{scene_name}: {:?} is {}x{}",
                e.key,
                e.rect[2],
                e.rect[3]
            );
        }
    }
}

#[test]
fn keyboard_focus_draws_the_ring_and_pointer_focus_does_not() {
    let mut rt = runtime_for(scenes::week);
    tab(&mut rt);
    let f = focused(&rt).expect("focused");
    assert!(f.focus_visible, "Tab shows the ring on {:?}", f.key);
    let mut rt = runtime_for(scenes::week);
    click(&mut rt, "nav/changes");
    assert!(
        focused(&rt).is_none_or(|f| !f.focus_visible),
        "a click does not draw a ring"
    );
}

#[test]
fn the_focus_ring_contrasts_with_every_surface_it_can_sit_on() {
    let t = Theme::dark();
    let surfaces = [
        ("base", t.bg_base),
        ("surface", t.bg_surface),
        ("elevated", t.bg_elevated),
        ("today column", t.bg_base.mix(t.accent_primary, 0.035)),
    ];
    for (name, bg) in surfaces {
        let r = super::theme::contrast(t.accent_primary, bg);
        assert!(r >= 3.0, "ring on {name}: {r:.2}:1");
    }
}

#[test]
fn views_have_no_motion_to_reduce() {
    // Opening the slide-over lands at once, with or without the OS reduced-motion setting.
    for reduced in [false, true] {
        let mut rt = runtime_for(scenes::week);
        rt.set_system_reduced_motion(reduced);
        rt.frame(1.0 / 60.0);
        rt.click("lesson/demo-2-2");
        rt.frame(1.0 / 60.0);
        let rect = |rt: &Runtime<App>| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("detail"))
                .map(|e| e.rect)
        };
        let first = rect(&rt);
        for _ in 0..20 {
            rt.frame(1.0 / 60.0);
        }
        assert!(first.is_some());
        assert_eq!(first, rect(&rt), "reduced_motion={reduced}");
    }
}

#[test]
fn the_os_text_size_zooms_the_layout_and_nothing_is_cut() {
    let mut rt = runtime_for(scenes::week);
    assert_eq!(rt.zoom(), 1.0);
    rt.set_system_text_scale(1.5);
    settle(&mut rt);
    assert_eq!(
        rt.zoom(),
        1.5,
        "Windows text size reaches the view as a page zoom"
    );
    // The window keeps its size in points; the layout gets 1/1.5 of it.
    let root = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("root"))
        .expect("root");
    assert!(
        (root.rect[2] - VIEWPORT.0 / 1.5).abs() < 1.0,
        "{:?}",
        root.rect
    );
    // Nothing is cut at 125% and 150%, in any view, even at the smallest window the app allows.
    for scale in [1.25_f32, 1.5] {
        for (scene_name, scene) in views() {
            for size in [VIEWPORT, (900.0, 600.0)] {
                let mut rt = runtime_sized(*scene, size);
                rt.set_system_text_scale(scale);
                settle(&mut rt);
                let elements = rt.elements();
                let blocks: Vec<_> = elements
                    .iter()
                    .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lesson/")))
                    .collect();
                // The command palette's card keeps its field and footer on screen at the
                // smallest window even when the text is zoomed. The card and the hint carry
                // no text of their own, so this walks every element, not just the text ones.
                if scene_name.starts_with("palette") {
                    for e in elements.iter().filter(|e| !e.exiting) {
                        if e.key.as_deref().is_some_and(|k| {
                            matches!(
                                k,
                                "palette" | "palette/input" | "palette/status" | "palette/hint"
                            )
                        }) {
                            assert!(
                                e.rect[1] >= -0.5
                                    && e.rect[1] + e.rect[3] <= rt.zoom().recip() * size.1 + 0.5,
                                "{scene_name} at {scale} in {size:?}: {:?} leaves the window vertically: {:?}",
                                e.key,
                                e.rect
                            );
                        }
                    }
                }
                for e in elements.iter().filter(|e| !e.exiting && e.text.is_some()) {
                    // A lesson's subject may end in an ellipsis in a narrow column (its full
                    // name is the accessible name and the slide-over); no other text may.
                    let in_block = blocks.iter().any(|b| e.path.starts_with(&b.path));
                    assert!(
                        in_block || !e.text_cut,
                        "{scene_name} at {scale} in {size:?}: {:?} is cut",
                        e.text
                    );
                    // And nothing spills out of the window or its lesson block.
                    assert!(
                        e.rect[0] + e.rect[2] <= rt.zoom().recip() * size.0 + 0.5,
                        "{scene_name} at {scale} in {size:?}: {:?} leaves the window: {:?}",
                        e.text,
                        e.rect
                    );
                    if let Some(b) = blocks.iter().find(|b| e.path.starts_with(&b.path)) {
                        assert!(
                            e.rect[0] + e.rect[2] <= b.rect[0] + b.rect[2] + 0.5,
                            "{scene_name} at {scale} in {size:?}: {:?} leaves its block",
                            e.text
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn subjects_stay_whole_in_a_narrow_week_grid() {
    // 200% text in a 1280-point window lays out 640 points wide; 150% in 1100 lays out 733. The
    // room drops to row two so the subject keeps the whole row.
    for (scale, size) in [(2.0_f32, (1280.0, 720.0)), (1.5, (1100.0, 720.0))] {
        let mut rt = runtime_sized(scenes::week, size);
        rt.set_system_text_scale(scale);
        settle(&mut rt);
        let subjects: Vec<String> = rt
            .state
            .snapshot
            .lessons
            .iter()
            .map(|l| l.subject.clone())
            .collect();
        let titles: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.text.as_ref().is_some_and(|t| subjects.contains(t)))
            .collect();
        assert!(titles.len() >= subjects.len(), "{} titles", titles.len());
        for e in titles {
            assert!(!e.text_cut, "{scale}: {:?} is cut", e.text);
        }
    }
}

#[test]
fn a_narrow_layout_folds_the_sidebar_into_the_rail() {
    let mut rt = runtime_for(scenes::week);
    rt.set_system_text_scale(2.0);
    settle(&mut rt);
    let sidebar = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("sidebar"))
        .expect("sidebar");
    assert_eq!(
        sidebar.rect[2],
        super::shell::RAIL_W,
        "550 points wide is compact"
    );
    // Collapsing is no longer a choice there: the toggle is gone, everything else is named.
    let t = rt.accessibility_json();
    assert!(node_by_key(&t, "sidebar/toggle").is_none());
    assert_eq!(name(node(&t, "nav/schedule")), "Schedule (press 2)");
    assert!(
        !rt.state.settings.sidebar_collapsed,
        "the setting itself is untouched"
    );
}

#[test]
fn short_blocks_keep_a_state_word_on_screen() {
    // A 45-minute lesson is too short for the badge line; the strongest change takes row two.
    let rt = runtime_for(short_lessons);
    let texts: Vec<String> = rt
        .elements()
        .iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text.clone())
        .collect();
    for word in ["Cancelled", "NEW", "B12 → C04"] {
        assert!(
            texts.iter().any(|t| t == word),
            "{word} is on screen in short blocks: {texts:?}"
        );
    }
    // And all of it stays inside its block.
    let elements = rt.elements();
    for block in elements
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lesson/")))
    {
        for e in elements
            .iter()
            .filter(|e| e.text.is_some() && e.path.starts_with(&block.path))
        {
            let (b, r) = (block.rect, e.rect);
            assert!(
                r[0] >= b[0] - 0.5
                    && r[1] >= b[1] - 0.5
                    && r[0] + r[2] <= b[0] + b[2] + 0.5
                    && r[1] + r[3] <= b[1] + b[3] + 0.5,
                "{:?} {r:?} escapes {b:?}",
                e.text
            );
        }
    }
}

// --- the calendar popover ----------------------------------------------------------------------------

fn picker_cell(date: &str) -> String {
    format!("picker/day/{date}")
}

fn open_picker(rt: &mut Runtime<App>) {
    click(rt, "period/calendar");
    assert!(rt.state.picker.open, "the calendar button opens it");
}

#[test]
fn the_calendar_button_is_named_for_the_mode_and_announces_its_popup() {
    let rt = runtime_for(scenes::week);
    let t = rt.accessibility_json();
    let button = node(&t, "period/calendar");
    assert_eq!(role(button), "button");
    assert_eq!(name(button), "Choose a week");
    let rt = runtime_for(scenes::day);
    assert_eq!(
        name(node(&rt.accessibility_json(), "period/calendar")),
        "Choose a day"
    );
    let rt = runtime_in(LanguagePref::Danish, scenes::week);
    assert_eq!(
        name(node(&rt.accessibility_json(), "period/calendar")),
        "Vælg en uge"
    );
}

#[test]
fn the_calendar_is_a_named_modal_dialog_with_a_weekday_labelled_month_grid() {
    let rt = runtime_for(scenes::picker);
    let t = rt.accessibility_json();
    let dialog = node(&t, "picker");
    assert_eq!(role(dialog), "dialog");
    assert_eq!(name(dialog), "Choose a week");
    assert!(has_state(dialog, "modal"), "{dialog}");
    // The page behind it is out of the tree while it is open.
    assert!(node_by_key(&t, "nav/schedule").is_none());
    assert_eq!(name(node(&t, "picker/title")), "December 2026");
    assert_eq!(role(node(&t, "picker/title")), "heading");
    assert_eq!(name(node(&t, "picker/grid")), "December 2026");
    let all = nodes(&t);
    let headers: Vec<&str> = all
        .iter()
        .filter(|n| role(n) == "column-header")
        .map(|n| name(n))
        .collect();
    assert_eq!(
        headers,
        [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday"
        ]
    );
    let mut grid_nodes = Vec::new();
    walk(node(&t, "picker/grid"), &mut grid_nodes);
    assert_eq!(
        grid_nodes
            .iter()
            .filter(|node| role(node) == "column-header")
            .count(),
        7,
        "the grid owns its seven column headers"
    );
    let cells: Vec<_> = all.iter().filter(|n| role(n) == "grid-cell").collect();
    assert_eq!(cells.len(), 42, "six weeks of seven days");
    // Today carries its own word, in the same form the schedule names a day.
    assert_eq!(
        name(node(&t, &picker_cell("2026-12-09"))),
        "Wednesday, Dec 9, today, selected week"
    );
    assert_eq!(name(node(&t, &picker_cell("2026-12-21"))), "Monday, Dec 21");
}

#[test]
fn the_selected_week_or_day_is_exposed_as_selection_and_today_as_the_current_date() {
    let selected = |rt: &Runtime<App>| -> Vec<String> {
        let t = rt.accessibility_json();
        nodes(&t)
            .into_iter()
            .filter(|n| role(n) == "grid-cell" && has_state(n, "selected"))
            .map(|n| key_of(n).to_owned())
            .collect()
    };
    let rt = runtime_for(scenes::picker);
    let week: Vec<String> = (7..=13)
        .map(|d| picker_cell(&format!("2026-12-{d:02}")))
        .collect();
    assert_eq!(
        selected(&rt),
        week,
        "Week mode selects the seven days of the week"
    );
    let t = rt.accessibility_json();
    assert_eq!(
        node(&t, &picker_cell("2026-12-09"))
            .get("current")
            .and_then(Value::as_str),
        Some("date")
    );
    let rt = runtime_for(scenes::picker_day);
    assert_eq!(
        selected(&rt),
        [picker_cell("2026-12-09")],
        "Day mode selects exactly the shown day"
    );
    assert_eq!(
        name(node(&rt.accessibility_json(), &picker_cell("2026-12-09"))),
        "Wednesday, Dec 9, today, selected"
    );
}

#[test]
fn opening_puts_focus_on_the_shown_day_and_escape_hands_it_back() {
    let mut rt = runtime_for(scenes::week);
    // Keyboard open: Tab to the calendar button and press it.
    let order = tab_order(&mut rt, 16);
    assert_eq!(order.last().map(String::as_str), Some("period/calendar"));
    press(&mut rt, Key::Enter);
    assert!(rt.state.picker.open);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-09").as_str()),
        "focus lands on the day the schedule is on"
    );
    press(&mut rt, Key::Escape);
    assert!(!rt.state.picker.open, "Escape closes it");
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("period/calendar"),
        "and focus goes back to the button"
    );
    assert_eq!(
        rt.state.anchor,
        crate::demo::fixed_now().date(),
        "nothing was picked"
    );
}

#[test]
fn the_grid_is_one_tab_stop_between_the_month_buttons() {
    let mut rt = runtime_for(scenes::picker);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-09").as_str())
    );
    let order = tab_order(&mut rt, 4);
    assert_eq!(
        order,
        [
            "picker/prev",
            "picker/next",
            picker_cell("2026-12-09").as_str(),
            "picker/prev"
        ],
        "month buttons, then the grid's one stop, wrapping inside the dialog"
    );
}

#[test]
fn the_arrows_move_the_focused_day_and_the_month_follows() {
    let mut rt = runtime_for(scenes::picker);
    press(&mut rt, Key::Right);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-10").as_str())
    );
    press(&mut rt, Key::Down);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-17").as_str()),
        "Down is a week"
    );
    press(&mut rt, Key::Left);
    press(&mut rt, Key::Up);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-09").as_str())
    );
    press(&mut rt, Key::Home);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-07").as_str()),
        "Home is Monday"
    );
    press(&mut rt, Key::End);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2026-12-13").as_str()),
        "End is Sunday"
    );
    // Walking past the end of the month turns the page.
    for _ in 0..19 {
        press(&mut rt, Key::Right);
    }
    assert_eq!(rt.state.picker.focus.to_string(), "2027-01-01");
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(picker_cell("2027-01-01").as_str())
    );
    assert_eq!(
        name(node(&rt.accessibility_json(), "picker/title")),
        "January 2027"
    );
    press(&mut rt, Key::PageUp);
    assert_eq!(rt.state.picker.focus.to_string(), "2026-12-01");
    press(&mut rt, Key::PageDown);
    assert_eq!(rt.state.picker.focus.to_string(), "2027-01-01");
    // The window shortcuts are out of play behind the dialog: the schedule did not move.
    assert_eq!(rt.state.anchor.to_string(), "2026-12-09");
}

#[test]
fn the_month_buttons_turn_the_page_and_say_so() {
    let mut rt = runtime_for(scenes::picker);
    click(&mut rt, "picker/next");
    assert_eq!(
        name(node(&rt.accessibility_json(), "picker/title")),
        "January 2027"
    );
    assert!(rt.state.picker.open, "turning the page keeps it open");
    click(&mut rt, "picker/prev");
    click(&mut rt, "picker/prev");
    assert_eq!(
        name(node(&rt.accessibility_json(), "picker/title")),
        "November 2026"
    );
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "picker/prev")), "Previous month");
    assert_eq!(name(node(&t, "picker/next")), "Next month");
    assert_eq!(
        rt.state.anchor.to_string(),
        "2026-12-09",
        "browsing months picks nothing"
    );
}

#[test]
fn week_mode_picks_the_containing_week_and_returns_focus() {
    let mut rt = runtime_for(scenes::picker);
    // A Saturday of a later week: the week is the one that contains it.
    click(&mut rt, &picker_cell("2026-12-26"));
    assert!(!rt.state.picker.open, "picking closes it");
    assert_eq!(rt.state.anchor.to_string(), "2026-12-21");
    assert_eq!(
        name(node(&rt.accessibility_json(), "topbar/title")),
        "Week 52 · Dec 2026"
    );
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("period/calendar"),
        "focus is not stranded on a removed cell"
    );
    // The keyboard does the same: Return on a focused day.
    let mut rt = runtime_for(scenes::picker);
    for _ in 0..2 {
        press(&mut rt, Key::Down);
    }
    press(&mut rt, Key::Enter);
    assert!(!rt.state.picker.open);
    assert_eq!(rt.state.anchor.to_string(), "2026-12-21", "Dec 23's week");
    assert_eq!(focused_key(&rt).as_deref(), Some("period/calendar"));
}

#[test]
fn day_mode_picks_the_exact_school_day_and_a_weekend_means_the_next_monday() {
    let mut rt = runtime_for(scenes::picker_day);
    click(&mut rt, &picker_cell("2026-12-17"));
    assert!(!rt.state.picker.open);
    assert_eq!(rt.state.anchor.to_string(), "2026-12-17");
    assert_eq!(
        name(node(&rt.accessibility_json(), "topbar/title")),
        "Thursday, Dec 17"
    );
    // The existing rule for a weekend day: the school day that follows.
    let mut rt = runtime_for(scenes::picker_day);
    click(&mut rt, &picker_cell("2026-12-12"));
    assert_eq!(rt.state.anchor.to_string(), "2026-12-14");
    let mut rt = runtime_for(scenes::picker_day);
    click(&mut rt, &picker_cell("2026-12-13"));
    assert_eq!(rt.state.anchor.to_string(), "2026-12-14");
    // The mode survives a pick.
    assert_eq!(rt.state.mode, Mode::Day);
}

#[test]
fn opening_login_closes_the_calendar() {
    let mut rt = runtime_for(scenes::week);
    open_picker(&mut rt);
    assert!(rt.state.picker.open);
    rt.state.open_login();
    assert!(!rt.state.picker.open);
    settle(&mut rt);
    assert!(node_by_key(&rt.accessibility_json(), "picker").is_none());
}

#[test]
fn an_outside_click_closes_the_calendar_without_picking() {
    let mut rt = runtime_for(scenes::week);
    open_picker(&mut rt);
    // Click the sidebar brand area, well outside the popover.
    rt.pointer_down(20.0, 700.0);
    rt.pointer_up(20.0, 700.0);
    settle(&mut rt);
    assert!(!rt.state.picker.open);
    assert_eq!(rt.state.anchor.to_string(), "2026-12-09");
}

#[test]
fn leaving_the_schedule_closes_the_calendar() {
    let mut rt = runtime_for(scenes::picker);
    rt.update(|s, _| s.set_view(View::Changes));
    settle(&mut rt);
    assert!(!rt.state.picker.open);
    assert!(node_by_key(&rt.accessibility_json(), "picker").is_none());
}

#[test]
fn danish_calendar_names_and_months_are_localized() {
    let rt = runtime_in(LanguagePref::Danish, scenes::picker);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "picker")), "Vælg en uge");
    assert_eq!(name(node(&t, "picker/title")), "december 2026");
    assert_eq!(name(node(&t, "picker/prev")), "Forrige måned");
    assert_eq!(name(node(&t, "picker/next")), "Næste måned");
    assert_eq!(
        name(node(&t, &picker_cell("2026-12-09"))),
        "onsdag 9. dec., i dag, valgt uge"
    );
    let headers: Vec<&str> = nodes(&t)
        .into_iter()
        .filter(|n| role(n) == "column-header")
        .map(name)
        .collect();
    assert_eq!(headers[0], "mandag");
    assert_eq!(headers[6], "søndag");
    let rt = runtime_in(LanguagePref::Danish, scenes::picker_day);
    assert_eq!(
        name(node(&rt.accessibility_json(), &picker_cell("2026-12-09"))),
        "onsdag 9. dec., i dag, valgt"
    );
}

#[test]
fn every_calendar_target_is_at_least_24_points_square() {
    for scene in [scenes::picker, scenes::picker_day, scenes::picker_month_end] {
        let rt = runtime_for(scene);
        let cells = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.focusable
                    && !e.exiting
                    && e.key.as_deref().is_some_and(|k| k.starts_with("picker/"))
            })
            .count();
        assert!(cells >= 44, "42 days and two month buttons, got {cells}");
        for e in rt.elements().into_iter().filter(|e| {
            e.focusable
                && !e.exiting
                && !e.inert
                && e.key.as_deref().is_some_and(|k| k.starts_with("picker/"))
        }) {
            assert!(
                e.rect[2] >= 24.0 && e.rect[3] >= 24.0,
                "{:?} is {}x{}",
                e.key,
                e.rect[2],
                e.rect[3]
            );
        }
    }
}

#[test]
fn the_calendar_text_contrasts_with_its_surface() {
    let t = Theme::dark();
    let selected_week = t.bg_elevated.mix(t.accent_primary, 0.18);
    for (what, ink, bg) in [
        ("day number", t.text_primary, t.bg_elevated),
        ("outside day", t.text_secondary, t.bg_elevated),
        ("weekday header", t.text_secondary, t.bg_elevated),
        ("day in the selected week", t.text_primary, selected_week),
        (
            "outside day in the selected week",
            t.text_secondary,
            selected_week,
        ),
        ("selected day", t.on_accent, t.accent_solid),
    ] {
        let r = super::theme::contrast(ink, bg);
        assert!(r >= 4.5, "{what}: {r:.2}:1");
    }
    let r = super::theme::contrast(t.accent_primary, t.bg_elevated);
    assert!(r >= 3.0, "today's ring: {r:.2}:1");
}

// --- Danish (the second catalog) ---------------------------------------------------------------------

#[test]
fn danish_lesson_and_day_names_are_localized() {
    let rt = runtime_in(LanguagePref::Danish, scenes::week);
    let t = rt.accessibility_json();
    // Subject, weekday, spoken time range, room, teacher — all in Danish, no spelled-out symbols.
    assert_eq!(
        lesson_name(&t, "demo-1-2"),
        "Matematik A, tirsdag 12:10 til 13:40, lokale 214, lærer ABC"
    );
    let cancelled = lesson_name(&t, "demo-3-1");
    assert!(cancelled.ends_with("lærer JKL, aflyst"), "{cancelled}");
    let room = lesson_name(&t, "demo-2-2");
    assert!(room.contains("lokale ændret fra B12 til C04"), "{room}");
    let time = lesson_name(&t, "demo-1-3");
    assert!(
        time.contains("tidspunkt ændret, var 13:55 til 15:25"),
        "{time}"
    );
    assert!(lesson_name(&t, "demo-2-1").contains("i gang"));
    assert!(lesson_name(&t, "demo-0-1").contains("lektier tilknyttet"));
    // Day headings and columns follow the Danish date order.
    assert_eq!(
        name(node(&t, "day-head/2026-12-09")),
        "onsdag 9. dec., i dag"
    );
    assert_eq!(
        name(node(&t, "day/2026-12-09")),
        "onsdag 9. dec., i dag: 4 lektioner"
    );
    // Navigation and the week title.
    assert_eq!(name(node(&t, "nav/schedule")), "Skema (tryk 2)");
    assert_eq!(
        name(node(&t, "nav/changes")),
        "Ændringer, 4 med høj prioritet (tryk 5)"
    );
    assert_eq!(name(node(&t, "topbar/title")), "Uge 50 · dec. 2026");
}

#[test]
fn danish_change_log_names_are_localized() {
    let rt = runtime_in(LanguagePref::Danish, scenes::changes);
    let t = rt.accessibility_json();
    let all = nodes(&t);
    let entries: Vec<_> = all
        .iter()
        .filter(|n| key_of(n).starts_with("change/"))
        .collect();
    assert_eq!(
        name(entries[0]),
        "Fysik B, lokale ændret, høj prioritet. onsdag 12:10 til 13:40, \
         lokale ændret fra B12 til C04. Opdaget i dag 08:02"
    );
    let headings: Vec<_> = all
        .iter()
        .filter(|n| role(n) == "heading" && level(n) == Some(2))
        .map(|n| name(n).to_owned())
        .collect();
    assert_eq!(headings, ["I dag", "I går", "mandag 7. dec."]);
}

#[test]
fn danish_settings_and_dialog_names_are_localized() {
    let rt = runtime_in(LanguagePref::Danish, scenes::settings);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "settings/pause-notifications")),
        "Sæt notifikationer på pause"
    );
    assert_eq!(
        name(node(&t, "settings/start-with-os")),
        "Start Lectica, når jeg logger ind"
    );
    assert_eq!(
        name(node(&t, "settings/software-renderer")),
        "Brug softwarerendering"
    );
    assert_eq!(name(node(&t, "settings/sign-out")), "Log ud");
    // The language picker names each option in its own language.
    assert_eq!(name(node(&t, "settings/language/system")), "System");
    assert_eq!(name(node(&t, "settings/language/da")), "Dansk");
    assert_eq!(name(node(&t, "settings/language/en")), "English");
    // Section keys stay language-neutral; the titles are Danish.
    for (key, title) in [
        ("notifications", "Notifikationer"),
        ("startup", "Opstart"),
        ("appearance", "Udseende"),
        ("language", "Sprog"),
        ("schedule", "Skema"),
        ("session", "Session"),
        ("about", "Om"),
    ] {
        let g = node(&t, &format!("settings/section/{key}"));
        assert_eq!(role(g), "group", "{key}");
        assert_eq!(name(g), title, "{key}");
    }

    let rt = runtime_in(LanguagePref::Danish, scenes::detail);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "detail")), "Lektionsdetaljer: Fysik B");
    let all = nodes(&t);
    let headings: Vec<_> = all
        .iter()
        .filter(|n| role(n) == "heading")
        .map(|n| (name(n).to_owned(), level(n)))
        .collect();
    for section in ["Note", "Lektier", "Ændringshistorik"] {
        assert!(
            headings.contains(&(section.to_owned(), Some(3))),
            "{section}: {headings:?}"
        );
    }
}
