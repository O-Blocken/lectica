//! The phone layout (`ui::phone`): only with `App::phone` on a phone-sized window, a working
//! tab bar and day strip, the agenda's content, and no cut text at phone size.

use super::view;
use crate::app::{self, App, Mode, View};
use crate::scenes;
use rune::{ElementInfo, Env, Haptic, Key, KeyEvent, Mods, Runtime, TouchPhase};

/// A Pixel 7 in portrait, in layout points.
const PHONE: (f32, f32) = (412.0, 915.0);
const DESKTOP: (f32, f32) = (1100.0, 720.0);

fn runtime(scene: fn(&mut App), size: (f32, f32)) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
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

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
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

#[test]
fn the_desktop_never_gets_the_phone_layout() {
    // Without the flag (every desktop build), even a phone-sized window keeps the sidebar.
    assert!(!App::fixed_demo().phone || cfg!(target_os = "android"));
    let rt = runtime(scenes::day, PHONE);
    assert!(has(&rt, "sidebar") && has(&rt, "grid"));
    assert!(!has(&rt, "tabbar") && !has(&rt, "agenda"));
}

#[test]
fn the_phone_layout_needs_a_phone_sized_window() {
    // The flag alone (Android on a tablet or a large window) keeps the regular layout.
    let rt = runtime(scenes::phone_day, DESKTOP);
    assert!(has(&rt, "sidebar") && !has(&rt, "tabbar"));
    // A phone in landscape is still a phone.
    let rt = runtime(scenes::phone_day, (PHONE.1, PHONE.0));
    assert!(has(&rt, "tabbar") && !has(&rt, "sidebar"));
}

#[test]
fn a_phone_gets_the_tab_bar_and_the_agenda() {
    let rt = runtime(scenes::phone_day, PHONE);
    assert!(has(&rt, "tabbar") && has(&rt, "agenda") && has(&rt, "agenda/days"));
    assert!(!has(&rt, "sidebar") && !has(&rt, "grid"));
    let bar = element(&rt, "tabbar").map(|e| e.rect);
    assert!(
        bar.is_some_and(|r| (r[1] + r[3] - PHONE.1).abs() < 1.0 && (r[2] - PHONE.0).abs() < 1.0),
        "the tab bar spans the foot of the screen: {bar:?}"
    );
}

#[test]
fn the_tabs_switch_views_and_reach_settings() {
    let mut rt = runtime(scenes::phone_day, PHONE);
    for (key, view) in [
        ("tab/nav/dashboard", View::Dashboard),
        ("tab/nav/assignments", View::Assignments),
        ("tab/nav/homework", View::Homework),
        ("tab/nav/schedule", View::Schedule),
    ] {
        rt.click(key);
        settle(&mut rt);
        assert_eq!(rt.state.view, view, "{key}");
    }
    // Settings is behind More here, and the desktop's Back button is gone.
    rt.click("tab/more");
    settle(&mut rt);
    rt.click("more/settings");
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Settings);
    assert!(!has(&rt, "settings/back"));
}

#[test]
fn the_day_strip_picks_a_day() {
    let mut rt = runtime(scenes::phone_day, PHONE);
    let monday = crate::timeline::week_days(rt.state.anchor)[0];
    rt.click(&format!("agenda/day/{monday}"));
    settle(&mut rt);
    assert_eq!(rt.state.anchor, monday);
    assert_eq!(rt.state.mode, Mode::Day);
}

#[test]
fn the_week_agenda_lists_every_lesson_once() {
    let rt = runtime(scenes::phone_week, PHONE);
    let days = crate::timeline::week_days(rt.state.anchor);
    let expected: Vec<String> = rt
        .state
        .view_snapshot()
        .lessons
        .iter()
        .filter(|l| days.contains(&l.time.date()))
        .map(|l| format!("lesson/{}", l.id.0))
        .collect();
    assert!(!expected.is_empty());
    let shown = rt.elements();
    for key in &expected {
        let count = shown
            .iter()
            .filter(|e| e.key.as_deref() == Some(key.as_str()))
            .count();
        assert_eq!(count, 1, "{key}");
    }
    for d in days {
        assert!(has(&rt, &format!("agenda-day/{d}")), "heading for {d}");
    }
}

#[test]
fn a_lesson_opens_a_full_width_detail_panel() {
    let mut rt = runtime(scenes::phone_day, PHONE);
    let first = rt
        .elements()
        .into_iter()
        .find_map(|e| e.key.filter(|k| k.starts_with("lesson/")));
    let Some(first) = first else {
        panic!("the demo day has lessons");
    };
    rt.click(&first);
    settle(&mut rt);
    let panel = element(&rt, "detail").map(|e| e.rect);
    assert!(
        panel.is_some_and(|r| r[0].abs() < 1.0 && (r[2] - PHONE.0).abs() < 1.0),
        "{panel:?}"
    );
}

