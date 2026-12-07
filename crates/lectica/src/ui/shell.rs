//! App shell (DESIGN §6): 200 px sidebar with the primary views and a utility strip, a 48 px
//! top context bar, and the content area.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, dot, glyph, icon_button, keycap, segment, segmented};
use crate::app::{App, Mode, Session, View};
use crate::timeline;
use rune::{Color, Current, El, Tx, col, el, row, text};

pub const SIDEBAR_W: f32 = 200.0;
pub const TOPBAR_H: f32 = 48.0;

pub fn sidebar(s: &App, t: &Theme) -> El {
    let brand = row()
        .px(space::S4)
        .h(TOPBAR_H)
        .center_y()
        .gap(space::S3)
        .child(
            row()
                .size(24.0, 24.0)
                .center()
                .radius(7.0)
                .fill(t.accent_primary)
                .child(text("L").font(ty::base(700.0)).color(t.on_accent)),
        )
        .child(text("Lectica").font(ty::base(700.0)).color(t.text_primary));

    let mut nav = col()
        .role("navigation")
        .label("Primary views")
        .px(space::S2)
        .gap(2.0);
    for view in View::ALL {
        nav = nav.child(nav_item(s, t, view));
    }

    col()
        .key("sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .fill(t.bg_surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(brand)
        .child(nav)
        .child(el().grow(1.0))
        .child(utility_strip(s, t))
}

fn nav_item(s: &App, t: &Theme, view: View) -> El {
    let active = s.view == view;
    let g = match view {
        View::Schedule => Glyph::Calendar,
        View::Assignments => Glyph::CheckSquare,
        View::Changes => Glyph::Swap,
    };
    let ink = if active {
        t.text_primary
    } else {
        t.text_secondary
    };
    let mut item = row()
        .key(view.key())
        .role("link")
        .label(format!("{} (press {})", view.title(), view.shortcut()))
        .focusable(true)
        .h(36.0)
        .px(space::S3)
        .center_y()
        .gap(space::S3)
        .radius(radius::MD)
        .fill(if active {
            t.bg_elevated
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press(move |s: &mut App| s.set_view(view))
        .child(glyph(
            g,
            16.0,
            if active {
                t.accent_primary
            } else {
                t.text_secondary
            },
        ))
        .child(
            text(view.title())
                .font(ty::base(if active { 600.0 } else { 500.0 }))
                .color(ink)
                .grow(1.0),
        );
    if active {
        item = item.current(Current::Page).child(
            el().key("nav/active-bar")
                .pin(Some(0.0), Some(8.0), None, Some(8.0))
                .w(3.0)
                .radius(2.0)
                .fill(t.accent_primary),
        );
    }
    if view == View::Changes && s.high_priority_count() > 0 {
        // Unread high-priority changes: an amber dot (the tray's alert state), not a second number
        // next to the shortcut keycap.
        item = item.child(dot(7.0, t.status_changed).key("nav/alert"));
    }
    item.child(keycap(t, &view.shortcut().to_string()))
}

/// Sync status + manual refresh, settings and session status (DESIGN §6, bottom strip).
fn utility_strip(s: &App, t: &Theme) -> El {
    let sync_text = match s.last_sync {
        Some(at) => format!("Synced {}", timeline::clock(at)),
        None => "Not synced yet".to_owned(),
    };
    let sync = row()
        .px(space::S3)
        .h(36.0)
        .center_y()
        .gap(space::S2)
        .child(dot(6.0, t.status_added))
        .child(
            text(sync_text.clone())
                .key("sync/status")
                .font(ty::sm(500.0))
                .color(t.text_secondary)
                .grow(1.0),
        )
        .child(
            icon_button(t, "sync/refresh", "Sync now (R)", Glyph::Refresh, 28.0)
                .on_press(|s: &mut App| s.request_sync()),
        );

    let settings = row()
        .key("settings")
        .role("button")
        .label("Settings")
        .focusable(true)
        .mx(space::S2)
        .px(space::S3)
        .h(32.0)
        .center_y()
        .gap(space::S3)
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .child(glyph(Glyph::Sliders, 15.0, t.text_secondary))
        .child(text("Settings").font(ty::sm(500.0)).color(t.text_secondary));

    let (session_label, session_ink, session_dot) = match s.session {
        Session::Active => (
            "Signed in · session active",
            t.text_secondary,
            t.status_added,
        ),
        Session::Expired => (
            "Session expired · sign in",
            t.status_changed,
            t.status_changed,
        ),
    };
    let session = row()
        .key("session")
        .role("button")
        .label(match s.session {
            Session::Active => "Session active",
            Session::Expired => "Session expired. Sign in again",
        })
        .focusable(true)
        .mx(space::S2)
        .px(space::S3)
        .h(32.0)
        .center_y()
        .gap(space::S3)
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            if s.session == Session::Expired {
                s.open_login();
                tx.focus_when_shown("login/username", false);
            }
        })
        .child(dot(6.0, session_dot))
        .child(text(session_label).font(ty::xs(500.0)).color(session_ink));

    col()
        .py(space::S2)
        .gap(2.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border_subtle)
        .child(sync)
        .child(settings)
        .child(session)
}

/// The 48 px context bar: view title on the left, view-specific controls on the right.
pub fn topbar(s: &App, t: &Theme) -> El {
    let title = match (s.view, s.mode) {
        (View::Schedule, Mode::Week) => timeline::week_title(s.anchor),
        (View::Schedule, Mode::Day) => timeline::day_title(s.anchor),
        (view, _) => view.title().to_owned(),
    };
    let mut left = row().center_y().gap(space::S3).child(
        text(title)
            .key("topbar/title")
            .role("heading")
            .font(ty::lg(650.0))
            .color(t.text_primary),
    );
    let mut right = row().center_y().gap(space::S4);
    match s.view {
        View::Schedule => {
            if s.mode == Mode::Day {
                left = left.child(
                    text(format!("Week {}", timeline::iso_week(s.anchor)))
                        .key("topbar/week")
                        .font(ty::sm(500.0))
                        .color(t.text_secondary),
                );
            }
            right = right
                .child(segmented(
                    t,
                    "Schedule range",
                    vec![
                        segment(t, "mode/week", "Week", s.mode == Mode::Week)
                            .on_press(|s: &mut App| s.set_mode(Mode::Week)),
                        segment(t, "mode/day", "Day", s.mode == Mode::Day)
                            .on_press(|s: &mut App| s.set_mode(Mode::Day)),
                    ],
                ))
                .child(period_selector(s, t));
        }
        View::Changes => {
            right = right.child(
                text(format!(
                    "{} high priority · {} total",
                    s.high_priority_count(),
                    s.changes.len()
                ))
                .font(ty::sm(500.0))
                .color(t.text_secondary),
            );
        }
        View::Assignments => {}
    }
    row()
        .key("topbar")
        .w_full()
        .h(TOPBAR_H)
        .px(space::S6)
        .center_y()
        .justify_between()
        .fill(t.bg_base)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.border_subtle)
        .child(left)
        .child(right)
}

/// `<` · Today · `>`.
fn period_selector(s: &App, t: &Theme) -> El {
    let unit = match s.mode {
        Mode::Week => "week",
        Mode::Day => "day",
    };
    let on_today = s.is_on_today();
    let today = row()
        .key("period/today")
        .role("button")
        .label("Jump to today (T)")
        .focusable(true)
        .h(28.0)
        .px(space::S3)
        .center()
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press(|s: &mut App| s.go_today())
        .child(text("Today").font(ty::sm(600.0)).color(if on_today {
            t.text_secondary
        } else {
            t.text_primary
        }));
    row()
        .key("topbar/period")
        .center_y()
        .gap(2.0)
        .padding(2.0)
        .radius(radius::MD + 2.0)
        .border(1.0, t.border_subtle)
        .child(
            icon_button(
                t,
                "period/prev",
                &format!("Previous {unit} (Left)"),
                Glyph::ChevronLeft,
                28.0,
            )
            .on_press(|s: &mut App| s.step(-1)),
        )
        .child(today)
        .child(
            icon_button(
                t,
                "period/next",
                &format!("Next {unit} (Right)"),
                Glyph::ChevronRight,
                28.0,
            )
            .on_press(|s: &mut App| s.step(1)),
        )
}
