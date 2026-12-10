//! Rune views. `view` is the single entry point: it picks the sign-in screen or the app shell
//! and layers the lesson slide-over on top.

pub mod absence;
pub mod assignments;
pub mod changes;
pub mod date_picker;
pub mod detail;
pub mod login;
pub mod login_flow;
pub mod ms_connect;
pub mod schedule;
pub mod settings;
pub mod shell;
pub mod theme;
pub mod widgets;

use crate::app::{App, Screen, View};
use crate::i18n;
use rune::{Cx, El, col, el, row};
use theme::Theme;

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let t = Theme::dark();
    theme::install(cx, &t);
    match s.screen {
        Screen::Login => login::login(s, &t),
        Screen::Main => main_view(s, &t, cx.window_size()),
    }
}

fn main_view(s: &App, t: &Theme, window: (f32, f32)) -> El {
    let compact = window.0 < shell::COMPACT_W;
    let sidebar_w = shell::sidebar_width(s.settings.sidebar_collapsed || compact);
    let body = match s.view {
        View::Schedule => schedule::schedule(s, t, window, sidebar_w),
        View::Assignments => assignments::assignments(s, t, window, sidebar_w),
        View::Changes => changes::changes(s, t),
        View::Absence => absence::absence(s, t, window, sidebar_w),
        View::Settings => settings::settings(s, t),
    };
    let content = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(shell::topbar(s, t))
        .child(
            col()
                .role("main")
                .label(i18n::t(s.tr(), s.view.title_key()))
                .grow(1.0)
                .min_h(0.0)
                .child(body),
        );
    let mut root = el().key("root").w_full().h_full().fill(t.bg_base).child(
        row()
            .w_full()
            .h_full()
            .child(shell::sidebar(s, t, compact))
            .child(content),
    );
    if let Some(overlay) = detail::slide_over(s, t) {
        root = root.child(overlay);
    }
    if let Some(popover) = date_picker::popover(s, t) {
        root = root.child(popover);
    }
    if let Some(sheet) = ms_connect::sheet(s, t) {
        root = root.child(sheet);
    }
    root
}

#[cfg(test)]
mod a11y_tests;
#[cfg(test)]
mod absence_tests;
#[cfg(test)]
mod alloc_tests;
#[cfg(test)]
mod assignments_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod tests;
