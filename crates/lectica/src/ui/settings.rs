//! Settings view: notification pause, opt-in autostart, the interface language, the default
//! Week/Day mode, the session (Sign out) and an About block. The toggles flip fields of
//! `App::settings`; the backend persists them and applies their side effects. All wording
//! comes from the message catalogs.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{
    ButtonKind, Glyph, button, button_icon, dot, eyebrow, glyph, rule, segment, segmented_keyed,
    toggle_row,
};
use crate::app::{App, CalendarExport, MicrosoftStatus, Mode, Session};
use crate::backend::CalendarKind;
use crate::i18n::{self, I18n, k, p};
use crate::settings::{LanguagePref, ThemePref};
use rune::{Direction, El, LiveRegion, ScrollSpec, Tx, col, el, row, text};

const PAGE_W: f32 = 600.0;

/// The pause toggle's description names the kind of notification the platform shows.
const PAUSE_DESC: i18n::Key = if cfg!(target_os = "android") {
    k::SETTINGS_PAUSE_DESC_PHONE
} else {
    k::SETTINGS_PAUSE_DESC
};
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn settings(s: &App, t: &Theme, narrow: bool) -> El {
    let tr = s.tr();
    let mut page = col()
        .key("settings/page")
        .w_full()
        .max_w(PAGE_W)
        .px(if narrow { space::S4 } else { space::S6 })
        .py(if narrow { space::S4 } else { space::S6 })
        .gap(if narrow {
            space::S4 + space::S1
        } else {
            space::S6
        })
        .child(section(
            t,
            "notifications",
            &i18n::t(tr, k::SETTINGS_NOTIFICATIONS),
            vec![
                toggle_row(
                    t,
                    "settings/pause-notifications",
                    &i18n::t(tr, k::SETTINGS_PAUSE),
                    &i18n::t(tr, PAUSE_DESC),
                    s.settings.notifications_paused,
                    |s: &mut App| {
                        s.settings.notifications_paused = !s.settings.notifications_paused;
                    },
                ),
                toggle_row(
                    t,
                    "settings/notify-deadlines",
                    &i18n::t(tr, k::SETTINGS_NOTIFY_DEADLINES),
                    &i18n::t(tr, k::SETTINGS_NOTIFY_DEADLINES_DESC),
                    s.settings.notify_deadlines,
                    |s: &mut App| s.settings.notify_deadlines = !s.settings.notify_deadlines,
                ),
                toggle_row(
                    t,
                    "settings/notify-grades",
                    &i18n::t(tr, k::SETTINGS_NOTIFY_GRADES),
                    &i18n::t(tr, k::SETTINGS_NOTIFY_GRADES_DESC),
                    s.settings.notify_grades,
                    |s: &mut App| s.settings.notify_grades = !s.settings.notify_grades,
                ),
                toggle_row(
                    t,
                    "settings/notify-grade-values",
                    &i18n::t(tr, k::SETTINGS_NOTIFY_GRADE_VALUES),
                    &i18n::t(tr, k::SETTINGS_NOTIFY_GRADE_VALUES_DESC),
                    s.settings.notify_grade_values,
                    |s: &mut App| s.settings.notify_grade_values = !s.settings.notify_grade_values,
                ),
                toggle_row(
                    t,
                    "settings/notify-weekly",
                    &i18n::t(tr, k::SETTINGS_NOTIFY_WEEKLY),
                    &i18n::t(tr, k::SETTINGS_NOTIFY_WEEKLY_DESC),
                    s.settings.notify_weekly,
                    |s: &mut App| s.settings.notify_weekly = !s.settings.notify_weekly,
                ),
            ],
        ));
    // A phone has no login items: Android starts the background sync job on its own.
    if !cfg!(target_os = "android") {
        page = page.child(section(
            t,
            "startup",
            &i18n::t(tr, k::SETTINGS_STARTUP),
            vec![toggle_row(
                t,
                "settings/start-with-os",
                &i18n::t(tr, k::SETTINGS_START_WITH_OS),
                &i18n::t(tr, k::SETTINGS_START_WITH_OS_DESC),
                s.settings.start_with_os,
                |s: &mut App| s.settings.start_with_os = !s.settings.start_with_os,
            )],
        ));
    }
    if crate::lock::SUPPORTED {
        page = page.child(security_section(s, tr, t));
    }
    let mut page = page
        .child(section(
            t,
            "appearance",
            &i18n::t(tr, k::SETTINGS_THEME),
            vec![theme_row(s, tr, t, narrow)],
        ))
        .child(section(
            t,
            "language",
            &i18n::t(tr, k::SETTINGS_LANGUAGE),
            vec![language_row(s, tr, t, narrow)],
        ))
        .child(section(
            t,
            "schedule",
            &i18n::t(tr, k::VIEW_SCHEDULE),
            vec![toggle_row(
                t,
                "settings/week-view",
                &i18n::t(tr, k::SETTINGS_WEEK_VIEW),
                &i18n::t(tr, k::SETTINGS_WEEK_VIEW_DESC),
                s.settings.week_view,
                |s: &mut App| {
                    let week = !s.settings.week_view;
                    s.set_mode(if week { Mode::Week } else { Mode::Day });
                },
            )],
        ))
        .child(session_section(s, tr, t, narrow))
        .child(microsoft_section(s, tr, t, narrow));
    // Android has no file dialog for paths: the export is a desktop feature there. Rune picks
    // the renderer itself on Android, so the software-rendering switch is desktop-only too.
    if !cfg!(target_os = "android") {
        page = page
            .child(calendar_section(s, tr, t, narrow))
            .child(ai_section(s, tr, t))
            .child(graphics_section(s, tr, t));
    }
    let page = page.child(about_section(tr, t));

    col()
        .key("settings/view")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .child(page)
}

