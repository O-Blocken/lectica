//! App shell (DESIGN §6): 200 px sidebar with the primary views and a utility strip, a 48 px
//! top context bar, and the content area.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, dot, glyph, icon_button, keycap, segment, segmented};
use crate::app::{App, Mode, Session, View};
use crate::timeline;
use rune::{Color, Current, El, LiveRegion, Tx, col, el, row, text};

pub const SIDEBAR_W: f32 = 200.0;
/// The collapsed icon rail (DESIGN §6).
pub const RAIL_W: f32 = 56.0;
pub const TOPBAR_H: f32 = 48.0;

/// Below this layout width (in view points, so a larger OS text size reaches it sooner) the
/// sidebar folds into the rail whatever the setting says, and the rail's collapse toggle goes:
/// there is no room to expand it, and a control that does nothing is worse than none.
pub const COMPACT_W: f32 = 760.0;

/// Width of the sidebar: the rail when collapsed by choice or by lack of room.
pub fn sidebar_width(rail: bool) -> f32 {
    if rail { RAIL_W } else { SIDEBAR_W }
}

fn brand_tile(t: &Theme) -> El {
    row()
        .size(24.0, 24.0)
        .center()
        .radius(7.0)
        .fill(t.accent_solid)
        .child(text("L").font(ty::base(700.0)).color(t.on_accent))
}

pub fn sidebar(s: &App, t: &Theme, compact: bool) -> El {
    let rail = s.settings.sidebar_collapsed || compact;
    let brand = if rail {
        row()
            .key("sidebar/brand")
            .w_full()
            .h(TOPBAR_H)
            .center()
            .child(brand_tile(t))
    } else {
        row()
            .key("sidebar/brand")
            .px(space::S4)
            .h(TOPBAR_H)
            .center_y()
            .gap(space::S3)
            .child(brand_tile(t))
            .child(text("Lectica").font(ty::base(700.0)).color(t.text_primary))
    };

    let mut nav = col()
        .role("navigation")
        .label("Primary views")
        .px(space::S2)
        .gap(2.0);
    for view in View::ALL {
        nav = nav.child(nav_item(s, t, view, rail));
    }

    col()
        .key("sidebar")
        .w(sidebar_width(rail))
        .h_full()
        .fill(t.bg_surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(brand)
        .child(nav)
        .child(el().grow(1.0))
        .child(utility_strip(s, t, rail, compact))
}

fn nav_glyph(view: View) -> Glyph {
    match view {
        View::Schedule => Glyph::Calendar,
        View::Assignments => Glyph::CheckSquare,
        View::Changes => Glyph::Swap,
        View::Settings => Glyph::Sliders,
    }
}

fn nav_item(s: &App, t: &Theme, view: View, rail: bool) -> El {
    let active = s.view == view;
    let ink = if active {
        t.text_primary
    } else {
        t.text_secondary
    };
    let key_hint = view.shortcut().map(|c| c.to_string()).unwrap_or_default();
    let alerts = if view == View::Changes {
        s.high_priority_count()
    } else {
        0
    };
    // The amber dot is a visual hint only; the name carries the same fact in words.
    let title = if alerts > 0 {
        format!(
            "{}, {alerts} high priority (press {key_hint})",
            view.title()
        )
    } else {
        format!("{} (press {key_hint})", view.title())
    };
    let mut item = row()
        .key(view.key())
        .role("link")
        .label(title.clone())
        .focusable(true)
        .h(36.0)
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
            nav_glyph(view),
            16.0,
            if active {
                t.accent_primary
            } else {
                t.text_secondary
            },
        ));
    if rail {
        // Icon only: the tooltip carries the name and the shortcut.
        item = item.w_full().center().help(title);
    } else {
        item = item.px(space::S3).center_y().gap(space::S3).child(
            text(view.title())
                .font(ty::base(if active { 600.0 } else { 500.0 }))
                .color(ink)
                .grow(1.0),
        );
    }
    if active {
        item = item.current(Current::Page).child(
            el().key("nav/active-bar")
                .pin(Some(0.0), Some(8.0), None, Some(8.0))
                .w(3.0)
                .radius(2.0)
                .fill(t.accent_primary),
        );
    }
    if alerts > 0 {
        // Unread high-priority changes: an amber dot (the tray's alert state), not a second number
        // next to the shortcut keycap.
        let alert = dot(7.0, t.status_changed).key("nav/alert");
        item = item.child(if rail {
            alert.pin(None, Some(6.0), Some(10.0), None)
        } else {
            alert
        });
    }
    if rail {
        item
    } else {
        item.child(keycap(t, &key_hint))
    }
}

/// A full-width icon-only row for the rail's utility strip; the label is its tooltip.
fn rail_button(t: &Theme, key: &str, label: &str, g: Glyph, ink: Color) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .w_full()
        .h(32.0)
        .center()
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .child(glyph(g, 15.0, ink))
}

/// Marks `item` as the current page of its navigation context when `on`.
fn mark_current(item: El, on: bool) -> El {
    if on {
        item.current(Current::Page)
    } else {
        item
    }
}

/// Collapse or expand. The labels swap at once, so the width must not spring behind them.
fn toggle_sidebar(s: &mut App, tx: &mut Tx) {
    s.toggle_sidebar();
    tx.instant();
}

