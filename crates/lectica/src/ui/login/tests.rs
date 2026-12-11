//! Sign-in tests: every state's layout at several sizes and scales, the keyboard (Enter on the
//! field and on the buttons, focus placement, Tab order), names and roles, the QR on whole device
//! pixels, reduced motion, and the demo strip staying in demo mode.

use super::parts::{Metrics, field_border, placeholder_alpha};
use super::strings;
use crate::app::{self, App, LoginStep, Screen};
use crate::scenes;
use crate::ui::login_flow::{ChallengeKind, DemoStep, LoginError, SizeClass};
use crate::ui::theme::{Theme, contrast};
use crate::ui::view;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use serde_json::Value;

const VIEWPORT: (f32, f32) = (1100.0, 720.0);
/// The window's minimum size (see `main.rs`).
const MINIMUM: (f32, f32) = (900.0, 600.0);

fn rt_with(scene: fn(&mut App), size: (f32, f32), scale: f32) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    let env = Env {
        system_dark: true,
        scale,
    };
    let mut rt = Runtime::new(app, view, size, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn rt_for(scene: fn(&mut App)) -> Runtime<App> {
    rt_with(scene, VIEWPORT, 1.0)
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
    }
}

fn advance(rt: &mut Runtime<App>, secs: f32) {
    for _ in 0..(secs * 60.0).round() as usize {
        rt.frame(1.0 / 60.0);
    }
}

fn press_with(rt: &mut Runtime<App>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}

fn press(rt: &mut Runtime<App>, key: Key) {
    press_with(rt, key, Mods::default());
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

fn focused_key(rt: &Runtime<App>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused && !e.exiting)
        .and_then(|e| e.key)
}

/// Keys of the controls Tab visits, `n` presses from where focus is now.
fn tab_order(rt: &mut Runtime<App>, n: usize) -> Vec<String> {
    (0..n)
        .map(|_| {
            press(rt, Key::Tab);
            focused_key(rt).unwrap_or_default()
        })
        .collect()
}

fn login_scenes() -> impl Iterator<Item = &'static (&'static str, fn(&mut App))> {
    scenes::ALL
        .iter()
        .filter(|(name, _)| name.starts_with("login"))
}

fn flatten<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(node);
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            flatten(child, out);
        }
    }
}

fn a11y_nodes(tree: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    flatten(tree, &mut out);
    out
}

fn text_of<'a>(node: &'a Value, field: &str) -> &'a str {
    node.get(field).and_then(Value::as_str).unwrap_or_default()
}

// --- layout ------------------------------------------------------------------------------

#[test]
fn every_login_state_fits_without_cut_text_at_each_size_and_scale() {
    let configs = [
        (VIEWPORT, 1.0),
        (VIEWPORT, 1.25),
        ((2048.0, 1152.0), 1.25),
        (MINIMUM, 1.5),
    ];
    for (name, scene) in login_scenes() {
        for (size, scale) in configs {
            let rt = rt_with(*scene, size, scale);
            let at = format!("{name} {size:?} @{scale}");
            let elements = rt.elements();
            let Some(card) = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("login/card"))
            else {
                panic!("{at}: no card");
            };
            let [x, y, w, h] = card.rect;
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= size.0 + 0.5 && y + h <= size.1 + 0.5,
                "{at}: card {:?} leaves the window",
                card.rect
            );
            if let Some(strip) = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("login/demo"))
            {
                assert!(
                    y + h <= strip.rect[1] + 0.5,
                    "{at}: card overlaps the demo strip"
                );
            }
            for e in elements.iter().filter(|e| !e.exiting) {
                if e.text.is_some() {
                    assert!(!e.text_cut, "{at}: {:?} is cut", e.text);
                    assert!(e.rect[2] > 0.0, "{at}: {:?} has no width", e.text);
                }
                if e.focusable {
                    assert!(
                        e.rect[2] >= 24.0 && e.rect[3] >= 24.0,
                        "{at}: {:?} is a {:?} target",
                        e.key,
                        e.rect
                    );
                    let named = e.label.as_deref().is_some_and(|l| !l.is_empty())
                        || e.text.as_deref().is_some_and(|t| !t.is_empty());
                    assert!(named, "{at}: focusable {:?} has no name", e.key);
                }
            }
        }
    }
}

