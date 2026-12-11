//! Rune views. `view` is the single entry point: it picks the sign-in screen or the app shell
//! and layers the lesson slide-over on top.

pub mod absence;
pub mod assignments;
pub mod changes;
pub mod dashboard;
pub mod date_picker;
pub mod detail;
pub mod lock;
pub mod login;
pub mod login_flow;
pub mod logout;
pub mod ms_connect;
pub mod palette;
pub mod phone;
pub mod schedule;
pub mod settings;
pub mod shell;
pub mod theme;
pub mod widgets;

use crate::app::{App, Screen, View};
use crate::i18n;
use rune::{Cx, Direction, El, col, el, row};
use theme::Theme;

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    // The MitID sign-in screens are English-only, so they stay left to right whatever the
    // interface language; the lock screen and the app are localized and mirror.
    let rtl = i18n::is_rtl(s.tr()) && (s.lock.locked || s.screen != Screen::Login);
    widgets::set_rtl(rtl);
    // The palette follows the Settings choice; `System` tracks the OS appearance live (on Android
    // that is the device's dark mode).
    let t = Theme::new(s.settings.theme.resolve(cx.system_dark()));
    theme::install(cx, &t);
    let page = if s.lock.locked {
        lock::lock_screen(s, &t)
    } else {
        match s.screen {
            Screen::Login => login::login(s, &t),
            Screen::Main => main_view(s, &t, cx.window_size()),
        }
    };
    // Arabic, Urdu and Persian mirror the whole localized page: the sidebar and tab order,
    // alignment, padding and the directional icons. The safe-area insets around it stay physical.
    let page = page.dir(if rtl { Direction::Rtl } else { Direction::Ltr });
    safe_area(page, &t, cx)
}

/// Keeps the page clear of the phone's status and navigation bars, display cutouts and the soft
/// keyboard (Android draws edge to edge). Desktop windows report no insets and get the page as is.
fn safe_area(page: El, t: &Theme, cx: &mut Cx<App>) -> El {
    let [top, right, bottom, left] = cx.safe_area();
    let bottom = bottom.max(cx.keyboard_inset());
    if top == 0.0 && right == 0.0 && bottom == 0.0 && left == 0.0 {
        return page;
    }
    col()
        .key("safe-area")
        .w_full()
        .h_full()
        .fill(t.bg_base)
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .child(page)
}

fn main_view(s: &App, t: &Theme, window: (f32, f32)) -> El {
    // The phone layout (Android on a phone-sized screen only): tab bar instead of the sidebar,
    // the schedule as an agenda, stacked top bar and settings rows.
    let phone = phone::active(s, window);
    let compact = window.0 < shell::COMPACT_W;
    let narrow = phone;
    let sidebar_w = if phone {
        0.0
    } else {
        shell::sidebar_width(s.settings.sidebar_collapsed || compact)
    };
    let body = match s.view {
        View::Dashboard => dashboard::dashboard(s, t, window, sidebar_w, phone),
        View::Schedule if phone => phone::agenda(s, t),
        View::Schedule => schedule::schedule(s, t, window, sidebar_w),
        View::Assignments => {
            assignments::assignments(s, t, window, sidebar_w, assignments::Kind::HandIns)
        }
        View::Homework => {
            assignments::assignments(s, t, window, sidebar_w, assignments::Kind::Homework)
        }
        View::Changes => changes::changes(s, t, phone),
        View::Absence => absence::absence(s, t, window, sidebar_w, phone),
        View::Grades => absence::grades::grades(s, t, window, sidebar_w, phone),
        View::Settings => settings::settings(s, t, narrow),
    };
    let content = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(shell::topbar(s, t, narrow, phone))
        .child(
            col()
                .role("main")
                .label(i18n::t(s.tr(), s.view.title_key()))
                .grow(1.0)
                .min_h(0.0)
                .child(body),
        );
    let frame = if phone {
        col()
            .w_full()
            .h_full()
            .child(content)
            .child(phone::tab_bar(s, t))
    } else {
        row()
            .w_full()
            .h_full()
            .child(shell::sidebar(s, t, compact))
            .child(content)
    };
    let mut root = el()
        .key("root")
        .w_full()
        .h_full()
        .fill(t.bg_base)
        .child(frame);
    if let Some(overlay) = detail::slide_over(s, t, phone) {
        root = root.child(overlay);
    }
    if let Some(popover) = date_picker::popover(s, t, phone, window.1) {
        root = root.child(popover);
    }
    if let Some(sheet) = ms_connect::sheet(s, t, phone) {
        root = root.child(sheet);
    }
    if let Some(sheet) = phone.then(|| phone::more_sheet(s, t)).flatten() {
        root = root.child(sheet);
    }
    if let Some(dialog) = logout::dialog(s, t, phone) {
        root = root.child(dialog);
    }
    if let Some(overlay) = palette::overlay(s, t, phone, window.1) {
        root = root.child(overlay);
    }
    root
}

#[cfg(test)]
mod a11y_tests;
#[cfg(test)]
mod absence_insights_tests;
#[cfg(test)]
mod absence_tests;
#[cfg(test)]
mod alloc_tests;
#[cfg(test)]
mod assignments_tests;
#[cfg(test)]
mod dashboard_tests;
#[cfg(test)]
mod language_tests;
#[cfg(test)]
mod navigation_tests;
#[cfg(test)]
mod palette_tests;
#[cfg(test)]
mod phone_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod tree_snapshot_tests;
