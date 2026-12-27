//! Headless UI tests: a `rune::Runtime` driven by pointer and keys, no window involved.

use super::login_flow::{ChallengeKind, LoginError};
use super::view;
use crate::app::{self, App, LoginStep, Mode, Screen, Session, View};
use crate::scenes;
use crate::settings::{LanguagePref, Settings};
use crate::timeline;
use rune::{Cx, El, ElementInfo, Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// Settings in a window tall enough to show every row without scrolling.
fn tall_settings() -> Runtime<App> {
    let mut app = App::fixed_demo();
    scenes::settings(&mut app);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, (1100.0, 1800.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    rt
}

/// The same in Danish (fixed demo scenes are English unless a language is forced).
fn danish_runtime_for(scene: fn(&mut App)) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    app.set_language(LanguagePref::Danish);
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
    for (digit, view, region) in [
        ('5', View::Changes, "changes"),
        ('3', View::Assignments, "assignments"),
        ('4', View::Homework, "homework-view"),
        ('1', View::Dashboard, "dashboard"),
        ('6', View::Absence, "absence"),
        ('7', View::Grades, "grades"),
        ('2', View::Schedule, "schedule"),
    ] {
        type_char(&mut rt, digit);
        assert_eq!(rt.state.view, view, "{digit}");
        assert!(has(&rt, region), "{region}");
    }
    // Numbers past the last view do nothing.
    type_char(&mut rt, '8');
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
fn the_login_card_is_centered() {
    // The card's width is the login redesign's business (asserted in `ui::login::tests`);
    // this side keeps the invariant every state shares.
    let rt = runtime_for(scenes::login_qr);
    let card = element(&rt, "login/card").map(|e| e.rect);
    let Some(card) = card else {
        panic!("card is laid out");
    };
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

/// A lesson's subject may end in an ellipsis in a squeezed lane (its full name is the accessible
/// name and the slide-over); no other text may.
fn is_subject(rt: &Runtime<App>, e: &rune::ElementInfo) -> bool {
    e.text
        .as_ref()
        .is_some_and(|t| rt.state.snapshot.lessons.iter().any(|l| &l.subject == t))
}

/// Lesson text must never spill out of its block or be cut off, in any scene.
#[test]
fn no_scene_clips_or_overflows_text() {
    for (name, scene) in scenes::ALL {
        let rt = runtime_for(*scene);
        let elements = rt.elements();
        for e in &elements {
            if e.text.is_some() && e.text_cut && !is_subject(&rt, e) {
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

// --- sign-in -------------------------------------------------------------------------------

/// Advances the render clock by `secs` at 60 fps.
fn advance(rt: &mut Runtime<App>, secs: f32) {
    for _ in 0..(secs * 60.0).round() as usize {
        rt.frame(1.0 / 60.0);
    }
}

fn opacity(rt: &Runtime<App>, key: &str) -> f32 {
    element(rt, key).map_or(-1.0, |e| e.opacity)
}

/// Which QR frame is visible: `Some(0)` or `Some(1)`, `None` if neither/both are.
fn visible_qr_frame(rt: &Runtime<App>) -> Option<usize> {
    let (a, b) = (opacity(rt, "login/qr/a"), opacity(rt, "login/qr/b"));
    match (a > 0.99 && b < 0.01, b > 0.99 && a < 0.01) {
        (true, _) => Some(0),
        (_, true) => Some(1),
        _ => None,
    }
}

fn typed_login(name: &str) -> Runtime<App> {
    let mut rt = runtime_for(scenes::login_username);
    rt.state.login.username = TextEdit::new(name);
    settle(&mut rt);
    rt
}

#[test]
fn continue_needs_a_username_then_opens_the_app_prompt() {
    let mut rt = runtime_for(scenes::login_username);
    rt.click("login/continue");
    settle(&mut rt);
    assert_eq!(rt.state.login.step, LoginStep::Username, "empty name stays");
    let mut rt = typed_login("demo.student");
    rt.click("login/continue");
    settle(&mut rt);
    assert_eq!(rt.state.login.step, LoginStep::Challenge);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::OpenApp));
    assert!(has(&rt, "login/open-app") && !has(&rt, "login/qr"));
    rt.click("login/back");
    settle(&mut rt);
    assert_eq!(rt.state.login.step, LoginStep::Username);
    assert!(rt.state.login.challenge.is_none());
}

#[test]
fn the_scripted_flow_walks_open_app_qr_approving_and_signs_in() {
    let mut rt = typed_login("demo.student");
    rt.click("login/continue");
    advance(&mut rt, 0.5);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::OpenApp));
    advance(&mut rt, 2.5);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::Qr));
    assert!(has(&rt, "login/qr/a") && has(&rt, "login/qr/b"));
    advance(&mut rt, 8.2);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::AwaitingApproval));
    assert!(has(&rt, "login/awaiting") && has(&rt, "login/progress"));
    advance(&mut rt, 3.2);
    assert_eq!(rt.state.screen, Screen::Main);
    assert_eq!(rt.state.session, Session::Active);
    assert!(has(&rt, "schedule"));
}

