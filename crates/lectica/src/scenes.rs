//! Named headless scenes (`--scene <name>`): each starts from the deterministic demo state and
//! applies one UI state, so snapshots and element-tree dumps are reproducible.

use crate::app::{App, LoginError, LoginStep, Mode, Session, View};
use crate::demo;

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

pub fn login_username(s: &mut App) {
    base(s);
    s.open_login();
}

pub fn login_qr(s: &mut App) {
    login_username(s);
    s.login.step = LoginStep::Qr;
}

pub fn login_botcheck(s: &mut App) {
    login_username(s);
    s.login.error = Some(LoginError::BotCheck);
}

#[allow(clippy::type_complexity)]
pub const ALL: &[(&str, fn(&mut App))] = &[
    ("week", week),
    ("day", day),
    ("detail", detail),
    ("changes", changes),
    ("assignments", assignments),
    ("expired", expired),
    ("login-username", login_username),
    ("login-qr", login_qr),
    ("login-botcheck", login_botcheck),
];
