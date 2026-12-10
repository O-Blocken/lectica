//! The colour scheme: the Settings choice (System / Dark / Light) and the OS appearance decide
//! the palette, live, on every screen.

use super::theme::Theme;
use super::view;
use crate::app::{self, App};
use crate::scenes;
use crate::settings::ThemePref;
use rune::{Color, Env, Runtime};

const DESKTOP: (f32, f32) = (1100.0, 720.0);
const PHONE: (f32, f32) = (412.0, 915.0);

fn runtime(scene: fn(&mut App), size: (f32, f32), system_dark: bool) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    let env = Env {
        system_dark,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, size, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    rt
}

/// Long enough for the colour transitions between palettes to land.
fn settle(rt: &mut Runtime<App>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

/// The page background the app drew: the fill of the largest opaque element (the shell root, or
/// the sign-in page's backdrop).
fn page_fill(rt: &Runtime<App>) -> Color {
    rt.elements()
        .into_iter()
        .filter(|e| e.fill.a > 0.99 && !e.exiting)
        .max_by(|a, b| (a.rect[2] * a.rect[3]).total_cmp(&(b.rect[2] * b.rect[3])))
        .map(|e| e.fill)
        .unwrap_or(Color::TRANSPARENT)
}

fn is_light(c: Color) -> bool {
    c.r > 0.5 && c.g > 0.5 && c.b > 0.5
}

#[test]
fn system_follows_the_os_appearance_live() {
    let mut rt = runtime(scenes::week, DESKTOP, true);
    assert_eq!(rt.state.settings.theme, ThemePref::System);
    assert!(!is_light(page_fill(&rt)), "dark OS, dark page");
    rt.set_system_dark(false);
    settle(&mut rt);
    assert!(is_light(page_fill(&rt)), "the OS switched to light");
    rt.set_system_dark(true);
    settle(&mut rt);
    assert!(!is_light(page_fill(&rt)), "and back to dark");
}

#[test]
fn an_explicit_choice_ignores_the_os() {
    for system_dark in [true, false] {
        let mut rt = runtime(scenes::settings_light, DESKTOP, system_dark);
        assert!(
            is_light(page_fill(&rt)),
            "Light on system_dark={system_dark}"
        );
        rt.click("settings/theme/dark");
        settle(&mut rt);
        assert!(
            !is_light(page_fill(&rt)),
            "Dark on system_dark={system_dark}"
        );
    }
}

#[test]
fn the_page_background_is_the_palette_base() {
    let light = runtime(scenes::week_light, DESKTOP, true);
    assert_eq!(page_fill(&light), Theme::light().bg_base);
    // System under a light OS is light; choosing Dark switches to the dark base.
    let mut rt = runtime(scenes::settings, DESKTOP, false);
    assert_eq!(page_fill(&rt), Theme::light().bg_base);
    rt.click("settings/theme/dark");
    settle(&mut rt);
    assert_eq!(page_fill(&rt), Theme::dark().bg_base);
}

#[test]
fn settings_offers_the_three_choices_and_applies_them_at_once() {
    for (size, scene) in [
        (DESKTOP, scenes::settings as fn(&mut App)),
        (PHONE, scenes::phone_settings),
    ] {
        let mut rt = runtime(scene, size, true);
        for pref in [ThemePref::Light, ThemePref::Dark, ThemePref::System] {
            rt.click(&format!("settings/theme/{}", pref.id()));
            settle(&mut rt);
            assert_eq!(rt.state.settings.theme, pref);
        }
        rt.click("settings/theme/light");
        settle(&mut rt);
        assert!(is_light(page_fill(&rt)));
    }
}

#[test]
fn every_scene_renders_in_the_light_palette_without_dark_leftovers() {
    // The shell, cards and sheets of each light scene sit on light fills.
    for (name, scene) in scenes::ALL.iter().filter(|(n, _)| n.ends_with("-light")) {
        let size = if name.starts_with("phone-") {
            PHONE
        } else {
            DESKTOP
        };
        let rt = runtime(*scene, size, true);
        assert!(is_light(page_fill(&rt)), "{name}: page background");
        for e in rt.elements() {
            if e.key.as_deref().is_some_and(|k| {
                ["sidebar", "tabbar", "grid", "detail", "picker", "ms"].contains(&k)
            }) {
                assert!(
                    e.fill.a < 0.01 || is_light(e.fill),
                    "{name}: {:?} is dark ({:?})",
                    e.key,
                    e.fill
                );
            }
        }
    }
}