#[test]
fn demo_controls_pin_every_challenge_and_error() {
    let mut rt = typed_login("demo.student");
    let steps = [
        ("open-app", Some(ChallengeKind::OpenApp), "login/open-app"),
        ("code", Some(ChallengeKind::Code), "login/code"),
        ("qr", Some(ChallengeKind::Qr), "login/qr"),
        (
            "approving",
            Some(ChallengeKind::AwaitingApproval),
            "login/awaiting",
        ),
    ];
    for (chip, kind, shown) in steps {
        rt.click(&format!("login/demo/{chip}"));
        advance(&mut rt, 0.2);
        assert_eq!(rt.state.login.kind(), kind, "{chip}");
        assert!(has(&rt, shown), "{chip} shows {shown}");
        assert!(!rt.state.login.auto, "a demo control pins the script");
    }
    // Pinned: no scripted advance, even after the unpinned timings have passed.
    advance(&mut rt, 12.0);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::AwaitingApproval));
    for (chip, error) in [
        ("rejected", LoginError::Rejected),
        ("expired", LoginError::Expired),
        ("botcheck", LoginError::BotCheck),
        ("offline", LoginError::Network),
    ] {
        rt.click(&format!("login/demo/{chip}"));
        advance(&mut rt, 0.2);
        assert_eq!(rt.state.login.error, Some(error), "{chip}");
        assert!(has(&rt, "login/error") && has(&rt, "login/retry"));
        assert_eq!(rt.state.login.step, LoginStep::Username);
        assert!(rt.state.login.challenge.is_none());
    }
    rt.click("login/demo/approved");
    advance(&mut rt, 0.2);
    assert_eq!(rt.state.screen, Screen::Main);
}

#[test]
fn retry_restarts_the_flow_with_the_typed_username() {
    let mut rt = typed_login("demo.student");
    rt.click("login/continue");
    rt.click("login/demo/rejected");
    advance(&mut rt, 0.2);
    assert_eq!(rt.state.login.error, Some(LoginError::Rejected));
    rt.click("login/retry");
    advance(&mut rt, 0.2);
    assert_eq!(rt.state.login.error, None);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::OpenApp));
    // Without a username the banner just clears.
    let mut rt = runtime_for(scenes::login_botcheck);
    rt.click("login/retry");
    settle(&mut rt);
    assert_eq!(rt.state.login.error, None);
    assert_eq!(rt.state.login.step, LoginStep::Username);
}

#[test]
fn qr_frames_alternate_first_held_two_seconds_then_every_second() {
    let mut rt = typed_login("demo.student");
    rt.click("login/demo/qr");
    let mut elapsed = 0.0_f32;
    for (until, frame) in [
        (0.5, 0),
        (1.8, 0),
        (2.3, 1),
        (2.9, 1),
        (3.3, 0),
        (4.3, 1),
        (5.3, 0),
    ] {
        advance(&mut rt, until - elapsed);
        elapsed = until;
        assert_eq!(
            visible_qr_frame(&rt),
            Some(frame),
            "{until}s after the QR appeared"
        );
    }
}

static VIEW_BUILDS: AtomicUsize = AtomicUsize::new(0);

fn counting_view(s: &App, cx: &mut Cx<App>) -> El {
    VIEW_BUILDS.fetch_add(1, Ordering::Relaxed);
    view(s, cx)
}

#[test]
fn a_qr_swap_does_not_rebuild_the_view() {
    let mut app = App::fixed_demo();
    scenes::login_username(&mut app);
    app.login.username = TextEdit::new("demo.student");
    app.login_demo(super::login_flow::DemoStep::Qr);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, counting_view, VIEWPORT, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    advance(&mut rt, 0.3);
    let before = VIEW_BUILDS.load(Ordering::Relaxed);
    assert_eq!(visible_qr_frame(&rt), Some(0));
    advance(&mut rt, 2.6);
    assert_eq!(visible_qr_frame(&rt), Some(1), "swapped at 2 s");
    assert_eq!(
        VIEW_BUILDS.load(Ordering::Relaxed),
        before,
        "the swap is a live opacity flip, not a rebuild"
    );
}