#[test]
fn the_card_is_centered_and_only_the_qr_state_is_wide() {
    let m = Metrics::of(SizeClass::Regular);
    for (scene, width) in [
        (scenes::login_real_username as fn(&mut App), m.card_w),
        (scenes::login_real_openapp, m.card_w),
        (scenes::login_real_rejected, m.card_w),
        (scenes::login_real_qr, m.wide_w),
    ] {
        let rt = rt_for(scene);
        let Some(card) = element(&rt, "login/card") else {
            panic!("card is laid out");
        };
        assert_eq!(card.rect[2].round(), width);
        let centre = card.rect[0] + card.rect[2] / 2.0;
        assert!((centre - VIEWPORT.0 / 2.0).abs() < 1.0, "centred: {centre}");
    }
}

#[test]
fn a_big_window_gets_a_bigger_card_and_code() {
    let (regular, large) = (
        Metrics::of(SizeClass::Regular),
        Metrics::of(SizeClass::Large),
    );
    for (scene, small, big) in [
        (
            scenes::login_real_username as fn(&mut App),
            regular.card_w,
            large.card_w,
        ),
        (scenes::login_real_qr, regular.wide_w, large.wide_w),
    ] {
        let rt = rt_with(scene, (2048.0, 1152.0), 1.25);
        assert_eq!(rt.state.login.size, SizeClass::Large);
        let width = element(&rt, "login/card").map(|e| e.rect[2].round());
        assert_eq!(width, Some(big));
        let rt = rt_with(scene, VIEWPORT, 1.25);
        assert_eq!(rt.state.login.size, SizeClass::Regular);
        let width = element(&rt, "login/card").map(|e| e.rect[2].round());
        assert_eq!(width, Some(small));
    }
    // The class follows a live resize, both ways.
    let mut rt = rt_for(scenes::login_real_username);
    rt.set_viewport((2048.0, 1152.0), 1.0);
    settle(&mut rt);
    assert_eq!(rt.state.login.size, SizeClass::Large);
    rt.set_viewport(VIEWPORT, 1.0);
    settle(&mut rt);
    assert_eq!(rt.state.login.size, SizeClass::Regular);
    rt.set_viewport(MINIMUM, 1.0);
    settle(&mut rt);
    assert_eq!(rt.state.login.size, SizeClass::Compact);
}

#[test]
fn the_username_field_reads_as_an_input() {
    for t in [Theme::dark(), Theme::light()] {
        let mode = t.mode;
        let r = contrast(field_border(&t), t.bg_surface);
        assert!(r >= 3.0, "{mode:?} field border against the card: {r:.2}:1");
        let r = contrast(field_border(&t), t.bg_base);
        assert!(
            r >= 3.0,
            "{mode:?} field border against its own fill: {r:.2}:1"
        );
        // The placeholder is text: 4.5:1 on the field's fill once its alpha is applied.
        let shown = t.bg_base.mix(t.text_secondary, placeholder_alpha(&t));
        let r = contrast(shown, t.bg_base);
        assert!(r >= 4.5, "{mode:?} placeholder against the field: {r:.2}:1");
    }
    // And it is as tall as the button under it, so the pair looks like one unit.
    let rt = rt_for(scenes::login_real_username);
    let height = |key| element(&rt, key).map(|e| e.rect[3]);
    assert_eq!(height("login/username"), height("login/continue"));
}

#[test]
fn the_white_qr_tile_has_an_edge_on_the_white_light_card() {
    let t = Theme::light();
    let rt = rt_for(scenes::login_qr_light);
    let tile = element(&rt, "login/qr").map(|e| e.rect);
    let edge = element(&rt, "login/qr/edge");
    assert_eq!(
        edge.as_ref().and_then(|e| e.border_color),
        Some(t.border_subtle),
        "light: hairline around the tile"
    );
    assert_eq!(
        edge.map(|e| e.rect),
        tile,
        "the hairline sits on the tile's own edge, above the code"
    );
    // On the dark card the tile needs no edge: the overlay draws nothing.
    let dark =
        element(&rt_for(scenes::login_real_qr), "login/qr/edge").and_then(|e| e.border_color);
    assert!(
        dark.is_none_or(|c| c == rune::Color::TRANSPARENT),
        "dark: {dark:?}"
    );
}

