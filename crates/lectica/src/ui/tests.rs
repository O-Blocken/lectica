//! Headless UI tests: a `rune::Runtime` driven by pointer and keys, no window involved.

use super::view;
use crate::app::{self, App, LoginStep, Mode, Screen, View};
use crate::scenes;
use crate::timeline;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

const VIEWPORT: (f32, f32) = (1100.0, 720.0);

fn runtime_for(scene: fn(&mut App)) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, VIEWPORT, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    rt
}

/// A few frames at 60 fps: input is routed on one, the view commits and motion settles on the
/// next ones.
fn settle(rt: &mut Runtime<App>) {
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
}

fn press(rt: &mut Runtime<App>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn type_char(rt: &mut Runtime<App>, c: char) {
    press(rt, Key::Text(c.to_string()));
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
fn number_keys_switch_views() {
    let mut rt = runtime_for(scenes::week);
    assert!(has(&rt, "schedule"));
    type_char(&mut rt, '4');
    assert_eq!(rt.state.view, View::Changes);
    assert!(has(&rt, "changes") && !has(&rt, "schedule"));
    type_char(&mut rt, '3');
    assert_eq!(rt.state.view, View::Assignments);
    assert!(has(&rt, "assignments"));
    type_char(&mut rt, '2');
    assert_eq!(rt.state.view, View::Schedule);
    assert!(has(&rt, "schedule"));
    // 1 and 5 are reserved for the v1.1 Space and Absence views.
    type_char(&mut rt, '5');
    assert_eq!(rt.state.view, View::Schedule);
}

#[test]
fn clicking_the_sidebar_switches_views() {
    let mut rt = runtime_for(scenes::week);
    rt.click("nav/changes");
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Changes);
    let active = element(&rt, "nav/changes").is_some_and(|e| e.focusable);
    assert!(active, "nav rows are focusable");
}

#[test]
fn arrows_page_through_weeks_and_t_returns() {
    let mut rt = runtime_for(scenes::week);
    assert!(has(&rt, "day/2026-12-09"));
    press(&mut rt, Key::Right);
    assert!(has(&rt, "day/2026-12-16") && !has(&rt, "day/2026-12-09"));
    assert_eq!(timeline::iso_week(rt.state.anchor), 51);
    press(&mut rt, Key::Left);
    press(&mut rt, Key::Left);
    assert!(has(&rt, "day/2026-12-02"));
    type_char(&mut rt, 't');
    assert!(has(&rt, "day/2026-12-09"));
    rt.click("period/next");
    settle(&mut rt);
    assert!(has(&rt, "day/2026-12-16"));
}

#[test]
fn week_day_toggle_follows_the_mode_and_steps_by_day() {
    let mut rt = runtime_for(scenes::week);
    rt.click("mode/day");
    settle(&mut rt);
    assert_eq!(rt.state.mode, Mode::Day);
    assert!(has(&rt, "day/2026-12-09") && !has(&rt, "day/2026-12-08"));
    press(&mut rt, Key::Right);
    assert!(has(&rt, "day/2026-12-10"));
    rt.click("mode/week");
    settle(&mut rt);
    assert!(has(&rt, "day/2026-12-07") && has(&rt, "day/2026-12-11"));
}

#[test]
fn slide_over_opens_from_a_lesson_and_escape_closes_it() {
    let mut rt = runtime_for(scenes::week);
    assert!(!has(&rt, "detail"));
    rt.click("lesson/demo-2-2");
    settle(&mut rt);
    assert!(has(&rt, "detail"), "clicking a lesson opens the panel");
    assert!(has(&rt, "detail/history/0") && has(&rt, "detail/history/1"));
    press(&mut rt, Key::Escape);
    assert!(rt.state.selected.is_none());
    assert!(!has(&rt, "detail"));
}

#[test]
fn slide_over_closes_with_its_button() {
    let mut rt = runtime_for(scenes::detail);
    assert!(has(&rt, "detail"));
    rt.click("detail/close");
    settle(&mut rt);
    assert!(!has(&rt, "detail"));
}

#[test]
fn the_now_line_does_not_swallow_lesson_clicks() {
    let mut rt = runtime_for(scenes::week);
    let now = element(&rt, "now/2026-12-09").map(|e| e.rect);
    let block = element(&rt, "lesson/demo-2-1").map(|e| e.rect);
    let (Some(now), Some(block)) = (now, block) else {
        panic!("now line and current lesson are laid out");
    };
    let (x, y) = (block[0] + block[2] / 2.0, now[1] + now[3] / 2.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(
        rt.state.selected.as_ref().map(|id| id.0.as_str()),
        Some("demo-2-1")
    );
}

#[test]
fn sync_key_and_button_stamp_the_status() {
    let mut rt = runtime_for(scenes::week);
    rt.state.last_sync = None;
    type_char(&mut rt, 'r');
    assert_eq!(rt.state.last_sync, Some(rt.state.now));
    rt.state.last_sync = None;
    rt.click("sync/refresh");
    settle(&mut rt);
    assert_eq!(rt.state.last_sync, Some(rt.state.now));
}

#[test]
fn login_flow_steps_from_username_to_qr() {
    let mut rt = runtime_for(scenes::login_username);
    assert_eq!(rt.state.screen, Screen::Login);
    assert!(has(&rt, "login/username") && !has(&rt, "login/qr"));
    rt.click("login/continue");
    settle(&mut rt);
    assert_eq!(rt.state.login.step, LoginStep::Qr);
    assert!(has(&rt, "login/qr"));
    rt.click("login/back");
    settle(&mut rt);
    assert_eq!(rt.state.login.step, LoginStep::Username);
}

#[test]
fn the_login_card_is_380_wide_and_centered() {
    let rt = runtime_for(scenes::login_qr);
    let card = element(&rt, "login/card").map(|e| e.rect);
    let Some(card) = card else {
        panic!("card is laid out");
    };
    assert_eq!(card[2].round(), 380.0);
    let centre = card[0] + card[2] / 2.0;
    assert!((centre - VIEWPORT.0 / 2.0).abs() < 1.0, "centred: {centre}");
}

#[test]
fn bot_check_banner_shows_only_in_its_scene() {
    let rt = runtime_for(scenes::login_botcheck);
    assert!(has(&rt, "login/error"));
    let rt = runtime_for(scenes::login_username);
    assert!(!has(&rt, "login/error"));
}

#[test]
fn the_shell_matches_the_spec_metrics() {
    let rt = runtime_for(scenes::week);
    let sidebar = element(&rt, "sidebar").map(|e| e.rect);
    let topbar = element(&rt, "topbar").map(|e| e.rect);
    let (Some(sidebar), Some(topbar)) = (sidebar, topbar) else {
        panic!("shell is laid out");
    };
    assert_eq!(sidebar[2], 200.0, "sidebar is 200 px wide");
    assert_eq!(topbar[3], 48.0, "top bar is 48 px tall");
}

#[test]
fn the_grid_has_five_columns_and_an_hour_marker_per_hour() {
    let rt = runtime_for(scenes::week);
    let columns = rt
        .elements()
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("day/")))
        .count();
    assert_eq!(columns, 5);
    let labels = rt
        .elements()
        .iter()
        .filter(|e| {
            e.text
                .as_deref()
                .is_some_and(|t| t.len() == 5 && t.ends_with(":00"))
        })
        .count();
    assert_eq!(labels, 9, "08:00 through 16:00");
}

