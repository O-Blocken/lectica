//! The "Connect your school Microsoft account" sheet: a modal dialog over the app shell that walks
//! the student through Microsoft's device-code sign-in (assignments and homework live in
//! Studica's Microsoft Teams app, a second sign-in next to MitID). It shows the code large and
//! copyable, opens Microsoft's page in the browser, counts the code's lifetime down on the render
//! thread (a [`LiveText`] updated from `poll`, so a tick rebuilds nothing), and names every
//! failure category with its next step. There is no password field anywhere: the student types
//! the code on Microsoft's own page.
//!
//! The sheet is derived from [`App`] state: [`App::ms_phase`] maps the Microsoft status, the last
//! error and whether the sheet is open to one [`Phase`]. All wording comes from the catalogs.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{
    ButtonKind, Glyph, button, button_icon, glyph, icon_button, number_disc, rule,
};
use crate::app::{App, MicrosoftStatus};
use crate::i18n::{self, I18n, k};
use crate::microsoft::MicrosoftSignInError;
use rune::tok::TextStyle;
use rune::{El, LiveRegion, LiveText, ScrollSpec, Tx, WakeKey, col, el, row, text};
use std::time::Duration;

/// Wake slot of the countdown's one-second cadence.
pub const WAKE: WakeKey = WakeKey::new(0x4d);
/// Width of the sheet's card.
pub const SHEET_W: f32 = 480.0;
/// Height of a phone's buttons: Android's 48 dp touch target.
const PHONE_BUTTON_H: f32 = 48.0;

/// What the open sheet shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for Microsoft to hand out a device code.
    Starting,
    /// The code is on screen and the backend polls for the student's approval.
    Code,
    /// Signed in.
    Connected,
    /// The sign-in failed in this category.
    Failed(MicrosoftSignInError),
}

impl Phase {
    /// The control that takes focus when the phase appears. A waiting phase never lands on
    /// Cancel: a second Enter would drop the sign-in.
    pub fn focus_target(self) -> &'static str {
        match self {
            Phase::Starting => "ms/close",
            Phase::Code => "ms/open",
            Phase::Connected => "ms/done",
            Phase::Failed(error) if retryable(error) => "ms/retry",
            Phase::Failed(_) => "ms/dismiss",
        }
    }
}

/// Whether another attempt can help: a school policy or a changed Teams app will not give way.
pub fn retryable(error: MicrosoftSignInError) -> bool {
    !matches!(
        error,
        MicrosoftSignInError::Blocked | MicrosoftSignInError::FunctionKey
    )
}

/// UI state of the sheet; the Microsoft session itself lives in `App::microsoft`.
pub struct MsPanel {
    /// The sheet is on screen. Closing it keeps a pending sign-in running; Cancel ends it.
    pub open: bool,
    /// The code was copied (the button says so until the phase changes).
    pub copied: bool,
    /// The browser could not be opened: the address is shown with a hint instead.
    pub open_failed: bool,
    /// The countdown line, rewritten from `poll` once a second without rebuilding the view.
    pub countdown: LiveText,
    /// Whether the countdown follows the render clock (off in fixed-clock scenes, which render
    /// the same frame every time).
    pub tick: bool,
    left0: i64,
    t0: Option<f64>,
    focus_seen: Option<Phase>,
}

impl MsPanel {
    pub fn new(tick: bool) -> MsPanel {
        MsPanel {
            open: false,
            copied: false,
            open_failed: false,
            countdown: LiveText::new(""),
            tick,
            left0: 0,
            t0: None,
            focus_seen: None,
        }
    }

    /// Starts counting `left` seconds down from the next tick.
    pub fn start_countdown(&mut self, tr: &I18n, left: i64) {
        self.left0 = left.max(0);
        self.t0 = None;
        self.show(tr, self.left0);
    }

    fn show(&self, tr: &I18n, left: i64) {
        self.countdown.set(countdown_sentence(tr, left));
    }

