//! The navigation restructure: the sidebar order and number keys, Settings in its own place
//! under the views, the footer with sync state and the Log out confirmation, the phone's More
//! overflow and the centred Changes feed.

use super::a11y_tests::{click, focused_key, press, runtime_for, runtime_sized};
use crate::app::{self, App, Session, View};
use crate::scenes;
use rune::{ElementInfo, Key, KeyEvent, Mods, Runtime};

const PHONE: (f32, f32) = (412.0, 915.0);
const WIDE: (f32, f32) = (1600.0, 1000.0);

fn element(rt: &Runtime<App>, key: &str) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn has(rt: &Runtime<App>, key: &str) -> bool {
    element(rt, key).is_some()
}

fn top(rt: &Runtime<App>, key: &str) -> f32 {
    element(rt, key).map_or(f32::NAN, |e| e.rect[1])
}

#[test]
fn the_sidebar_lists_the_seven_views_in_number_order() {
    let rt = runtime_for(scenes::week);
    let keys = [
        "nav/dashboard",
        "nav/schedule",
        "nav/assignments",
        "nav/homework",
        "nav/changes",
        "nav/absence",
        "nav/grades",
    ];
    for (view, key) in View::ALL.iter().zip(keys) {
        assert_eq!(view.key(), key);
    }
    let tops: Vec<f32> = keys.iter().map(|k| top(&rt, k)).collect();
    assert!(
        tops.windows(2).all(|w| w[0] < w[1]),
        "top to bottom in number order: {tops:?}"
    );
}

#[test]
fn settings_sits_under_the_views_above_the_footer() {
    let rt = runtime_for(scenes::week);
    let (grades, settings, footer) = (
        top(&rt, "nav/grades"),
        top(&rt, "settings"),
        top(&rt, "sidebar/footer"),
    );
    assert!(
        grades < settings && settings < footer,
        "{grades} {settings} {footer}"
    );
    assert!(
        has(&rt, "sidebar/settings-rule"),
        "a rule separates it from the views"
    );
    // The footer holds the sync state and the Log out action, nothing else that navigates.
    let footer = element(&rt, "sidebar/footer").map(|e| e.rect);
    let sync = element(&rt, "sync").map(|e| e.rect);
    let logout = element(&rt, "logout").map(|e| e.rect);
    let inside = |r: Option<[f32; 4]>| matches!((footer, r), (Some(f), Some(r)) if r[1] >= f[1] - 0.5 && r[1] + r[3] <= f[1] + f[3] + 0.5);
    assert!(
        inside(sync) && inside(logout),
        "{footer:?} {sync:?} {logout:?}"
    );
}

#[test]
fn synced_and_signed_in_read_differently() {
    let rt = runtime_for(scenes::week);
    let sync = element(&rt, "sync/status");
    let logout = element(&rt, "logout");
    assert!(sync.is_some() && logout.is_some());
    let logout = logout.and_then(|e| e.label).unwrap_or_default();
    assert!(logout.contains("Log out"), "{logout}");
    assert!(
        !has(&rt, "session"),
        "an active session is not a status chip any more"
    );
}

#[test]
fn log_out_asks_first_and_cancel_returns_focus() {
    let mut rt = runtime_for(scenes::week);
    click(&mut rt, "logout");
    assert!(rt.state.logout_confirm);
    let dialog = element(&rt, "logout");
    assert!(has(&rt, "logout/confirm") && has(&rt, "logout/cancel"));
    assert!(dialog.is_some());
    assert_eq!(focused_key(&rt).as_deref(), Some("logout/cancel"));
    click(&mut rt, "logout/cancel");
    assert!(!rt.state.logout_confirm);
    assert!(
        rt.state.session == Session::Active,
        "cancelling keeps the session"
    );
    assert_eq!(focused_key(&rt).as_deref(), Some("logout"));

    // Escape cancels as well.
    click(&mut rt, "logout");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.logout_confirm && rt.state.session == Session::Active);
    assert_eq!(focused_key(&rt).as_deref(), Some("logout"));
}