#[test]
fn no_phone_scene_cuts_text() {
    for (name, scene) in scenes::ALL.iter().filter(|(n, _)| n.starts_with("phone-")) {
        let rt = runtime(*scene, PHONE);
        let elements = rt.elements();
        for e in &elements {
            // Subjects and long notes may end in an ellipsis by design; nothing else may.
            let allowed = e.path.contains("lesson/") || e.path.contains("assignment");
            assert!(
                !(e.text.is_some() && e.text_cut && !allowed),
                "{name}: text {:?} is cut off",
                e.text
            );
        }
        for card in elements
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lesson/")))
        {
            for t in elements
                .iter()
                .filter(|t| t.text.is_some() && t.path.starts_with(&card.path))
            {
                let (b, r) = (card.rect, t.rect);
                let inside = r[0] >= b[0] - 0.5
                    && r[0] + r[2] <= b[0] + b[2] + 0.5
                    && r[1] + r[3] <= b[1] + b[3] + 0.5;
                assert!(inside, "{name}: {:?} {r:?} escapes {b:?}", t.text);
            }
        }
    }
}

fn back(rt: &mut Runtime<App>) {
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(rt);
}

/// A one-finger swipe across the middle of the agenda, `dx` points sideways.
fn swipe(rt: &mut Runtime<App>, dx: f32) {
    let (x, y) = (PHONE.0 / 2.0, PHONE.1 / 2.0);
    rt.touch(1, TouchPhase::Started, x, y, 0.0);
    for i in 1..=8 {
        let f = i as f32 / 8.0;
        rt.touch(1, TouchPhase::Moved, x + dx * f, y, 0.02 * f64::from(i));
        rt.frame(1.0 / 60.0);
    }
    rt.touch(1, TouchPhase::Ended, x + dx, y, 0.2);
    settle(rt);
}

