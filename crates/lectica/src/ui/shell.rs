//! App shell (DESIGN §6): 200 px sidebar with the primary views and a utility strip, a 48 px
//! top context bar, and the content area. All wording comes from the message catalogs.

use super::date_picker;
use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, dot, glyph, icon_button, keycap, segment, segmented};
use crate::app::{App, Mode, Session, SyncStatus, View};
use crate::i18n::{self, k};
use crate::timeline;
use rune::{Color, Current, El, Haptic, ImpactStrength, LiveRegion, Tx, col, el, row, text};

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
    let letter = i18n::APP_NAME.chars().next().unwrap_or('L');
    row()
        .size(24.0, 24.0)
        .center()
        .radius(7.0)
        .fill(t.accent_solid)
        .child(
            text(letter.to_string())
                .font(ty::base(700.0))
                .color(t.on_accent),
        )
}

pub fn sidebar(s: &App, t: &Theme, compact: bool) -> El {
    let tr = s.tr();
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
            .child(
                text(i18n::APP_NAME)
                    .font(ty::base(700.0))
                    .color(t.text_primary),
            )
    };

    let mut nav = col()
        .role("navigation")
        .label(i18n::t(tr, k::NAV_PRIMARY_VIEWS))
        .px(space::S2)
        .gap(2.0);
    for view in View::ALL {
        nav = nav.child(nav_item(s, t, view, rail));
    }
    // Settings is not a numbered view: it sits under the navigation, apart from both the
    // numbered views and the sync and session footer.
    let settings = col()
        .key("sidebar/settings")
        .px(space::S2)
        .pt(space::S2)
        .child(
            el().key("sidebar/settings-rule")
                .a11y_hidden()
                .h(1.0)
                .mx(space::S2)
                .mb(space::S2)
                .fill(t.border_subtle),
        )
        .child(settings_item(s, t, rail));

    col()
        .key("sidebar")
        .w(sidebar_width(rail))
        .h_full()
        .fill(t.bg_surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
        .child(brand)
        .child(nav)
        .child(settings)
        .child(el().grow(1.0))
        .child(footer(s, t, rail, compact))
}

pub(super) fn nav_glyph(view: View) -> Glyph {
    match view {
        View::Dashboard => Glyph::Grid,
        View::Schedule => Glyph::Calendar,
        View::Assignments => Glyph::CheckSquare,
        View::Homework => Glyph::Book,
        View::Changes => Glyph::Swap,
        View::Absence => Glyph::PieChart,
        View::Grades => Glyph::GraduationCap,
        View::Settings => Glyph::Sliders,
    }
}