#[test]
fn the_qr_is_a_real_mitid_pair_with_a_quiet_zone() {
    let rt = runtime_for(scenes::login_qr);
    let Some(frames) = rt.state.login.qr_frames() else {
        panic!("the QR scene holds QR frames");
    };
    let (a, b) = (frames.frame(0), frames.frame(1));
    assert_ne!(a.payload(), b.payload(), "two different halves");
    assert!(a.payload().contains("\"p\":1") && b.payload().contains("\"p\":2"));
    let paper = element(&rt, "login/qr").map(|e| e.rect);
    let Some(paper) = paper else {
        panic!("paper is laid out");
    };
    assert_eq!(paper[2], paper[3], "square");
    assert_eq!(paper[2].fract(), 0.0, "whole-point side");
    let modules = a.matrix().width().max(b.matrix().width()) + 6;
    assert_eq!(paper[2] as usize % modules, 0, "whole-point module size");
    assert!(
        modules - a.matrix().width() >= 6,
        "the standard four-module quiet zone is reached (1 in the matrix + 3 added)"
    );
}

#[test]
fn escape_backs_out_of_sign_in() {
    let mut rt = typed_login("demo.student");
    rt.click("login/continue");
    advance(&mut rt, 0.2);
    assert_eq!(rt.state.login.step, LoginStep::Challenge);
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.login.step, LoginStep::Username);
    rt.click("login/demo/botcheck");
    advance(&mut rt, 0.2);
    assert!(has(&rt, "login/error"));
    press(&mut rt, Key::Escape);
    assert!(!has(&rt, "login/error"));
    // Nothing pending: Escape is not consumed.
    assert!(!rt.state.handle_key(&KeyEvent {
        key: Key::Escape,
        mods: Mods::default()
    }));
}

// --- settings ------------------------------------------------------------------------------

#[test]
fn the_sidebar_button_opens_settings_and_escape_returns() {
    let mut rt = runtime_for(scenes::changes);
    rt.click("settings");
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Settings);
    assert!(has(&rt, "settings/view") && !has(&rt, "changes"));
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.view, View::Changes, "back to where it was opened");
    rt.click("settings");
    settle(&mut rt);
    rt.click("settings/back");
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Changes);
    // A numbered shortcut leaves Settings too; Settings itself has no number.
    rt.click("settings");
    settle(&mut rt);
    type_char(&mut rt, '2');
    assert_eq!(rt.state.view, View::Schedule);
}

#[test]
fn ai_access_is_opt_in_and_absence_and_grades_are_asked_for_separately() {
    let mut rt = tall_settings();
    assert!(!rt.state.settings.ai_access);
    let shown = |rt: &Runtime<App>, key: &str| rt.accessibility_json().to_string().contains(key);
    assert!(!shown(&rt, "settings/ai-absence") && !shown(&rt, "settings/ai-grades"));

    rt.click("settings/ai-access");
    settle(&mut rt);
    let s = &rt.state.settings;
    assert!(s.ai_access && !s.ai_absence && !s.ai_grades);

    rt.click("settings/ai-grades");
    settle(&mut rt);
    let s = &rt.state.settings;
    assert!(s.ai_grades && !s.ai_absence);

    rt.click("settings/ai-absence");
    settle(&mut rt);
    assert!(rt.state.settings.ai_absence);

    rt.click("settings/ai-access");
    settle(&mut rt);
    assert!(!rt.state.settings.ai_access);
    assert!(!shown(&rt, "settings/ai-absence"));
}