/// An eyebrow title over a bordered card of rows separated by hairlines. The `key` is
/// language-neutral (the title is not).
fn section(t: &Theme, key: &str, title: &str, rows: Vec<El>) -> El {
    let mut card = col()
        .key(format!("settings/section/{key}"))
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

/// System, then every catalog language in its own name (`locales.json` order): a one-Tab-stop
/// radio group that applies the language at once. The options sit under the description and
/// wrap onto more lines as the window narrows.
fn language_row(s: &App, tr: &I18n, t: &Theme, narrow: bool) -> El {
    let options = std::iter::once((
        LanguagePref::System,
        "settings/language/system".to_owned(),
        i18n::t(tr, k::SETTINGS_LANGUAGE_SYSTEM),
    ))
    .chain(tr.locales().iter().filter_map(|info| {
        let pref = LanguagePref::from_id(info.id())?;
        Some((
            pref,
            format!("settings/language/{}", info.id()),
            info.label().to_owned(),
        ))
    }));
    let label = i18n::t(tr, k::SETTINGS_LANGUAGE);
    let segments = options
        .map(|(pref, key, option)| {
            // Each name reads in its own direction (العربية inside an English page).
            segment(t, &key, &option, s.settings.language == pref)
                .dir(Direction::Auto)
                .on_press(move |s: &mut App| s.set_language(pref))
        })
        .collect();
    col()
        .key("settings/language-row")
        .w_full()
        .min_h(52.0)
        .px(space::S4)
        .py(space::S3)
        .gap(space::S3)
        .child(
            col()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(label.clone())
                        .font(ty::base(600.0))
                        .color(t.text_primary),
                )
                .child(
                    text(i18n::t(tr, k::SETTINGS_LANGUAGE_DESC))
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        )
        .child(
            segmented_keyed(t, "settings/language", &label, segments)
                .flex_wrap()
                .max_w(if narrow { f32::MAX } else { 560.0 }),
        )
}

/// Separate schedule and deadline exports share a polite status region.
fn calendar_section(s: &App, tr: &I18n, t: &Theme, narrow: bool) -> El {
    let info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(i18n::t(tr, k::SETTINGS_CALENDAR_EXPORT))
                .font(ty::base(600.0))
                .color(t.text_primary),
        )
        .child(
            text(i18n::t(tr, k::SETTINGS_CALENDAR_EXPORT_DESC))
                .font(ty::sm(400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    let action = button_icon(
        t,
        "settings/calendar-export",
        &i18n::t(tr, k::SETTINGS_CALENDAR_SAVE),
        ButtonKind::Ghost,
        Glyph::Calendar,
    )
    .border(1.0, t.border_subtle)
    .on_press_tx(|s: &mut App, tx: &mut Tx| s.export_calendar(tx, CalendarKind::Schedule));
    let mut rows = vec![action_row(narrow, info, action)];
    let description = text(i18n::t(tr, k::SETTINGS_CALENDAR_DEADLINES_DESC))
        .font(ty::sm(400.0))
        .color(t.text_secondary)
        .wrap();
    let action = button_icon(
        t,
        "settings/calendar-deadlines",
        &i18n::t(tr, k::SETTINGS_CALENDAR_DEADLINES),
        ButtonKind::Ghost,
        Glyph::Calendar,
    )
    .border(1.0, t.border_subtle)
    .on_press_tx(|s: &mut App, tx: &mut Tx| s.export_calendar(tx, CalendarKind::Deadlines));
    rows.push(action_row(
        narrow,
        col().grow(1.0).min_w(0.0).child(description),
        action,
    ));
    let outcome = match s.calendar_export {
        CalendarExport::Idle => None,
        CalendarExport::Saved(n) => Some((
            i18n::count(tr, p::SETTINGS_CALENDAR_SAVED, n as u64, &[]),
            t.text_primary,
        )),
        CalendarExport::Empty => Some((i18n::t(tr, k::SETTINGS_CALENDAR_EMPTY), t.text_primary)),
        CalendarExport::Failed => Some((i18n::t(tr, k::SETTINGS_CALENDAR_FAILED), t.text_primary)),
    };
    if let Some((message, ink)) = outcome {
        rows.push(
            el().px(space::S4).py(space::S3).child(
                text(message)
                    .key("settings/calendar-status")
                    .role("status")
                    .live_region(LiveRegion::Polite)
                    .font(ty::sm(500.0))
                    .color(ink)
                    .wrap(),
            ),
        );
    }
    section(t, "calendar", &i18n::t(tr, k::SETTINGS_CALENDAR), rows)
}

/// What `lectica-mcp` may show an AI assistant (desktop). Absence and grades are separate
/// switches, shown once access is on, because nothing is shared without it.
fn ai_section(s: &App, tr: &I18n, t: &Theme) -> El {
    let mut rows = vec![toggle_row(
        t,
        "settings/ai-access",
        &i18n::t(tr, k::SETTINGS_AI_ACCESS),
        &i18n::t(tr, k::SETTINGS_AI_ACCESS_DESC),
        s.settings.ai_access,
        |s: &mut App| s.settings.ai_access = !s.settings.ai_access,
    )];
    if s.settings.ai_access {
        rows.push(toggle_row(
            t,
            "settings/ai-absence",
            &i18n::t(tr, k::SETTINGS_AI_ABSENCE),
            &i18n::t(tr, k::SETTINGS_AI_ABSENCE_DESC),
            s.settings.ai_absence,
            |s: &mut App| s.settings.ai_absence = !s.settings.ai_absence,
        ));
        rows.push(toggle_row(
            t,
            "settings/ai-grades",
            &i18n::t(tr, k::SETTINGS_AI_GRADES),
            &i18n::t(tr, k::SETTINGS_AI_GRADES_DESC),
            s.settings.ai_grades,
            |s: &mut App| s.settings.ai_grades = !s.settings.ai_grades,
        ));
    }
    section(t, "ai", &i18n::t(tr, k::SETTINGS_AI), rows)
}

/// Software rendering (desktop). Rune reads it once at launch, so the description says it
/// applies from the next start.
fn graphics_section(s: &App, tr: &I18n, t: &Theme) -> El {
    section(
        t,
        "graphics",
        &i18n::t(tr, k::SETTINGS_GRAPHICS),
        vec![toggle_row(
            t,
            "settings/software-renderer",
            &i18n::t(tr, k::SETTINGS_SOFTWARE_RENDERER),
            &i18n::t(tr, k::SETTINGS_SOFTWARE_RENDERER_DESC),
            s.settings.software_renderer,
            |s: &mut App| s.settings.software_renderer = !s.settings.software_renderer,
        )],
    )
}

/// System, Dark or Light: a radio group that restyles the whole app at once.
fn theme_row(s: &App, tr: &I18n, t: &Theme, narrow: bool) -> El {
    let label = i18n::t(tr, k::SETTINGS_THEME);
    let segments = ThemePref::ALL
        .into_iter()
        .map(|pref| {
            let name = i18n::t(
                tr,
                match pref {
                    ThemePref::System => k::SETTINGS_THEME_SYSTEM,
                    ThemePref::Dark => k::SETTINGS_THEME_DARK,
                    ThemePref::Light => k::SETTINGS_THEME_LIGHT,
                },
            );
            segment(
                t,
                &format!("settings/theme/{}", pref.id()),
                &name,
                s.settings.theme == pref,
            )
            .on_press(move |s: &mut App| s.set_theme(pref))
        })
        .collect();
    // Three short options sit beside the text; a narrow screen stacks them under it.
    let layout = if narrow { col() } else { row().center_y() };
    layout
        .key("settings/theme-row")
        .w_full()
        .min_h(52.0)
        .px(space::S4)
        .py(space::S3)
        .gap(space::S3)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(label.clone())
                        .font(ty::base(600.0))
                        .color(t.text_primary),
                )
                .child(
                    text(i18n::t(tr, k::SETTINGS_THEME_DESC))
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        )
        .child(segmented_keyed(t, "settings/theme", &label, segments).flex_wrap())
}

/// The biometric app lock (Android). The toggle opens the system prompt before it turns on; a
/// failed attempt explains itself under the row.
fn security_section(s: &App, tr: &I18n, t: &Theme) -> El {
    let mut rows = vec![toggle_row(
        t,
        "settings/biometric-lock",
        &i18n::t(tr, k::SETTINGS_BIOMETRIC_LOCK),
        &i18n::t(tr, k::SETTINGS_BIOMETRIC_LOCK_DESC),
        s.settings.biometric_lock,
        |s: &mut App| s.toggle_biometric_lock(),
    )];
    if let Some(notice) = s.lock.settings_notice {
        let key = match notice {
            crate::lock::Notice::Unavailable => k::SETTINGS_BIOMETRIC_UNAVAILABLE,
            crate::lock::Notice::Failed => k::SETTINGS_BIOMETRIC_FAILED,
        };
        rows.push(
            el().px(space::S4).py(space::S3).child(
                text(i18n::t(tr, key))
                    .key("settings/biometric-notice")
                    .role("alert")
                    .font(ty::sm(500.0))
                    .color(t.text_primary)
                    .wrap(),
            ),
        );
    }
    section(t, "security", &i18n::t(tr, k::SETTINGS_SECURITY), rows)
}

fn session_section(s: &App, tr: &I18n, t: &Theme, narrow: bool) -> El {
    let (status, detail) = match s.session {
        Session::Active => (
            i18n::t(tr, k::SETTINGS_SESSION_ACTIVE),
            i18n::t(tr, k::SETTINGS_SESSION_ACTIVE_DESC),
        ),
        Session::Expired => (
            i18n::t(tr, k::SETTINGS_SESSION_EXPIRED),
            i18n::t(tr, k::SETTINGS_SESSION_EXPIRED_DESC),
        ),
        Session::SignedOut => (
            i18n::t(tr, k::SETTINGS_SESSION_SIGNED_OUT),
            i18n::t(tr, k::SETTINGS_SESSION_SIGNED_OUT_DESC),
        ),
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
    let sign_out = button(
        t,
        "settings/sign-out",
        &i18n::t(tr, k::SETTINGS_SIGN_OUT),
        ButtonKind::Ghost,
    )
    .border(1.0, t.border_subtle)
    .on_press_tx(|s: &mut App, tx: &mut Tx| {
        s.sign_out();
        tx.focus_when_shown("login/username", false);
    });
    section(
        t,
        "session",
        &i18n::t(tr, k::SETTINGS_SESSION),
        vec![action_row(narrow, info, sign_out)],
    )
}

/// A status with its one action: side by side, or on the phone layout the action under the
/// status at full width, so neither has to squeeze.
fn action_row(narrow: bool, info: El, action: El) -> El {
    let container = if narrow {
        col().gap(space::S3)
    } else {
        row().center_y().gap(space::S4)
    };
    container
        .w_full()
        .min_h(52.0)
        .px(space::S4)
        .py(space::S3)
        .child(info)
        .child(if narrow { action.w_full() } else { action })
}

/// The school Microsoft account behind assignments and homework: its state in words and one
/// action (Connect, Reconnect, Show code while a sign-in waits, Disconnect once connected).
fn microsoft_section(s: &App, tr: &I18n, t: &Theme, narrow: bool) -> El {
    let (status, detail, dot_color) = match (&s.microsoft, s.microsoft_expired) {
        (MicrosoftStatus::SignedIn, _) => (
            i18n::t(tr, k::SETTINGS_MS_CONNECTED),
            i18n::t(tr, k::SETTINGS_MS_CONNECTED_DESC),
            t.status_added,
        ),
        (MicrosoftStatus::AwaitingCode { .. }, _) => (
            i18n::t(tr, k::SETTINGS_MS_PENDING),
            i18n::t(tr, k::SETTINGS_MS_PENDING_DESC),
            t.status_changed,
        ),
        (MicrosoftStatus::SignedOut, true) => (
            i18n::t(tr, k::SETTINGS_MS_EXPIRED),
            i18n::t(tr, k::SETTINGS_MS_EXPIRED_DESC),
            t.status_changed,
        ),
        (MicrosoftStatus::SignedOut, false) => (
            i18n::t(tr, k::SETTINGS_MS_SIGNED_OUT),
            i18n::t(tr, k::SETTINGS_MS_SIGNED_OUT_DESC),
            t.text_secondary,
        ),
    };
    let action = match (&s.microsoft, s.microsoft_expired) {
        (MicrosoftStatus::SignedIn, _) => button(
            t,
            "settings/microsoft",
            &i18n::t(tr, k::SETTINGS_MS_DISCONNECT),
            ButtonKind::Ghost,
        )
        .label(i18n::t(tr, k::SETTINGS_MS_DISCONNECT_LABEL))
        .border(1.0, t.border_subtle)
        .on_press(|s: &mut App| s.disconnect_microsoft()),
        (MicrosoftStatus::AwaitingCode { .. }, _) => button(
            t,
            "settings/microsoft",
            &i18n::t(tr, k::SETTINGS_MS_SHOW_CODE),
            ButtonKind::Primary,
        )
        .label(i18n::t(tr, k::SETTINGS_MS_SHOW_CODE_LABEL))
        .on_press(|s: &mut App| s.show_microsoft_code()),
        (MicrosoftStatus::SignedOut, true) => button(
            t,
            "settings/microsoft",
            &i18n::t(tr, k::SETTINGS_MS_RECONNECT),
            ButtonKind::Primary,
        )
        .label(i18n::t(tr, k::SETTINGS_MS_RECONNECT_LABEL))
        .on_press(|s: &mut App| s.connect_microsoft()),
        (MicrosoftStatus::SignedOut, false) => button(
            t,
            "settings/microsoft",
            &i18n::t(tr, k::SETTINGS_MS_CONNECT),
            ButtonKind::Primary,
        )
        .label(i18n::t(tr, k::SETTINGS_MS_CONNECT_LABEL))
        .on_press(|s: &mut App| s.connect_microsoft()),
    };
    let info = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S3)
        .center_y()
        .child(glyph(Glyph::CheckSquare, 18.0, t.text_secondary))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(space::S2)
                        .center_y()
                        .child(dot(7.0, dot_color))
                        .child(
                            text(status)
                                .key("settings/microsoft-status")
                                .font(ty::base(600.0))
                                .color(t.text_primary),
                        ),
                )
                .child(
                    text(detail)
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        );
    section(
        t,
        "microsoft",
        &i18n::t(tr, k::SETTINGS_MICROSOFT),
        vec![action_row(narrow, info, action)],
    )
}

fn about_section(tr: &I18n, t: &Theme) -> El {
    let line = |label: String, value: &str, key: &str| {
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
        "about",
        &i18n::t(tr, k::SETTINGS_ABOUT),
        vec![
            line(
                i18n::t(tr, k::SETTINGS_VERSION),
                VERSION,
                "settings/version",
            ),
            line(
                i18n::t(tr, k::SETTINGS_LICENCE),
                "GPL-3.0",
                "settings/licence",
            ),
            row()
                .key("settings/disclaimer")
                .w_full()
                .px(space::S4)
                .py(space::S3)
                .gap(space::S3)
                .child(glyph(Glyph::Info, 16.0, t.text_secondary))
                .child(
                    text(i18n::t(tr, k::SETTINGS_DISCLAIMER))
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        ],
    )
}