fn open_login_if_signed_out(s: &mut App, tx: &mut Tx) {
    if s.session != Session::Active {
        s.open_login();
        tx.focus_when_shown("login/username", false);
    }
}

/// Sync status + manual refresh, settings and session status (DESIGN §6, bottom strip), plus the
/// collapse toggle. On the rail every row is an icon whose tooltip is its label.
fn utility_strip(s: &App, t: &Theme, rail: bool, compact: bool) -> El {
    let sync_text = match s.last_sync {
        Some(at) => format!("Synced {}", timeline::clock(at)),
        None => "Not synced yet".to_owned(),
    };
    let settings_active = s.view == View::Settings;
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
        Session::SignedOut => ("Signed out · sign in", t.text_secondary, t.status_changed),
    };
    let session_a11y = match s.session {
        Session::Active => "Session active",
        Session::Expired => "Session expired. Sign in again",
        Session::SignedOut => "Signed out. Sign in again",
    };
    let toggle_label = if rail {
        "Expand sidebar"
    } else {
        "Collapse sidebar"
    };
    let toggle_glyph = if rail {
        Glyph::SidebarExpand
    } else {
        Glyph::SidebarCollapse
    };
    let selected_fill = if settings_active {
        t.bg_elevated
    } else {
        Color::TRANSPARENT
    };

    let strip = col()
        .py(space::S2)
        .gap(2.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border_subtle);

    if rail {
        let sync = row()
            .key("sync/refresh")
            .role("button")
            .label("Sync now (R)")
            .help(format!("{sync_text}. Sync now (R)"))
            .focusable(true)
            .w_full()
            .h(32.0)
            .center()
            .radius(radius::MD)
            .hover_fill(t.bg_elevated)
            .press_fill(t.border_subtle)
            .on_press(|s: &mut App| s.request_sync())
            .child(glyph(Glyph::Refresh, 15.0, t.text_secondary))
            .child(dot(6.0, t.status_added).pin(None, Some(5.0), Some(10.0), None));
        return strip
            .px(space::S2)
            .child(sync)
            .child(
                mark_current(
                    rail_button(t, "settings", "Settings", Glyph::Sliders, t.text_secondary),
                    settings_active,
                )
                .fill(selected_fill)
                .on_press(|s: &mut App| s.open_settings()),
            )
            .child(
                rail_button(
                    t,
                    "session",
                    session_label,
                    if s.session == Session::Active {
                        Glyph::User
                    } else {
                        Glyph::Alert
                    },
                    session_ink,
                )
                .label(session_a11y)
                .on_press_tx(open_login_if_signed_out)
                .child(dot(6.0, session_dot).pin(
                    None,
                    Some(5.0),
                    Some(10.0),
                    None,
                )),
            )
            .children((!compact).then(|| {
                rail_button(
                    t,
                    "sidebar/toggle",
                    toggle_label,
                    toggle_glyph,
                    t.text_secondary,
                )
                .on_press_tx(toggle_sidebar)
            }));
    }

    let sync = row()
        .px(space::S3)
        .h(36.0)
        .center_y()
        .gap(space::S2)
        .child(dot(6.0, t.status_added))
        .child(
            text(sync_text)
                .key("sync/status")
                .role("status")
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
        .fill(selected_fill)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press(|s: &mut App| s.open_settings())
        .child(glyph(Glyph::Sliders, 15.0, t.text_secondary))
        .child(text("Settings").font(ty::sm(500.0)).color(t.text_secondary));
    let settings = mark_current(settings, settings_active);

    let session = row()
        .key("session")
        .role("button")
        .label(session_a11y)
        .focusable(true)
        .mx(space::S2)
        .px(space::S3)
        .h(32.0)
        .center_y()
        .gap(space::S3)
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press_tx(open_login_if_signed_out)
        .child(dot(6.0, session_dot))
        .child(text(session_label).font(ty::xs(500.0)).color(session_ink));

    let collapse = row()
        .key("sidebar/toggle")
        .role("button")
        .label(toggle_label)
        .focusable(true)
        .mx(space::S2)
        .px(space::S3)
        .h(32.0)
        .center_y()
        .gap(space::S3)
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press_tx(toggle_sidebar)
        .child(glyph(toggle_glyph, 15.0, t.text_secondary))
        .child(
            text(toggle_label)
                .font(ty::sm(500.0))
                .color(t.text_secondary),
        );

    strip
        .child(sync)
        .child(settings)
        .child(session)
        .child(collapse)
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
            .level(1)
            // A new week, day or view changes the title: say it, as the focus stays put.
            .live_region(LiveRegion::Polite)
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
        View::Settings => {
            right = right.child(
                row()
                    .key("settings/back")
                    .role("button")
                    .label("Back (Esc)")
                    .focusable(true)
                    .h(28.0)
                    .px(space::S3)
                    .center_y()
                    .gap(space::S2)
                    .radius(radius::MD)
                    .border(1.0, t.border_subtle)
                    .hover_fill(t.bg_elevated)
                    .press_fill(t.border_subtle)
                    .on_press(|s: &mut App| s.close_settings())
                    .child(glyph(Glyph::ChevronLeft, 14.0, t.text_secondary))
                    .child(text("Back").font(ty::sm(600.0)).color(t.text_primary))
                    .child(keycap(t, "Esc")),
            );
        }
    }
    row()
        .key("topbar")
        .role("banner")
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
        .role("group")
        .label(format!("Change {unit}"))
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