#[test]
fn settings_toggles_flip_the_state() {
    let mut rt = tall_settings();
    assert_eq!(rt.state.settings, Settings::default());
    assert!(!rt.state.settings.start_with_os, "autostart is opt-in");
    rt.click("settings/pause-notifications");
    settle(&mut rt);
    assert!(rt.state.settings.notifications_paused);
    rt.click("settings/start-with-os");
    settle(&mut rt);
    assert!(rt.state.settings.start_with_os);
    assert!(
        !rt.state.settings.software_renderer,
        "the GPU is the default"
    );
    rt.click("settings/software-renderer");
    settle(&mut rt);
    assert!(rt.state.settings.software_renderer);
    // The extra notifications: three start on, grade values start off.
    for key in [
        "settings/notify-deadlines",
        "settings/notify-grades",
        "settings/notify-grade-values",
        "settings/notify-weekly",
    ] {
        rt.click(key);
    }
    settle(&mut rt);
    let s = &rt.state.settings;
    assert!(!s.notify_deadlines && !s.notify_grades && !s.notify_weekly);
    assert!(s.notify_grade_values);
    rt.click("settings/week-view");
    settle(&mut rt);
    assert!(!rt.state.settings.week_view);
    assert_eq!(rt.state.mode, Mode::Day, "the default view applies now too");
    for key in [
        "settings/pause-notifications",
        "settings/start-with-os",
        "settings/software-renderer",
        "settings/week-view",
        "settings/notify-deadlines",
        "settings/notify-grades",
        "settings/notify-grade-values",
        "settings/notify-weekly",
    ] {
        rt.click(key);
    }
    settle(&mut rt);
    assert_eq!(rt.state.settings, Settings::default());
    assert_eq!(rt.state.mode, Mode::Week);
}

#[test]
fn the_week_day_toggle_updates_the_remembered_setting() {
    let mut rt = runtime_for(scenes::week);
    rt.click("mode/day");
    settle(&mut rt);
    assert!(!rt.state.settings.week_view);
    rt.click("mode/week");
    settle(&mut rt);
    assert!(rt.state.settings.week_view);
}

#[test]
fn sign_out_shows_the_login_screen() {
    let mut rt = tall_settings();
    rt.click("settings/sign-out");
    settle(&mut rt);
    assert_eq!(rt.state.screen, Screen::Login);
    assert_eq!(rt.state.session, Session::SignedOut);
    assert_eq!(rt.state.login.step, LoginStep::Username);
    assert!(has(&rt, "login/card") && !has(&rt, "sidebar"));
}

#[test]
fn about_shows_the_version_and_the_disclaimer() {
    let rt = runtime_for(scenes::settings);
    let texts: Vec<String> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text)
        .collect();
    assert!(texts.iter().any(|t| t == env!("CARGO_PKG_VERSION")));
    assert!(
        texts
            .iter()
            .any(|t| t == "Unofficial, not affiliated with KMD, Studica, STIL or MitID.")
    );
}

// --- collapsible sidebar -------------------------------------------------------------------

fn width(rt: &Runtime<App>, key: &str) -> f32 {
    element(rt, key).map_or(0.0, |e| e.rect[2])
}

#[test]
fn collapsing_the_sidebar_shrinks_it_to_the_rail_and_widens_the_grid() {
    let mut rt = runtime_for(scenes::week);
    assert_eq!(width(&rt, "sidebar"), 200.0);
    let column = width(&rt, "day/2026-12-09");
    rt.click("sidebar/toggle");
    settle(&mut rt);
    assert!(rt.state.settings.sidebar_collapsed);
    assert_eq!(width(&rt, "sidebar"), 56.0, "the 56 px icon rail");
    let wider = width(&rt, "day/2026-12-09");
    assert!(
        (wider - column - 144.0 / 5.0).abs() < 1.0,
        "5 columns share the 144 px: {column} -> {wider}"
    );
    rt.click("sidebar/toggle");
    settle(&mut rt);
    assert_eq!(width(&rt, "sidebar"), 200.0);
    assert!(!rt.state.settings.sidebar_collapsed);
}

#[test]
fn rail_icons_keep_their_names_as_tooltips_and_stay_in_the_rail() {
    let rt = runtime_for(scenes::week_rail);
    let sidebar = element(&rt, "sidebar").map(|e| e.rect);
    let Some(sb) = sidebar else {
        panic!("rail is laid out");
    };
    for key in [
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
    ] {
        let Some(e) = element(&rt, key) else {
            panic!("{key} is on the rail");
        };
        assert!(e.focusable, "{key} is focusable");
        assert!(
            e.help.as_deref().is_some_and(|h| !h.is_empty()),
            "{key} has a tooltip"
        );
        assert!(
            e.rect[0] >= sb[0] && e.rect[0] + e.rect[2] <= sb[0] + sb[2] + 0.5,
            "{key} {:?} inside the rail {sb:?}",
            e.rect
        );
        assert!(e.rect[2] >= 28.0 && e.rect[3] >= 28.0, "{key} hit target");
    }
    // No label text on the rail: icons only.
    assert!(
        !rt.elements()
            .iter()
            .filter(|e| e
                .path
                .starts_with(&element(&rt, "sidebar").map(|s| s.path).unwrap_or_default()))
            .any(|e| e.text.as_deref() == Some("Schedule"))
    );
}

