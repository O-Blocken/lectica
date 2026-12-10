//! The phone layout (`ui::phone`): only with `App::phone` on a phone-sized window, a working
//! tab bar and day strip, the agenda's content, and no cut text at phone size.

use super::view;
use crate::app::{self, App, Mode, View};
use crate::scenes;
use rune::{ElementInfo, Env, Runtime};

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
        ("tab/nav/changes", View::Changes),
        ("tab/nav/assignments", View::Assignments),
        ("tab/nav/absence", View::Absence),
        ("tab/settings", View::Settings),
        ("tab/nav/schedule", View::Schedule),
    ] {
        rt.click(key);
        settle(&mut rt);
        assert_eq!(rt.state.view, view, "{key}");
    }
    // Settings is a tab here, so the desktop's Back button is gone.
    rt.click("tab/settings");
    settle(&mut rt);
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