#[test]
fn the_reassurance_icon_shares_its_text_s_centre_line() {
    let rt = rt_for(scenes::login_real_username);
    let elements = rt.elements();
    let Some(note) = elements
        .iter()
        .find(|e| e.text.as_deref() == Some(strings::never_asks_password().as_str()))
    else {
        panic!("the note is on screen");
    };
    let centre = |r: [f32; 4]| r[1] + r[3] / 2.0;
    // The glyph canvas sits beside the text inside the same row.
    let glyph = elements
        .iter()
        .filter(|e| e.key.is_none() && e.text.is_none() && e.rect[2] > 8.0 && e.rect[2] <= 24.0)
        .find(|e| {
            (e.rect[0] + e.rect[2]) <= note.rect[0]
                && note.rect[0] - (e.rect[0] + e.rect[2]) < 12.0
                && (centre(e.rect) - centre(note.rect)).abs() < 3.0
        });
    assert!(
        glyph.is_some(),
        "no glyph centred on the note text at y {:.1}",
        centre(note.rect)
    );
}

#[test]
fn the_qr_tile_sits_on_whole_device_pixels_at_every_scale() {
    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        let rt = rt_with(scenes::login_real_qr, VIEWPORT, scale);
        assert!(
            (rt.state.login.scale - scale).abs() < 1e-3,
            "poll hands over the scale"
        );
        let Some(frames) = rt.state.login.qr_frames() else {
            panic!("QR frames");
        };
        let (a, b) = (frames.frame(0), frames.frame(1));
        let modules = super::qr::tile_modules(a, b);
        let Some(paper) = element(&rt, "login/qr") else {
            panic!("paper");
        };
        let side_px = paper.rect[2] * scale;
        let per_module = side_px / modules as f32;
        assert!(
            (per_module - per_module.round()).abs() < 1e-3 && per_module >= 3.0,
            "{scale}x: {per_module} device px per module"
        );
        assert_eq!(paper.rect[2], paper.rect[3], "square");
    }
}

#[test]
fn a_scale_change_refits_the_tile() {
    let mut rt = rt_with(scenes::login_real_qr, VIEWPORT, 1.0);
    let before = element(&rt, "login/qr").map(|e| e.rect[2]);
    rt.set_viewport(VIEWPORT, 1.25);
    settle(&mut rt);
    let after = element(&rt, "login/qr").map(|e| e.rect[2]);
    assert!((rt.state.login.scale - 1.25).abs() < 1e-3);
    assert_ne!(before, after, "the tile is re-fitted to the new pixel grid");
}

// --- keyboard ----------------------------------------------------------------------------

#[test]
fn enter_in_the_username_field_continues_and_an_empty_field_does_not() {
    let mut rt = rt_for(scenes::login_real_username);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("login/username"),
        "the field is focused on show"
    );
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.login.step, LoginStep::Username, "empty name stays");
    type_text(&mut rt, "demo.student");
    assert_eq!(rt.state.login.username.text, "demo.student");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.login.step, LoginStep::Challenge);
    assert_eq!(rt.state.login.kind(), Some(ChallengeKind::OpenApp));
}

#[test]
fn enter_on_a_secondary_button_does_not_press_the_primary() {
    // Error panel: Try again is the primary action, "Use a different username" the secondary.
    let mut rt = rt_for(scenes::login_real_rejected);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("login/retry"),
        "the primary action holds focus"
    );
    press(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("login/back"));
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.login.error, None);
    assert_eq!(
        rt.state.login.step,
        LoginStep::Username,
        "went back, did not retry"
    );
    assert!(rt.state.login.challenge.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some("login/username"));

    // Enter on the primary does press it.
    let mut rt = rt_for(scenes::login_real_rejected);
    press(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.login.kind(),
        Some(ChallengeKind::OpenApp),
        "retried"
    );

    // While waiting, Cancel is the only control; Enter on it cancels.
    let mut rt = rt_for(scenes::login_real_openapp);
    press(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("login/back"));
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.login.step, LoginStep::Username);
}