fn nav_item(s: &App, t: &Theme, view: View, rail: bool) -> El {
    let tr = s.tr();
    let active = s.view == view;
    let ink = if active {
        t.text_primary
    } else {
        t.text_secondary
    };
    let key_hint = view.shortcut().map(|c| c.to_string()).unwrap_or_default();
    let alerts = if view == View::Changes {
        // Unread only: the dot matches the tray's alert state and clears when the Changes
        // feed has been viewed.
        s.unseen_high_priority_count()
    } else {
        0
    };
    // The amber dot is a visual hint only; the name carries the same fact in words.
    let view_name = i18n::t(tr, view.title_key());
    let title = if alerts > 0 {
        i18n::fmt(
            tr,
            k::NAV_ITEM_ALERTS,
            &[("view", &view_name), ("count", &alerts), ("key", &key_hint)],
        )
    } else {
        i18n::fmt(tr, k::NAV_ITEM, &[("view", &view_name), ("key", &key_hint)])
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
            text(i18n::t(tr, view.nav_key()))
                .font(ty::base(if active { 600.0 } else { 500.0 }))
                .color(ink)
                .grow(1.0),
        );
    }
    if active {
        item = item.current(Current::Page).child(active_bar(t));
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

/// The accent bar on the leading edge of the current page's entry.
fn active_bar(t: &Theme) -> El {
    el().key("nav/active-bar")
        .pin(Some(0.0), Some(8.0), None, Some(8.0))
        .w(3.0)
        .radius(2.0)
        .fill(t.accent_primary)
}

/// Settings, under the numbered views: the same shape as a view's entry, without a number.
fn settings_item(s: &App, t: &Theme, rail: bool) -> El {
    let tr = s.tr();
    let active = s.view == View::Settings;
    let label = i18n::t(tr, k::VIEW_SETTINGS);
    let mut item = row()
        .key("settings")
        .role("button")
        .label(label.clone())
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
        .on_press(|s: &mut App| s.open_settings())
        .child(glyph(
            Glyph::Sliders,
            16.0,
            if active {
                t.accent_primary
            } else {
                t.text_secondary
            },
        ));
    item = if rail {
        item.w_full().center().help(label.clone())
    } else {
        item.px(space::S3).center_y().gap(space::S3).child(
            text(label)
                .font(ty::base(if active { 600.0 } else { 500.0 }))
                .color(if active {
                    t.text_primary
                } else {
                    t.text_secondary
                })
                .grow(1.0),
        )
    };
    if active {
        item = item.current(Current::Page).child(active_bar(t));
    }
    item
}

/// A full-width icon-only row for the rail's footer; the label is its tooltip.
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

/// The sync state's text, glyph and colours: a tick when the last sync went through, the
/// refresh arrows in the accent while one runs, a warning when it failed or is paused. It is
/// deliberately unlike the session row below it (no dot, no button shape).
fn sync_state(s: &App, t: &Theme) -> (String, Glyph, Color) {
    let tr = s.tr();
    let text = match s.last_sync {
        Some(at) => i18n::fmt(tr, k::SYNC_SYNCED, &[("time", &timeline::clock(at))]),
        None => i18n::t(tr, k::SYNC_NEVER),
    };
    match s.sync_status {
        SyncStatus::Syncing => (
            i18n::t(tr, k::SYNC_SYNCING),
            Glyph::Refresh,
            t.accent_primary,
        ),
        SyncStatus::Failed | SyncStatus::Paused => (text, Glyph::Alert, t.status_changed_text),
        SyncStatus::Idle if s.last_sync.is_none() => (text, Glyph::Clock, t.text_secondary),
        SyncStatus::Idle => (text, Glyph::CheckCircle, t.status_added_text),
    }
}

/// The footer layer under the navigation: the sync state with its refresh button, then the
/// session (Log out, or Sign in again once the session is gone), then the collapse toggle. It has
/// its own fill and a rule above it, so it reads as a separate layer from the views. On the rail
/// every row is an icon whose tooltip is its label.
fn footer(s: &App, t: &Theme, rail: bool, compact: bool) -> El {
    let tr = s.tr();
    let (sync_text, sync_glyph, sync_ink) = sync_state(s, t);
    let toggle_label = if rail {
        i18n::t(tr, k::SIDEBAR_EXPAND)
    } else {
        i18n::t(tr, k::SIDEBAR_COLLAPSE)
    };
    let toggle_glyph = if rail {
        Glyph::SidebarExpand
    } else {
        Glyph::SidebarCollapse
    };
    let signed_in = s.session == Session::Active;
    let (session_label, session_a11y) = match s.session {
        Session::Active => (
            i18n::t(tr, k::SIDEBAR_LOG_OUT),
            i18n::t(tr, k::SIDEBAR_LOG_OUT_A11Y),
        ),
        Session::Expired => (
            i18n::t(tr, k::SESSION_EXPIRED),
            i18n::t(tr, k::SESSION_A11Y_EXPIRED),
        ),
        Session::SignedOut => (
            i18n::t(tr, k::SESSION_SIGNED_OUT),
            i18n::t(tr, k::SESSION_A11Y_SIGNED_OUT),
        ),
    };
    let (session_glyph, session_ink) = if signed_in {
        (Glyph::LogOut, t.text_secondary)
    } else {
        (Glyph::Alert, t.status_changed_text)
    };
    let session_key = if signed_in { "logout" } else { "session" };
    let on_session = move |s: &mut App, tx: &mut Tx| {
        if s.session == Session::Active {
            s.ask_logout();
            tx.focus_when_shown("logout/cancel", false);
        } else {
            open_login_if_signed_out(s, tx);
        }
    };

    let layer = col()
        .key("sidebar/footer")
        .role("group")
        .label(i18n::t(tr, k::SIDEBAR_FOOTER))
        .w_full()
        .py(space::S2)
        .gap(2.0)
        .fill(t.bg_base.mix(t.bg_surface, 0.5))
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border_subtle);

    if rail {
        let sync = rail_button(
            t,
            "sync/refresh",
            &i18n::t(tr, k::SYNC_NOW),
            sync_glyph,
            sync_ink,
        )
        .help(i18n::fmt(tr, k::SYNC_HELP, &[("status", &sync_text)]))
        .on_press(|s: &mut App| s.request_sync());
        return layer
            .px(space::S2)
            .child(sync)
            .child(
                rail_button(t, session_key, &session_label, session_glyph, session_ink)
                    .label(session_a11y)
                    .on_press_tx(on_session),
            )
            .children((!compact).then(|| {
                rail_button(
                    t,
                    "sidebar/toggle",
                    &toggle_label,
                    toggle_glyph,
                    t.text_secondary,
                )
                .on_press_tx(toggle_sidebar)
            }));
    }

    // Sync: a status line (tick, time) with the refresh button at its end. A long status
    // ("Nutarterneqartoq 10:12") wraps onto a second line instead of running under the button.
    let sync = row()
        .key("sync")
        .px(space::S3)
        .min_h(36.0)
        .center_y()
        .gap(space::S2)
        .child(el().a11y_hidden().child(glyph(sync_glyph, 14.0, sync_ink)))
        .child(
            text(sync_text)
                .key("sync/status")
                .role("status")
                .font(ty::sm(500.0))
                .color(t.text_secondary)
                .wrap()
                .max_lines(3)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            icon_button(
                t,
                "sync/refresh",
                &i18n::t(tr, k::SYNC_NOW),
                Glyph::Refresh,
                28.0,
            )
            .on_press(|s: &mut App| s.request_sync()),
        );

    // Session: an outlined action, so it reads as something to press rather than a state.
    let session = row()
        .key(session_key)
        .role("button")
        .label(session_a11y)
        .focusable(true)
        .mx(space::S2)
        .px(space::S3)
        .h(32.0)
        .center_y()
        .gap(space::S3)
        .radius(radius::MD)
        .border(
            1.0,
            if signed_in {
                t.border_subtle
            } else {
                t.status_changed.alpha(0.5)
            },
        )
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press_tx(on_session)
        .child(glyph(session_glyph, 15.0, session_ink))
        .child(
            text(session_label)
                .font(ty::sm(600.0))
                .color(if signed_in {
                    t.text_primary
                } else {
                    t.status_changed_text
                })
                .grow(1.0)
                .min_w(0.0),
        );

    let collapse = row()
        .key("sidebar/toggle")
        .role("button")
        .label(toggle_label.clone())
        .focusable(true)
        .mx(space::S2)
        .mt(space::S1)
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

    layer.child(sync).child(session).child(collapse)
}