#[test]
fn confirming_log_out_signs_out_through_the_usual_flow() {
    let mut rt = runtime_for(scenes::week);
    click(&mut rt, "logout");
    click(&mut rt, "logout/confirm");
    assert!(!rt.state.logout_confirm);
    assert_eq!(rt.state.screen, app::Screen::Login);
    assert_eq!(rt.state.view, View::Dashboard);
}

#[test]
fn an_expired_session_shows_the_sign_in_button_instead() {
    let rt = runtime_for(scenes::expired);
    assert!(has(&rt, "session") && !has(&rt, "logout"));
}

#[test]
fn the_changes_feed_is_centred_with_a_max_width() {
    let rt = runtime_sized(scenes::changes, WIDE);
    let feed = element(&rt, "changes/feed").map(|e| e.rect);
    let main = element(&rt, "changes").map(|e| e.rect);
    let Some((feed, main)) = feed.zip(main) else {
        panic!("the Changes view has a feed: {feed:?} {main:?}");
    };
    assert!(feed[2] <= 900.5, "max width: {feed:?}");
    let left = feed[0] - main[0];
    let right = main[0] + main[2] - (feed[0] + feed[2]);
    assert!((left - right).abs() < 24.0, "centred: {left} {right}");
}

// The phone: four tabs and More.

fn phone(scene: fn(&mut App)) -> Runtime<App> {
    runtime_sized(scene, PHONE)
}

#[test]
fn the_phone_tabs_follow_the_numbers_and_end_in_more() {
    let rt = phone(scenes::phone_dashboard);
    let keys = [
        "tab/nav/dashboard",
        "tab/nav/schedule",
        "tab/nav/assignments",
        "tab/nav/homework",
        "tab/more",
    ];
    let lefts: Vec<f32> = keys
        .iter()
        .map(|k| element(&rt, k).map_or(f32::NAN, |e| e.rect[0]))
        .collect();
    assert!(lefts.windows(2).all(|w| w[0] < w[1]), "{lefts:?}");
    for gone in ["tab/nav/changes", "tab/nav/absence", "tab/settings"] {
        assert!(!has(&rt, gone), "{gone} moved into More");
    }
}

#[test]
fn more_keeps_every_other_view_reachable() {
    for (key, view) in [
        ("more/nav/changes", View::Changes),
        ("more/nav/absence", View::Absence),
        ("more/nav/grades", View::Grades),
        ("more/settings", View::Settings),
    ] {
        let mut rt = phone(scenes::phone_dashboard);
        click(&mut rt, "tab/more");
        assert!(rt.state.more_open && has(&rt, "more"), "the sheet opens");
        assert!(has(&rt, key), "{key} is in More");
        click(&mut rt, key);
        assert_eq!(rt.state.view, view, "{key}");
        assert!(
            !rt.state.more_open && !has(&rt, "more"),
            "choosing closes the sheet"
        );
    }
}

#[test]
fn back_closes_more_and_returns_focus_to_its_tab() {
    let mut rt = phone(scenes::phone_more);
    assert!(has(&rt, "more"));
    let consumed = rt.state.handle_key(&KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    assert!(consumed, "Back closes the sheet instead of leaving the app");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.more_open);
    assert_eq!(rt.state.view, View::Dashboard, "the view stays");
    assert_eq!(focused_key(&rt).as_deref(), Some("tab/more"));
}

#[test]
fn the_more_tab_reads_as_current_for_views_behind_it() {
    let rt = phone(scenes::phone_grades);
    let more = element(&rt, "tab/more")
        .and_then(|e| e.label)
        .unwrap_or_default();
    assert!(more.contains("Grades"), "{more}");
    let rt = phone(scenes::phone_dashboard);
    assert!(has(&rt, "tab/more/alert"), "unseen changes show on More");
}