    /// One render-clock step: rewrites the countdown line and returns when the next whole second
    /// starts. Nothing is rebuilt.
    pub fn step(&mut self, tr: &I18n, t: f64) -> Duration {
        let t0 = *self.t0.get_or_insert(t);
        let since = (t - t0).max(0.0);
        let left = (self.left0 - since.floor() as i64).max(0);
        self.show(tr, left);
        Duration::from_secs_f64((1.0 - since.fract()).clamp(0.05, 1.0))
    }

    /// The focus the phase asks for, once per phase change (`None` when nothing changed).
    pub fn focus_for(&mut self, phase: Option<Phase>) -> Option<&'static str> {
        if self.focus_seen == phase {
            return None;
        }
        self.focus_seen = phase;
        phase.map(Phase::focus_target)
    }
}

/// `m:ss`; the countdown sets it with tabular figures so it does not shift each second.
pub fn clock(left: i64) -> String {
    format!("{}:{:02}", left / 60, left % 60)
}

fn countdown_sentence(tr: &I18n, left: i64) -> String {
    if left <= 0 {
        i18n::t(tr, k::MS_EXPIRED_NOW)
    } else {
        format!("{} {}", i18n::t(tr, k::MS_EXPIRES_IN), clock(left))
    }
}

/// Title and body of a failed sign-in, in words.
pub fn error_texts(tr: &I18n, error: MicrosoftSignInError) -> (String, String) {
    let (title, body) = match error {
        MicrosoftSignInError::Network => (k::MS_ERR_NETWORK_TITLE, k::MS_ERR_NETWORK_BODY),
        MicrosoftSignInError::Timeout => (k::MS_ERR_TIMEOUT_TITLE, k::MS_ERR_TIMEOUT_BODY),
        MicrosoftSignInError::Declined => (k::MS_ERR_DECLINED_TITLE, k::MS_ERR_DECLINED_BODY),
        // The user cancelled on purpose; the sheet never shows it, but a total match keeps a
        // future caller from a blank dialog.
        MicrosoftSignInError::Expired | MicrosoftSignInError::Cancelled => {
            (k::MS_ERR_EXPIRED_TITLE, k::MS_ERR_EXPIRED_BODY)
        }
        MicrosoftSignInError::Blocked => (k::MS_ERR_BLOCKED_TITLE, k::MS_ERR_BLOCKED_BODY),
        MicrosoftSignInError::FunctionKey => {
            (k::MS_ERR_FUNCTION_KEY_TITLE, k::MS_ERR_FUNCTION_KEY_BODY)
        }
        MicrosoftSignInError::TokenSave => (k::MS_ERR_TOKEN_SAVE_TITLE, k::MS_ERR_TOKEN_SAVE_BODY),
        MicrosoftSignInError::Unexpected => (k::MS_ERR_UNEXPECTED_TITLE, k::MS_ERR_UNEXPECTED_BODY),
    };
    (i18n::t(tr, title), i18n::t(tr, body))
}

