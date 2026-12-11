//! Every interface language at desktop and phone size: right-to-left languages mirror the
//! layout, swipes and arrow keys follow the reading direction, the picker offers every
//! language, and no translation is cut off.

use super::view;
use crate::app::{self, App, View};
use crate::scenes;
use crate::settings::LanguagePref;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime, TouchPhase};

const PHONE: (f32, f32) = (412.0, 915.0);
const DESKTOP: (f32, f32) = (1100.0, 720.0);

fn runtime(language: LanguagePref, scene: fn(&mut App), size: (f32, f32)) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    app.set_language(language);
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

fn rect(rt: &Runtime<App>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.rect)
        .unwrap_or_else(|| panic!("no {key}"))
}

fn center_x(r: [f32; 4]) -> f32 {
    r[0] + r[2] / 2.0
}

#[test]
fn right_to_left_languages_put_the_sidebar_on_the_right() {
    for language in [
        LanguagePref::Arabic,
        LanguagePref::Urdu,
        LanguagePref::Persian,
    ] {
        let rt = runtime(language, scenes::week, DESKTOP);
        let (sidebar, grid) = (rect(&rt, "sidebar"), rect(&rt, "grid"));
        assert!(sidebar[0] > grid[0], "{language:?}: {sidebar:?} {grid:?}");
    }
    for language in [LanguagePref::English, LanguagePref::Ukrainian] {
        let rt = runtime(language, scenes::week, DESKTOP);
        assert!(
            rect(&rt, "sidebar")[0] < rect(&rt, "grid")[0],
            "{language:?}"
        );
    }
}

#[test]
fn right_to_left_phones_start_the_tab_bar_on_the_right() {
    let rt = runtime(LanguagePref::Arabic, scenes::phone_day, PHONE);
    let first = center_x(rect(&rt, "tab/nav/schedule"));
    let last = center_x(rect(&rt, "tab/settings"));
    assert!(
        first > last,
        "Schedule is the rightmost tab: {first} {last}"
    );
    let rt = runtime(LanguagePref::English, scenes::phone_day, PHONE);
    assert!(center_x(rect(&rt, "tab/nav/schedule")) < center_x(rect(&rt, "tab/settings")));
}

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
fn time_runs_with_the_reading_direction() {
    // Arabic: a left-to-right swipe and the Left arrow go forward.
    let mut rt = runtime(LanguagePref::Arabic, scenes::phone_day, PHONE);
    let day = rt.state.anchor;
    swipe(&mut rt, 160.0);
    assert!(rt.state.anchor > day);
    let mut rt = runtime(LanguagePref::Arabic, scenes::week, DESKTOP);
    let week = rt.state.anchor;
    rt.key(KeyEvent {
        key: Key::Left,
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert!(rt.state.anchor > week);
}

#[test]
fn the_picker_offers_every_language_and_switches_at_once() {
    // Tall enough that every language option is on screen.
    let mut rt = runtime(LanguagePref::English, scenes::settings, (1100.0, 1800.0));
    for language in LanguagePref::LANGUAGES {
        let id = language.id().unwrap_or_default();
        rt.click(&format!("settings/language/{id}"));
        settle(&mut rt);
        assert_eq!(rt.state.settings.language, language);
        assert_eq!(rt.state.view, View::Settings);
    }
    rt.click("settings/language/system");
    settle(&mut rt);
    assert_eq!(rt.state.settings.language, LanguagePref::System);
}

fn is_subject(rt: &Runtime<App>, e: &ElementInfo) -> bool {
    e.text
        .as_ref()
        .is_some_and(|t| rt.state.snapshot.lessons.iter().any(|l| &l.subject == t))
}

/// Translations run longer than English (Polish, Ukrainian, Somali) and Arabic script is taller:
/// none may be cut off in any scene, at desktop or phone size.
#[test]
fn no_language_cuts_text() {
    let mut cut = Vec::new();
    for language in LanguagePref::LANGUAGES {
        for (name, scene) in scenes::ALL {
            let phone = name.starts_with("phone-");
            let rt = runtime(language, *scene, if phone { PHONE } else { DESKTOP });
            for e in rt.elements() {
                // Subjects and long phone-card notes may end in an ellipsis by design.
                let allowed = is_subject(&rt, &e)
                    || (phone && (e.path.contains("lesson/") || e.path.contains("assignment")));
                if e.text.is_some() && e.text_cut && !allowed {
                    cut.push(format!("{language:?} {name}: {:?}", e.text));
                }
            }
        }
    }
    assert!(
        cut.is_empty(),
        "{} cut texts:\n{}",
        cut.len(),
        cut.join("\n")
    );
}
