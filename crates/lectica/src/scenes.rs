//! Named headless scenes (`--scene <name>`): each starts from the deterministic demo state and
//! applies one UI state, so snapshots and element-tree dumps are reproducible.

use crate::app::{App, Mode, Session, View};
use crate::demo;
use crate::real::SchoolChoice;
use crate::ui::login_flow::{DemoStep, LoginError};

fn base(s: &mut App) {
    *s = App::fixed_demo();
}

pub fn week(s: &mut App) {
    base(s);
}

pub fn day(s: &mut App) {
    base(s);
    s.set_mode(Mode::Day);
}

/// Slide-over open on the lesson whose room changed.
pub fn detail(s: &mut App) {
    base(s);
    s.select(demo::lesson_id(2, 2));
}

pub fn changes(s: &mut App) {
    base(s);
    s.set_view(View::Changes);
}

pub fn assignments(s: &mut App) {
    base(s);
    s.set_view(View::Assignments);
}

pub fn expired(s: &mut App) {
    base(s);
    s.session = Session::Expired;
}

/// The schedule with the sidebar collapsed to the 56 px icon rail.
pub fn week_rail(s: &mut App) {
    base(s);
    s.settings.sidebar_collapsed = true;
}

pub fn settings(s: &mut App) {
    base(s);
    s.open_settings();
}

pub fn login_username(s: &mut App) {
    base(s);
    s.open_login();
}

/// A pinned challenge: the scripted flow stays on it, so the snapshot is stable.
fn login_challenge(s: &mut App, step: DemoStep) {
    login_username(s);
    s.login.username = rune::TextEdit::new("demo.student");
    s.login_demo(step);
}

pub fn login_openapp(s: &mut App) {
    login_challenge(s, DemoStep::OpenApp);
}

pub fn login_codeapp(s: &mut App) {
    login_challenge(s, DemoStep::Code);
}

/// QR frame 1 of 2, held.
pub fn login_qr(s: &mut App) {
    login_challenge(s, DemoStep::Qr);
    s.login.qr.pin(0);
}

/// QR frame 2 of 2, held.
pub fn login_qr_b(s: &mut App) {
    login_challenge(s, DemoStep::Qr);
    s.login.qr.pin(1);
}

pub fn login_approving(s: &mut App) {
    login_challenge(s, DemoStep::Approving);
}

pub fn login_rejected(s: &mut App) {
    login_challenge(s, DemoStep::Rejected);
}

pub fn login_expired(s: &mut App) {
    login_challenge(s, DemoStep::Expired);
}

pub fn login_botcheck(s: &mut App) {
    login_username(s);
    s.login.error = Some(LoginError::BotCheck);
}

pub fn login_signing_in(s: &mut App) {
    login_username(s);
    s.login = crate::app::Login::real();
    s.login.signing_in();
}

pub fn login_school(s: &mut App) {
    login_username(s);
    s.login = crate::app::Login::real();
    s.login.show_schools(vec![
        SchoolChoice {
            code: "school-one".to_owned(),
            name: "School Example One".to_owned(),
        },
        SchoolChoice {
            code: "school-two".to_owned(),
            name: "School Example Two".to_owned(),
        },
    ]);
}

#[allow(clippy::type_complexity)]
pub const ALL: &[(&str, fn(&mut App))] = &[
    ("week", week),
    ("day", day),
    ("detail", detail),
    ("changes", changes),
    ("assignments", assignments),
    ("expired", expired),
    ("week-rail", week_rail),
    ("settings", settings),
    ("login-username", login_username),
    ("login-openapp", login_openapp),
    ("login-codeapp", login_codeapp),
    ("login-qr", login_qr),
    ("login-qr-b", login_qr_b),
    ("login-approving", login_approving),
    ("login-rejected", login_rejected),
    ("login-expired", login_expired),
    ("login-botcheck", login_botcheck),
    ("login-signing-in", login_signing_in),
    ("login-school", login_school),
];