/// The dimmed backdrop plus the dialog, or nothing when the sheet is closed. `phone`: the phone
/// layout, where it is a full-screen dialog with 48 dp buttons that fill the width.
pub fn sheet(s: &App, t: &Theme, phone: bool) -> Option<El> {
    let phase = s.ms_phase()?;
    let tr = s.tr();
    let body = match phase {
        Phase::Starting => starting(tr, t, phone),
        Phase::Code => code_steps(s, t, phone),
        Phase::Connected => connected(tr, t, phone),
        Phase::Failed(error) => failed(tr, t, error, phone),
    };

    let close_size = if phone { PHONE_BUTTON_H } else { 32.0 };
    let header = row()
        .gap(space::S3)
        .center_y()
        .child(
            row()
                .size(36.0, 36.0)
                .center()
                .radius(radius::LG)
                .fill(t.accent_primary.alpha(0.16))
                .a11y_hidden()
                .child(glyph(Glyph::User, 18.0, t.accent_primary)),
        )
        .child(
            text(i18n::t(tr, k::MS_TITLE))
                .key("ms/title")
                .role("heading")
                .level(2)
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            icon_button(
                t,
                "ms/close",
                &i18n::t(tr, k::MS_CLOSE),
                Glyph::Close,
                close_size,
            )
            .min_w(close_size)
            .min_h(close_size)
            .on_press(|s: &mut App| s.dismiss_microsoft_panel()),
        );

    let why = text(i18n::t(tr, k::MS_WHY))
        .key("ms/why")
        .font(ty::base(400.0))
        .color(t.text_secondary)
        .wrap();

    if phone {
        return Some(phone_dialog(s, t, header, why, body));
    }
    let card = col()
        .key("ms")
        .role("dialog")
        .label(i18n::t(tr, k::MS_DIALOG_LABEL))
        .description(i18n::t(tr, k::MS_WHY))
        .modal(true, |s: &mut App| s.dismiss_microsoft_panel())
        .w_full()
        .max_w(SHEET_W)
        .padding(space::S6)
        .gap(space::S4)
        .radius(radius::LG)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .shadow(0.0, 24.0, rune::Color::BLACK.alpha(0.5))
        .child(header)
        .child(why)
        .child(rule(t))
        .child(body);

    Some(
        el().key("ms/overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("ms/scrim")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(t.scrim),
            )
            // Centres the card when there is room and scrolls it when a short window has not.
            .child(
                col()
                    .key("ms/scroll")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .scroll(ScrollSpec::default())
                    .child(
                        col()
                            .w_full()
                            .grow(1.0)
                            .center()
                            .px(space::S6)
                            .py(space::S6)
                            .child(card),
                    ),
            ),
    )
}

/// The phone's dialog: the whole screen, the title bar fixed on top and the steps scrolling
/// under it, so a short screen or a large text size never pushes the close button out of reach.
fn phone_dialog(s: &App, t: &Theme, header: El, why: El, body: El) -> El {
    let tr = s.tr();
    el().key("ms/overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(
            col()
                .key("ms")
                .role("dialog")
                .label(i18n::t(tr, k::MS_DIALOG_LABEL))
                .description(i18n::t(tr, k::MS_WHY))
                .modal(true, |s: &mut App| s.dismiss_microsoft_panel())
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(t.bg_surface)
                .child(
                    col()
                        .w_full()
                        .px(space::S4)
                        .pt(space::S3)
                        .pb(space::S2)
                        .border_sides([0.0, 0.0, 1.0, 0.0], t.border_subtle)
                        .child(header),
                )
                .child(
                    col()
                        .key("ms/scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(
                            col()
                                .w_full()
                                .px(space::S4)
                                .py(space::S4)
                                .gap(space::S4)
                                .child(why)
                                .child(rule(t))
                                .child(body),
                        ),
                ),
        )
}

fn starting(tr: &I18n, t: &Theme, phone: bool) -> El {
    col()
        .gap(space::S4)
        .child(
            text(i18n::t(tr, k::MS_STARTING))
                .key("ms/starting")
                .role("status")
                .live_region(LiveRegion::Polite)
                .font(ty::base(500.0))
                .color(t.text_primary)
                .wrap(),
        )
        .child(footer(phone).child(cancel_button(t, tr, phone)))
}