/// Lesson text must never spill out of its block or be cut off, in any scene.
#[test]
fn no_scene_clips_or_overflows_text() {
    for (name, scene) in scenes::ALL {
        let rt = runtime_for(*scene);
        let elements = rt.elements();
        for e in &elements {
            if e.text.is_some() && e.text_cut {
                panic!("{name}: text {:?} is cut off", e.text);
            }
        }
        for block in elements
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lesson/")))
        {
            for t in elements
                .iter()
                .filter(|t| t.text.is_some() && t.path.starts_with(&block.path))
            {
                let (b, r) = (block.rect, t.rect);
                let inside = r[0] >= b[0] - 0.5
                    && r[1] >= b[1] - 0.5
                    && r[0] + r[2] <= b[0] + b[2] + 0.5
                    && r[1] + r[3] <= b[1] + b[3] + 0.5;
                assert!(inside, "{name}: {:?} {r:?} escapes {b:?}", t.text);
            }
        }
    }
}

#[test]
fn lesson_blocks_never_overlap_in_the_demo_week() {
    let rt = runtime_for(scenes::week);
    let blocks: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lesson/")))
        .collect();
    assert_eq!(blocks.len(), rt.state.snapshot.lessons.len());
    for (i, a) in blocks.iter().enumerate() {
        for b in &blocks[i + 1..] {
            let ox = (a.rect[0] + a.rect[2]).min(b.rect[0] + b.rect[2]) - a.rect[0].max(b.rect[0]);
            let oy = (a.rect[1] + a.rect[3]).min(b.rect[1] + b.rect[3]) - a.rect[1].max(b.rect[1]);
            assert!(!(ox > 1.0 && oy > 1.0), "{:?} overlaps {:?}", a.key, b.key);
        }
    }
}

#[test]
fn interactive_elements_are_labelled_for_assistive_tech() {
    for (name, scene) in scenes::ALL {
        let rt = runtime_for(*scene);
        for e in rt.elements().iter().filter(|e| e.focusable) {
            let named = e.label.as_deref().is_some_and(|l| !l.is_empty())
                || e.text.as_deref().is_some_and(|t| !t.is_empty());
            assert!(
                named,
                "{name}: focusable {:?} has no accessible name",
                e.key
            );
        }
    }
}
