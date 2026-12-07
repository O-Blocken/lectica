//! Settings view: notification pause, opt-in autostart, the default Week/Day mode, the session
//! (Sign out) and an About block. The toggles flip fields of `App::settings`; the backend
//! persists them and applies their side effects.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, button, eyebrow, glyph, rule, toggle_row};
use crate::app::{App, Mode, Session};
use rune::{El, ScrollSpec, Tx, col, el, row, text};

const PAGE_W: f32 = 600.0;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DISCLAIMER: &str = "Unofficial, not affiliated with KMD, Studica, STIL or MitID.";

pub fn settings(s: &App, t: &Theme) -> El {
    let page = col()
        .key("settings/page")
        .w_full()
        .max_w(PAGE_W)
        .px(space::S6)
        .py(space::S6)
        .gap(space::S6)
        .child(section(
            t,
            "Notifications",
            vec![toggle_row(
                t,
                "settings/pause-notifications",
                "Pause notifications",
                "Stop desktop alerts for schedule changes. They are still recorded in the Changes view.",
                s.settings.notifications_paused,
                |s: &mut App| s.settings.notifications_paused = !s.settings.notifications_paused,
            )],
        ))
        .child(section(
            t,
            "Startup",
            vec![toggle_row(
                t,
                "settings/start-with-os",
                "Start Lectica when I log in",
                "Off unless you turn it on. Lectica then runs in the tray and keeps checking for changes.",
                s.settings.start_with_os,
                |s: &mut App| s.settings.start_with_os = !s.settings.start_with_os,
            )],
        ))
        .child(section(
            t,
            "Schedule",
            vec![toggle_row(
                t,
                "settings/week-view",
                "Week view by default",
                "Open the schedule as a Monday–Friday grid. Turn off to open the single-day view.",
                s.settings.week_view,
                |s: &mut App| {
                    let week = !s.settings.week_view;
                    s.set_mode(if week { Mode::Week } else { Mode::Day });
                },
            )],
        ))
        .child(session_section(s, t))
        .child(about_section(t));

    col()
        .key("settings/view")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .child(page)
}

/// An eyebrow title over a bordered card of rows separated by hairlines.
fn section(t: &Theme, title: &str, rows: Vec<El>) -> El {
    let mut card = col()
        .key(format!("settings/section/{}", title.to_lowercase()))
        .role("group")
        .label(title)
        .w_full()
        .padding(space::S1)
        .radius(radius::LG)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle);
    let count = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        card = card.child(r);
        if i + 1 < count {
            card = card.child(el().px(space::S4).child(rule(t)));
        }
    }
    col()
        .gap(space::S2)
        .child(el().px(space::S1).child(eyebrow(t, title)))
        .child(card)
}

fn session_section(s: &App, t: &Theme) -> El {
    let (status, detail) = match s.session {
        Session::Active => ("Signed in", "Your MitID session is active on this device."),
        Session::Expired => (
            "Session expired",
            "Sign in again to keep your schedule up to date.",
        ),
        Session::SignedOut => ("Signed out", "Sign in to load your schedule."),
    };
    let info = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S3)
        .center_y()
        .child(glyph(Glyph::User, 18.0, t.text_secondary))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(status)
                        .key("settings/session-status")
                        .font(ty::base(600.0))
                        .color(t.text_primary),
                )
                .child(
                    text(detail)
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        );
    let sign_out = button(t, "settings/sign-out", "Sign out", ButtonKind::Ghost)
        .border(1.0, t.border_subtle)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.sign_out();
            tx.focus_when_shown("login/username", false);
        });
    section(
        t,
        "Session",
        vec![
            row()
                .w_full()
                .min_h(52.0)
                .px(space::S4)
                .py(space::S3)
                .center_y()
                .gap(space::S4)
                .child(info)
                .child(sign_out),
        ],
    )
}

fn about_section(t: &Theme) -> El {
    let line = |label: &str, value: &str, key: &str| {
        row()
            .key(key)
            .w_full()
            .min_h(40.0)
            .px(space::S4)
            .py(space::S2)
            .center_y()
            .justify_between()
            .gap(space::S4)
            .child(text(label).font(ty::sm(500.0)).color(t.text_secondary))
            .child(text(value).font(ty::sm(500.0)).color(t.text_primary))
    };
    section(
        t,
        "About",
        vec![
            line("Version", VERSION, "settings/version"),
            line("Licence", "GPL-3.0", "settings/licence"),
            row()
                .key("settings/disclaimer")
                .w_full()
                .px(space::S4)
                .py(space::S3)
                .gap(space::S3)
                .child(glyph(Glyph::Info, 16.0, t.text_secondary))
                .child(
                    text(DISCLAIMER)
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        ],
    )
}