#[test]
fn escape_cancels_every_waiting_state() {
    for scene in [
        scenes::login_real_openapp as fn(&mut App),
        scenes::login_real_qr,
        scenes::login_real_codeapp,
        scenes::login_real_approving,
    ] {
        let mut rt = rt_for(scene);
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.login.step, LoginStep::Username);
        assert!(rt.state.login.challenge.is_none());
    }
}

#[test]
fn focus_lands_on_the_control_the_state_asks_for() {
    for (scene, want) in [
        (
            scenes::login_real_username as fn(&mut App),
            Some("login/username"),
        ),
        (scenes::login_unknown_user, Some("login/username")),
        (scenes::login_real_rejected, Some("login/retry")),
        (scenes::login_offline, Some("login/retry")),
        (scenes::login_botcheck, Some("login/retry")),
        (scenes::login_no_app, Some("login/back")),
        (scenes::login_school, Some("login/school/school-one")),
        // Waiting states leave focus alone: a second Enter must not cancel the sign-in.
        (scenes::login_real_openapp, None),
        (scenes::login_real_qr, None),
        (scenes::login_signing_in, None),
    ] {
        let rt = rt_for(scene);
        assert_eq!(focused_key(&rt).as_deref(), want);
    }
}

#[test]
fn tab_walks_the_form_then_the_demo_strip() {
    let mut rt = rt_for(scenes::login_username);
    assert_eq!(focused_key(&rt).as_deref(), Some("login/username"));
    assert_eq!(
        tab_order(&mut rt, 3),
        ["login/continue", "login/demo/open-app", "login/demo/code"]
    );
    press_with(
        &mut rt,
        Key::Tab,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(focused_key(&rt).as_deref(), Some("login/demo/open-app"));
}

#[test]
fn tab_order_in_real_mode_has_no_demo_stops() {
    let mut rt = rt_for(scenes::login_real_username);
    assert_eq!(
        tab_order(&mut rt, 3),
        ["login/continue", "login/username", "login/continue"],
        "wraps within the card"
    );
    let mut rt = rt_for(scenes::login_real_rejected);
    assert_eq!(
        tab_order(&mut rt, 3),
        ["login/back", "login/retry", "login/back"]
    );
}

#[test]
fn the_keyboard_focus_ring_shows_after_tab() {
    let mut rt = rt_for(scenes::login_real_rejected);
    press(&mut rt, Key::Tab);
    let ring = rt
        .elements()
        .into_iter()
        .find(|e| e.focused)
        .map(|e| e.focus_visible);
    assert_eq!(ring, Some(true), "Tab shows the ring");
}

// --- names, roles, states ----------------------------------------------------------------

#[test]
fn the_qr_is_announced_and_its_frames_are_hidden() {
    let rt = rt_for(scenes::login_real_qr);
    let tree = rt.accessibility_json();
    let nodes = a11y_nodes(&tree);
    let Some(qr) = nodes.iter().find(|n| text_of(n, "key") == "login/qr") else {
        panic!("the QR is in the accessibility tree");
    };
    assert_eq!(text_of(qr, "role"), "image");
    assert_eq!(text_of(qr, "name"), strings::QR_LABEL);
    assert!(text_of(qr, "description").contains("two images"));
    for frame in ["login/qr/a", "login/qr/b", "login/qr-indicator"] {
        assert!(
            nodes.iter().all(|n| text_of(n, "key") != frame),
            "{frame} is decorative"
        );
    }
}

#[test]
fn every_state_has_one_page_heading_and_waiting_states_announce_themselves() {
    for (name, scene) in login_scenes() {
        let rt = rt_for(*scene);
        let tree = rt.accessibility_json();
        let nodes = a11y_nodes(&tree);
        let headings = nodes
            .iter()
            .filter(|n| {
                text_of(n, "role") == "heading" && n.get("level").and_then(Value::as_u64) == Some(1)
            })
            .count();
        assert_eq!(headings, 1, "{name}: one level-1 heading");
        let page = nodes.iter().find(|n| text_of(n, "key") == "login/page");
        assert_eq!(page.map(|n| text_of(n, "role")), Some("main"), "{name}");
    }
    for scene in [
        scenes::login_real_openapp as fn(&mut App),
        scenes::login_real_qr,
        scenes::login_real_approving,
        scenes::login_signing_in,
    ] {
        let rt = rt_for(scene);
        let tree = rt.accessibility_json();
        let nodes = a11y_nodes(&tree);
        let status = nodes.iter().find(|n| text_of(n, "role") == "status");
        assert!(status.is_some(), "a status line says what is awaited");
        assert!(
            nodes.iter().all(|n| text_of(n, "key") != "login/progress"),
            "the bar is decorative"
        );
    }
}

#[test]
fn failures_are_alerts_that_name_the_problem_and_the_next_step() {
    for (scene, error) in [
        (
            scenes::login_real_rejected as fn(&mut App),
            LoginError::Rejected,
        ),
        (scenes::login_expired, LoginError::Expired),
        (scenes::login_botcheck, LoginError::BotCheck),
        (scenes::login_offline, LoginError::Network),
        (scenes::login_unknown_user, LoginError::UnknownUser),
        (scenes::login_no_app, LoginError::NoApp),
    ] {
        let rt = rt_for(scene);
        assert_eq!(rt.state.login.error, Some(error));
        let tree = rt.accessibility_json();
        let nodes = a11y_nodes(&tree);
        let Some(alert) = nodes.iter().find(|n| text_of(n, "key") == "login/error") else {
            panic!("{error:?}: an alert");
        };
        assert_eq!(text_of(alert, "role"), "alert");
        let name = text_of(alert, "name");
        assert!(
            name.starts_with(error.title()) && name.contains(&error.body()),
            "{error:?}: {name}"
        );
    }
}

#[test]
fn only_failures_that_can_be_retried_offer_try_again() {
    for (scene, retry) in [
        (scenes::login_real_rejected as fn(&mut App), true),
        (scenes::login_expired, true),
        (scenes::login_botcheck, true),
        (scenes::login_offline, true),
        (scenes::login_no_app, false),
        (scenes::login_unknown_user, false),
    ] {
        let rt = rt_for(scene);
        assert_eq!(has(&rt, "login/retry"), retry);
    }
    // The unknown username keeps the field in reach, with what the user typed.
    let rt = rt_for(scenes::login_unknown_user);
    assert!(has(&rt, "login/username") && has(&rt, "login/continue"));
    assert_eq!(rt.state.login.username.text, "demo.studnet");
}

#[test]
fn the_code_is_read_out_in_full() {
    let rt = rt_for(scenes::login_real_codeapp);
    let tree = rt.accessibility_json();
    let nodes = a11y_nodes(&tree);
    let Some(code) = nodes.iter().find(|n| text_of(n, "key") == "login/code") else {
        panic!("the code is in the tree");
    };
    assert!(
        text_of(code, "name").starts_with("Your code is "),
        "{code:?}"
    );
}

#[test]
fn the_school_picker_lists_every_school_and_a_way_out() {
    let mut rt = rt_for(scenes::login_school);
    for key in [
        "login/school/school-one",
        "login/school/school-two",
        "login/back",
    ] {
        assert!(has(&rt, key), "{key}");
    }
    assert_eq!(
        tab_order(&mut rt, 3),
        [
            "login/school/school-two",
            "login/back",
            "login/school/school-one"
        ],
        "the school picker is real-mode only: no demo stops"
    );
    // Escape does not leave this step yet (`app::on_key` only knows the other waiting states),
    // so Cancel is the way out.
    rt.click("login/back");
    settle(&mut rt);
    assert_eq!(rt.state.login.step, LoginStep::Username);
}

// --- motion ------------------------------------------------------------------------------

fn visible_qr_frame(rt: &Runtime<App>) -> Option<usize> {
    let opacity = |key| element(rt, key).map_or(-1.0, |e| e.opacity);
    let (a, b) = (opacity("login/qr/a"), opacity("login/qr/b"));
    match (a > 0.99 && b < 0.01, b > 0.99 && a < 0.01) {
        (true, _) => Some(0),
        (_, true) => Some(1),
        _ => None,
    }
}

#[test]
fn the_qr_still_alternates_under_reduced_motion() {
    let mut app = App::fixed_demo();
    scenes::login_real_username(&mut app);
    app.login.username = TextEdit::new("demo.student");
    app.login_demo(DemoStep::Qr);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, VIEWPORT, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    advance(&mut rt, 0.5);
    assert_eq!(visible_qr_frame(&rt), Some(0));
    advance(&mut rt, 2.0);
    assert_eq!(
        visible_qr_frame(&rt),
        Some(1),
        "functional, so it is not gated"
    );
    // The caption follows the same live values.
    let seg = |key| element(&rt, key).map_or(-1.0, |e| e.opacity);
    assert_eq!(
        seg("login/qr/caption-a").max(seg("login/qr/caption-b")),
        1.0
    );
}

#[test]
fn the_caption_names_the_image_on_screen_so_the_first_hold_does_not_look_stuck() {
    let mut rt = rt_for(scenes::login_real_qr);
    // Frame A is pinned by the scene; unpin to let it run as the real flow does.
    rt.state.login.qr.pinned = false;
    rt.state.login.qr.shown = 0;
    let caption = |rt: &Runtime<App>, key| element(rt, key).map_or(-1.0, |e| e.opacity);
    advance(&mut rt, 0.5);
    assert_eq!(caption(&rt, "login/qr/caption-a"), 1.0);
    assert_eq!(caption(&rt, "login/qr/caption-b"), 0.0);
    advance(&mut rt, 2.0);
    assert_eq!(caption(&rt, "login/qr/caption-a"), 0.0);
    assert_eq!(caption(&rt, "login/qr/caption-b"), 1.0);
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("login/qr/caption"))
        })
        .filter_map(|e| e.text)
        .collect();
    assert_eq!(texts, strings::QR_IMAGE_CAPTIONS);
}