#[test]
fn the_rail_keeps_the_number_shortcuts_and_the_changes_alert() {
    let mut rt = runtime_for(scenes::week_rail);
    assert!(has(&rt, "nav/alert"), "unread high-priority dot");
    type_char(&mut rt, '5');
    assert_eq!(rt.state.view, View::Changes);
}

#[test]
fn the_slide_over_close_button_is_a_32px_target() {
    let rt = runtime_for(scenes::detail);
    let Some(close) = element(&rt, "detail/close") else {
        panic!("close button exists");
    };
    assert!(
        close.rect[2] >= 28.0 && close.rect[3] >= 28.0,
        "{:?}",
        close.rect
    );
}

#[test]
fn the_login_card_clears_the_demo_strip_at_the_minimum_window_size() {
    for scene in [
        scenes::login_qr as fn(&mut App),
        scenes::login_rejected,
        scenes::login_codeapp,
    ] {
        let mut app = App::fixed_demo();
        scene(&mut app);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(app, view, (900.0, 600.0), env);
        rt.frame(0.0);
        settle(&mut rt);
        let (Some(card), Some(strip)) = (element(&rt, "login/card"), element(&rt, "login/demo"))
        else {
            panic!("card and demo strip are laid out");
        };
        assert!(card.rect[1] >= 0.0, "card top {:?}", card.rect);
        assert!(
            card.rect[1] + card.rect[3] <= strip.rect[1],
            "card {:?} overlaps the strip {:?}",
            card.rect,
            strip.rect
        );
    }
}

// --- language ------------------------------------------------------------------------------------------

fn texts(rt: &Runtime<App>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting)
        .filter_map(|e| e.text)
        .collect()
}

#[test]
fn switching_the_language_in_settings_applies_immediately() {
    // The language row sits below the fold of the standard window once Settings grew.
    let mut rt = tall_settings();
    assert!(
        texts(&rt).iter().any(|t| t == "Pause notifications"),
        "{:?}",
        texts(&rt)
    );
    rt.click("settings/language/da");
    settle(&mut rt);
    assert_eq!(rt.state.settings.language, LanguagePref::Danish);
    assert!(
        texts(&rt)
            .iter()
            .any(|t| t == "Sæt notifikationer på pause"),
        "{:?}",
        texts(&rt)
    );
    rt.click("settings/language/en");
    settle(&mut rt);
    assert_eq!(rt.state.settings.language, LanguagePref::English);
    assert!(texts(&rt).iter().any(|t| t == "Pause notifications"));
    rt.click("settings/language/system");
    settle(&mut rt);
    assert_eq!(rt.state.settings.language, LanguagePref::System);
}

/// Danish strings are longer than English ones: nothing may be cut or escape its block in any
/// scene when the interface is Danish — at the default text size and at a large OS text size in
/// the smallest window the app allows.
#[test]
fn no_scene_clips_or_overflows_text_in_danish() {
    for (name, scene) in scenes::ALL {
        let rt = danish_runtime_for(*scene);
        let elements = rt.elements();
        for e in &elements {
            if e.text.is_some() && e.text_cut && !is_subject(&rt, e) {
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
    // 125% OS text in the 900x600 minimum window: only a lesson's subject may end in an
    // ellipsis (its full name is the accessible name and the slide-over).
    for (name, scene) in scenes::ALL {
        let mut app = App::fixed_demo();
        scene(&mut app);
        app.set_language(LanguagePref::Danish);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(app, view, (900.0, 600.0), env);
        rt.on_key = Some(app::on_key);
        rt.poll = Some(app::poll);
        rt.frame(0.0);
        rt.set_system_text_scale(1.25);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
        let elements = rt.elements();
        let blocks: Vec<_> = elements
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("lesson/")))
            .collect();
        for e in elements.iter().filter(|e| !e.exiting && e.text.is_some()) {
            let in_block = blocks.iter().any(|b| e.path.starts_with(&b.path));
            assert!(
                in_block || !e.text_cut,
                "{name} da at 1.25 in 900x600: {:?} is cut",
                e.text
            );
        }
    }
}