#[test]
fn back_returns_to_the_dashboard_before_leaving() {
    let mut rt = runtime(scenes::phone_changes, PHONE);
    assert_eq!(rt.state.view, View::Changes);
    back(&mut rt);
    assert_eq!(rt.state.view, View::Dashboard);
    // On the dashboard, the start view, Back is not consumed, so Android leaves the app.
    let consumed = rt.state.handle_key(&KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    assert!(!consumed);
}

#[test]
fn back_closes_the_lesson_panel_first() {
    let mut rt = runtime(scenes::phone_detail, PHONE);
    assert!(has(&rt, "detail"));
    back(&mut rt);
    assert!(!has(&rt, "detail"));
    assert_eq!(rt.state.view, View::Schedule);
}

#[test]
fn swiping_turns_the_day_and_ticks() {
    let mut rt = runtime(scenes::phone_day, PHONE);
    let day = rt.state.anchor;
    let _ = rt.take_haptics();
    swipe(&mut rt, -160.0);
    assert!(rt.state.anchor > day, "right to left goes forward");
    assert!(rt.take_haptics().contains(&Haptic::Selection));
    let next = rt.state.anchor;
    swipe(&mut rt, 160.0);
    assert!(rt.state.anchor < next, "left to right goes back");
    // A short nudge is not a swipe.
    let here = rt.state.anchor;
    swipe(&mut rt, -20.0);
    assert_eq!(rt.state.anchor, here);
}

#[test]
fn switching_tabs_ticks() {
    let mut rt = runtime(scenes::phone_day, PHONE);
    let _ = rt.take_haptics();
    rt.click("tab/nav/homework");
    settle(&mut rt);
    assert_eq!(rt.take_haptics(), vec![Haptic::Selection]);
    // Opening More ticks too.
    rt.click("tab/more");
    settle(&mut rt);
    assert_eq!(rt.take_haptics(), vec![Haptic::Selection]);
}

#[test]
fn the_desktop_keeps_escape_on_the_view() {
    // Without the phone flag, Escape on a view other than Settings is left to the window.
    let mut rt = runtime(scenes::day, DESKTOP);
    rt.click("nav/changes");
    settle(&mut rt);
    back(&mut rt);
    assert_eq!(rt.state.view, View::Changes);
}

/// Every interactive element under `root` is at least Android's 44 dp touch target.
fn assert_touch_targets(rt: &Runtime<App>, root: &str, what: &str) {
    let Some(base) = element(rt, root) else {
        panic!("{what}: no {root}");
    };
    let mut checked = 0;
    for e in rt.elements() {
        let interactive = e.key.as_deref().is_some_and(|k| {
            k.starts_with("picker/day/")
                || [
                    "picker/prev",
                    "picker/next",
                    "ms/close",
                    "ms/open",
                    "ms/copy",
                    "ms/cancel",
                    "ms/done",
                    "ms/retry",
                    "ms/dismiss",
                ]
                .contains(&k)
        });
        if interactive && e.path.starts_with(&base.path) && !e.exiting {
            checked += 1;
            assert!(
                e.rect[2] >= 44.0 && e.rect[3] >= 44.0,
                "{what}: {:?} is {}x{}, under 44",
                e.key,
                e.rect[2],
                e.rect[3]
            );
        }
    }
    assert!(checked > 0, "{what}: no touch targets found");
}

#[test]
fn the_calendar_is_a_full_width_bottom_sheet_with_large_targets() {
    for scene in [
        scenes::phone_picker,
        scenes::phone_picker_week,
        scenes::phone_picker_month_end,
    ] {
        let rt = runtime(scene, PHONE);
        let sheet = element(&rt, "picker").map(|e| e.rect);
        let Some([x, y, w, h]) = sheet else {
            panic!("the calendar is open");
        };
        assert!(
            x.abs() < 1.0 && (w - PHONE.0).abs() < 1.0,
            "full width: {sheet:?}"
        );
        assert!(
            (y + h - PHONE.1).abs() < 1.0,
            "docked to the bottom: {sheet:?}"
        );
        assert!(
            y > PHONE.1 * 0.3,
            "a sheet, not the whole screen: {sheet:?}"
        );
        assert!(has(&rt, "picker/scrim"));
        assert_touch_targets(&rt, "picker", "calendar");
    }
}

#[test]
fn the_desktop_calendar_stays_a_popover() {
    let rt = runtime(scenes::picker_day, DESKTOP);
    let panel = element(&rt, "picker").map(|e| e.rect);
    assert!(
        panel.is_some_and(|r| (r[2] - super::date_picker::PANEL_W).abs() < 1.0),
        "{panel:?}"
    );
    assert!(!has(&rt, "picker/scrim"));
    // Even a phone-sized window gets the popover without the phone flag.
    let rt = runtime(scenes::picker_day, PHONE);
    assert!(has(&rt, "picker") && !has(&rt, "picker/scrim"));
}

#[test]
fn back_and_the_backdrop_close_the_calendar() {
    let mut rt = runtime(scenes::phone_picker, PHONE);
    assert!(has(&rt, "picker"));
    back(&mut rt);
    assert!(!has(&rt, "picker") && !rt.state.picker.open);
    assert_eq!(rt.state.view, View::Schedule);

    let mut rt = runtime(scenes::phone_picker, PHONE);
    rt.click("picker/scrim");
    settle(&mut rt);
    assert!(!rt.state.picker.open);
}

#[test]
fn picking_a_day_in_the_phone_calendar_jumps_there() {
    let mut rt = runtime(scenes::phone_picker, PHONE);
    let target = crate::timeline::add_days(rt.state.anchor, 2);
    rt.click(&format!("picker/day/{target}"));
    settle(&mut rt);
    assert_eq!(rt.state.anchor, target);
    assert!(!rt.state.picker.open);
}

#[test]
fn the_microsoft_dialog_fills_the_phone_and_has_large_targets() {
    for (name, scene) in [
        ("starting", scenes::phone_microsoft_starting as fn(&mut App)),
        ("code", scenes::phone_microsoft_code),
        ("error", scenes::phone_microsoft_error),
        ("expired", scenes::phone_microsoft_error_expired),
        ("connected", scenes::phone_microsoft_connected),
    ] {
        let rt = runtime(scene, PHONE);
        let Some([x, y, w, h]) = element(&rt, "ms").map(|e| e.rect) else {
            panic!("{name}: the dialog is open");
        };
        assert!(
            x.abs() < 1.0
                && y.abs() < 1.0
                && (w - PHONE.0).abs() < 1.0
                && (h - PHONE.1).abs() < 1.0,
            "{name}: full screen, got {x} {y} {w} {h}"
        );
        assert_touch_targets(&rt, "ms", name);
        // Nothing sticks out sideways.
        for e in rt.elements() {
            if e.path.contains("ms") && !e.exiting && e.rect[2] > 0.0 {
                assert!(
                    e.rect[0] >= -0.5 && e.rect[0] + e.rect[2] <= PHONE.0 + 0.5,
                    "{name}: {:?} {:?} overflows",
                    e.key,
                    e.rect
                );
            }
        }
    }
}

#[test]
fn back_closes_the_microsoft_dialog_but_keeps_the_sign_in_running() {
    let mut rt = runtime(scenes::phone_microsoft_code, PHONE);
    assert!(has(&rt, "ms"));
    back(&mut rt);
    assert!(!has(&rt, "ms") && !rt.state.ms.open);
    assert!(
        matches!(
            rt.state.microsoft,
            app::MicrosoftStatus::AwaitingCode { .. }
        ),
        "closing the sheet keeps the pending code"
    );
}

#[test]
fn the_desktop_microsoft_sheet_stays_a_centred_card() {
    let rt = runtime(scenes::microsoft_code, DESKTOP);
    let card = element(&rt, "ms").map(|e| e.rect);
    assert!(
        card.is_some_and(|r| r[2] <= super::ms_connect::SHEET_W + 1.0 && r[0] > 100.0),
        "{card:?}"
    );
}