// --- demo mode ---------------------------------------------------------------------------

#[test]
fn the_demo_strip_is_demo_only_and_visibly_separate() {
    for (name, scene) in login_scenes() {
        let rt = rt_for(*scene);
        let demo = rt.state.login.demo_controls;
        assert_eq!(has(&rt, "login/demo"), demo, "{name}");
        if !demo {
            assert!(
                !rt.elements().iter().any(|e| e
                    .key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("login/demo"))),
                "{name}: no demo parts in real mode"
            );
        }
    }
    let rt = rt_for(scenes::login_qr);
    let Some(strip) = element(&rt, "login/demo") else {
        panic!("demo strip");
    };
    assert_eq!(strip.rect[2], VIEWPORT.0, "a full-width band");
    assert_eq!(
        strip.rect[1] + strip.rect[3],
        VIEWPORT.1,
        "pinned to the bottom edge"
    );
    let tree = rt.accessibility_json();
    let nodes = a11y_nodes(&tree);
    let Some(group) = nodes.iter().find(|n| text_of(n, "key") == "login/demo") else {
        panic!("demo group in the tree");
    };
    assert_eq!(text_of(group, "name"), strings::DEMO_GROUP_LABEL);
    let chip = nodes.iter().find(|n| text_of(n, "key") == "login/demo/qr");
    assert_eq!(chip.map(|n| text_of(n, "name")), Some("Demo: QR"));
    let states = chip
        .and_then(|n| n.get("states"))
        .map(Value::to_string)
        .unwrap_or_default();
    assert!(
        states.contains("checked"),
        "the active chip is checked, not just coloured: {states}"
    );
}

// --- guard rails -------------------------------------------------------------------------

#[test]
fn views_never_spell_the_app_name() {
    for (file, src) in [
        ("login.rs", include_str!("../login.rs")),
        ("login/parts.rs", include_str!("parts.rs")),
        ("login/qr.rs", include_str!("qr.rs")),
        ("login/demo.rs", include_str!("demo.rs")),
        ("login_flow.rs", include_str!("../login_flow.rs")),
    ] {
        let production = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !production.contains("Lectica"),
            "{file} spells the app name; use strings::APP_NAME"
        );
    }
}

#[test]
fn the_sign_in_starts_on_the_login_screen_without_a_backend() {
    let rt = rt_for(scenes::login_real_username);
    assert_eq!(rt.state.screen, Screen::Login);
    assert!(rt.state.backend.is_none());
}