/// The 48 px context bar: view title on the left, view-specific controls on the right.
/// `narrow`: stack the title above the controls. `phone`: the phone layout (`ui::phone`), where
/// Settings is a tab (no Back button) and the sync button lives here instead of the sidebar.
pub fn topbar(s: &App, t: &Theme, narrow: bool, phone: bool) -> El {
    let tr = s.tr();
    let title = match (s.view, s.mode) {
        (View::Schedule, Mode::Week) => timeline::week_title(tr, s.anchor),
        (View::Schedule, Mode::Day) => timeline::day_title(tr, s.anchor),
        (view, _) => i18n::t(tr, view.title_key()),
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
    let has_controls = match s.view {
        View::Schedule | View::Changes => true,
        View::Settings => !phone,
        View::Dashboard | View::Assignments | View::Homework | View::Absence | View::Grades => {
            false
        }
    };
    match s.view {
        View::Schedule => {
            if s.mode == Mode::Day {
                left = left.child(
                    text(i18n::fmt(
                        tr,
                        k::WEEK_SHORT,
                        &[("week", &timeline::iso_week(s.anchor))],
                    ))
                    .key("topbar/week")
                    .font(ty::sm(500.0))
                    .color(t.text_secondary),
                );
            }
            right = right
                .child(segmented(
                    t,
                    &i18n::t(tr, k::SCHEDULE_RANGE),
                    vec![
                        segment(
                            t,
                            "mode/week",
                            &i18n::t(tr, k::MODE_WEEK),
                            s.mode == Mode::Week,
                        )
                        .on_press(|s: &mut App| s.set_mode(Mode::Week)),
                        segment(
                            t,
                            "mode/day",
                            &i18n::t(tr, k::MODE_DAY),
                            s.mode == Mode::Day,
                        )
                        .on_press(|s: &mut App| s.set_mode(Mode::Day)),
                    ],
                ))
                .child(period_selector(s, t));
        }
        View::Changes => {
            right = right.child(
                text(i18n::fmt(
                    tr,
                    k::CHANGES_COUNTS,
                    &[
                        ("high", &s.high_priority_count()),
                        ("total", &s.changes.len()),
                    ],
                ))
                .font(ty::sm(500.0))
                .color(t.text_secondary),
            );
        }
        View::Dashboard => {
            // Today's date beside the title: the dashboard is about today.
            left = left.child(
                text(timeline::day_title(tr, s.now.date()))
                    .key("topbar/today")
                    .font(ty::sm(500.0))
                    .color(t.text_secondary),
            );
        }
        View::Assignments | View::Homework | View::Absence | View::Grades => {}
        View::Settings if phone => {}
        View::Settings => {
            right = right.child(
                row()
                    .key("settings/back")
                    .role("button")
                    .label(i18n::t(tr, k::BACK_A11Y))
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
                    .child(
                        text(i18n::t(tr, k::BACK_LABEL))
                            .font(ty::sm(600.0))
                            .color(t.text_primary),
                    )
                    .child(keycap(t, "Esc")),
            );
        }
    }
    if narrow {
        let title_row = if phone {
            // While a sync runs the button turns accent and a bar lines the foot of the top
            // bar, as Android's swipe-to-refresh indicator would.
            let syncing = s.sync_status == SyncStatus::Syncing;
            let sync = row()
                .key("sync/refresh")
                .role("button")
                .label(i18n::t(tr, k::PHONE_SYNC))
                .busy(syncing)
                .focusable(true)
                .size(44.0, 44.0)
                .center()
                .radius(22.0)
                .fill(if syncing {
                    t.accent_primary.alpha(0.16)
                } else {
                    Color::TRANSPARENT
                })
                .press_fill(t.bg_elevated)
                .child(glyph(
                    Glyph::Refresh,
                    22.0,
                    if syncing {
                        t.accent_primary
                    } else {
                        t.text_secondary
                    },
                ))
                .on_press_tx(|s: &mut App, tx: &mut Tx| {
                    tx.haptic(Haptic::Impact(ImpactStrength::Light));
                    s.request_sync();
                });
            row()
                .w_full()
                .center_y()
                .gap(space::S2)
                .child(left.grow(1.0).min_w(0.0))
                .child(super::palette::open_button(s, t))
                .child(sync)
        } else {
            left
        };
        return col()
            .key("topbar")
            .role("banner")
            .w_full()
            .px(space::S4)
            .py(space::S3)
            .gap(space::S2)
            .fill(t.bg_base)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
            .child(title_row)
            .children(has_controls.then(|| right.wrap()))
            .children((s.sync_status == SyncStatus::Syncing).then(|| {
                el().key("sync/bar")
                    .a11y_hidden()
                    .pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(2.0)
                    .fill(t.accent_primary)
            }));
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
    let tr = s.tr();
    let unit = match s.mode {
        Mode::Week => i18n::t(tr, k::UNIT_WEEK),
        Mode::Day => i18n::t(tr, k::UNIT_DAY),
    };
    let on_today = s.is_on_today();
    let today = row()
        .key("period/today")
        .role("button")
        .label(i18n::t(tr, k::PERIOD_TODAY_LABEL))
        .focusable(true)
        .h(28.0)
        .px(space::S3)
        .center()
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press(|s: &mut App| s.go_today())
        .child(
            text(i18n::t(tr, k::PERIOD_TODAY))
                .font(ty::sm(600.0))
                .color(if on_today {
                    t.text_secondary
                } else {
                    t.text_primary
                }),
        );
    row()
        .key("topbar/period")
        .role("group")
        .label(i18n::fmt(tr, k::PERIOD_CHANGE, &[("unit", &unit)]))
        .center_y()
        .gap(2.0)
        .padding(2.0)
        .radius(radius::MD + 2.0)
        .border(1.0, t.border_subtle)
        .child(
            icon_button(
                t,
                "period/prev",
                &i18n::fmt(tr, k::PERIOD_PREV, &[("unit", &unit)]),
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
                &i18n::fmt(tr, k::PERIOD_NEXT, &[("unit", &unit)]),
                Glyph::ChevronRight,
                28.0,
            )
            .on_press(|s: &mut App| s.step(1)),
        )
        .child(date_picker::trigger(s, t))
}