fn code_steps(s: &App, t: &Theme, phone: bool) -> El {
    let tr = s.tr();
    let MicrosoftStatus::AwaitingCode {
        user_code,
        verification_uri,
        ..
    } = &s.microsoft
    else {
        return col();
    };
    let spoken_code = user_code
        .chars()
        .map(String::from)
        .collect::<Vec<_>>()
        .join(" ");

    // 1. The sign-in page.
    let uri = verification_uri.clone();
    let open = button_icon(
        t,
        "ms/open",
        &i18n::t(tr, k::MS_OPEN_BUTTON),
        ButtonKind::Primary,
        Glyph::ExternalLink,
    )
    .default_button()
    .on_press_tx(move |s: &mut App, tx: &mut Tx| s.ms_open_page(&uri, tx));
    let open = if phone { open.h(PHONE_BUTTON_H) } else { open };
    // The button, then the address in full (selectable, wrapping) so it can be typed by hand.
    let mut page = col()
        .gap(space::S2)
        .child(if phone {
            col().child(open)
        } else {
            row().child(open)
        })
        .child(
            text(verification_uri.clone())
                .key("ms/url")
                .label(format!(
                    "{}: {}",
                    i18n::t(tr, k::MS_URL_LABEL),
                    verification_uri
                ))
                .selectable(true)
                .font(ty::sm(500.0))
                .color(t.text_secondary)
                .wrap(),
        );
    if s.ms.open_failed {
        page = page.child(
            text(i18n::t(tr, k::MS_OPEN_FAILED))
                .key("ms/open-failed")
                .role("alert")
                .font(ty::sm(400.0))
                .color(t.status_changed_text)
                .wrap(),
        );
    }

    // 2. The code, large, selectable and copyable.
    let copy_label = if s.ms.copied {
        i18n::t(tr, k::MS_COPIED)
    } else {
        i18n::t(tr, k::MS_COPY_CODE)
    };
    let code_text = user_code.clone();
    let copy = button_icon(
        t,
        "ms/copy",
        &copy_label,
        ButtonKind::Ghost,
        if s.ms.copied {
            Glyph::Check
        } else {
            Glyph::Copy
        },
    )
    .label(if s.ms.copied {
        copy_label.clone()
    } else {
        i18n::t(tr, k::MS_COPY_CODE_LABEL)
    })
    .border(1.0, t.border_subtle)
    .on_press_tx(move |s: &mut App, tx: &mut Tx| s.ms_copy_code(&code_text, tx));
    // On a phone the copy button sits under the code, as wide as the box, so neither is squeezed.
    let (code_box, copy) = if phone {
        (col().gap(space::S3), phone_wide(copy, true))
    } else {
        (row().gap(space::S3).center_y(), copy)
    };
    let code = code_box
        .key("ms/code-box")
        .w_full()
        .px(space::S4)
        .py(space::S3)
        .radius(radius::LG)
        .fill(t.bg_base)
        .border(1.0, t.border_subtle)
        .child(
            text(user_code.clone())
                .key("ms/code")
                .label(i18n::fmt(tr, k::MS_CODE_LABEL, &[("code", &spoken_code)]))
                .selectable(true)
                .font(
                    TextStyle::new(32.0, 700.0)
                        .features("'tnum' 1")
                        .tracking(3.0),
                )
                .color(t.text_primary)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(copy);
    let countdown = text(s.ms.countdown.get().to_string())
        .key("ms/countdown")
        .live_text(&s.ms.countdown)
        .a11y_hidden()
        .font(ty::tabular(ty::sm(500.0)))
        .color(t.text_secondary)
        .w_full()
        .h(18.0);

    col()
        .gap(space::S4)
        .child(step(t, 1, &i18n::t(tr, k::MS_STEP_OPEN), "ms/step-1", page))
        .child(step(
            t,
            2,
            &i18n::t(tr, k::MS_STEP_CODE),
            "ms/step-2",
            col().gap(space::S2).child(code).child(countdown),
        ))
        .child(step(
            t,
            3,
            &i18n::t(tr, k::MS_STEP_SIGN_IN),
            "ms/step-3",
            text(i18n::t(tr, k::MS_STEP_SIGN_IN_BODY))
                .font(ty::sm(400.0))
                .color(t.text_secondary)
                .wrap(),
        ))
        .child(
            footer(phone)
                .child(
                    text(i18n::t(tr, k::MS_WAITING))
                        .key("ms/waiting")
                        .role("status")
                        .live_region(LiveRegion::Polite)
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(cancel_button(t, tr, phone)),
        )
}

fn connected(tr: &I18n, t: &Theme, phone: bool) -> El {
    col()
        .gap(space::S4)
        .child(
            row()
                .gap(space::S3)
                .child(
                    row()
                        .size(36.0, 36.0)
                        .center()
                        .radius(18.0)
                        .fill(t.status_added.alpha(0.16))
                        .a11y_hidden()
                        .child(glyph(Glyph::CheckCircle, 20.0, t.status_added_text)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(space::S1)
                        .child(
                            text(i18n::t(tr, k::MS_CONNECTED_TITLE))
                                .key("ms/connected")
                                .role("status")
                                .live_region(LiveRegion::Polite)
                                .font(ty::base(650.0))
                                .color(t.text_primary),
                        )
                        .child(
                            text(i18n::t(tr, k::MS_CONNECTED_BODY))
                                .font(ty::sm(400.0))
                                .color(t.text_secondary)
                                .wrap(),
                        ),
                ),
        )
        .child(
            footer(phone).child(phone_wide(
                button(t, "ms/done", &i18n::t(tr, k::MS_DONE), ButtonKind::Primary)
                    .default_button()
                    .on_press(|s: &mut App| s.dismiss_microsoft_panel()),
                phone,
            )),
        )
}

fn failed(tr: &I18n, t: &Theme, error: MicrosoftSignInError, phone: bool) -> El {
    let (title, body) = error_texts(tr, error);
    let banner = t.bg_surface.mix(t.status_cancelled, 0.12);
    let mut buttons = footer(phone).child(phone_wide(
        button(
            t,
            "ms/dismiss",
            &i18n::t(tr, k::MS_CLOSE_BUTTON),
            ButtonKind::Ghost,
        )
        .border(1.0, t.border_subtle)
        .on_press(|s: &mut App| s.dismiss_microsoft_panel()),
        phone,
    ));
    if retryable(error) {
        buttons = buttons.child(phone_wide(
            button(
                t,
                "ms/retry",
                &i18n::t(tr, k::MS_TRY_AGAIN),
                ButtonKind::Primary,
            )
            .default_button()
            .on_press(|s: &mut App| s.connect_microsoft()),
            phone,
        ));
    }
    col()
        .gap(space::S4)
        .child(
            row()
                .key("ms/error")
                .role("alert")
                .label(format!("{title}. {body}"))
                .w_full()
                .gap(space::S3)
                .padding(space::S4)
                .radius(radius::LG)
                .fill(banner)
                .border(1.0, t.status_cancelled.alpha(0.45))
                .child(
                    el().a11y_hidden()
                        .child(glyph(Glyph::Alert, 18.0, t.status_cancelled_text)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(space::S1)
                        .child(
                            text(title)
                                .a11y_hidden()
                                .font(ty::base(650.0))
                                .color(t.status_cancelled_text)
                                .wrap(),
                        )
                        .child(
                            text(body)
                                .a11y_hidden()
                                .font(ty::sm(400.0))
                                .color(t.text_primary.mix(t.text_secondary, 0.3))
                                .wrap(),
                        ),
                ),
        )
        .child(buttons)
}

/// One numbered step: a small number disc beside a heading and its content.
fn step(t: &Theme, n: u32, title: &str, key: &str, content: El) -> El {
    row()
        .key(key)
        .gap(space::S3)
        .child(number_disc(t, &n.to_string()))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S2)
                .child(
                    text(title)
                        .role("heading")
                        .level(3)
                        .font(ty::base(650.0))
                        .color(t.text_primary)
                        .wrap(),
                )
                .child(content),
        )
}

/// On a phone a button is 48 dp tall and as wide as the screen.
fn phone_wide(button: El, phone: bool) -> El {
    if phone {
        button.h(PHONE_BUTTON_H).w_full()
    } else {
        button
    }
}

/// The bottom row of a sheet: content on the left, actions pushed right. On a phone the actions
/// stack, each full width, the primary one last under the thumb.
fn footer(phone: bool) -> El {
    if phone {
        return col().w_full().gap(space::S3).pt(space::S2);
    }
    row()
        .w_full()
        .gap(space::S3)
        .center_y()
        .justify_end()
        .pt(space::S2)
}

fn cancel_button(t: &Theme, tr: &I18n, phone: bool) -> El {
    phone_wide(
        button(
            t,
            "ms/cancel",
            &i18n::t(tr, k::MS_CANCEL),
            ButtonKind::Ghost,
        )
        .border(1.0, t.border_subtle)
        .on_press(|s: &mut App| s.cancel_microsoft_panel()),
        phone,
    )
}
