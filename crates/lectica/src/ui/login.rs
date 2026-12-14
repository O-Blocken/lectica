//! Sign-in (DESIGN §6.1): one calm card on the app background, the brand above it and an honest
//! "unofficial client" line below. The card asks for the MitID username, then shows what the
//! MitID app needs: open it, a code to type, the alternating QR code (beside its instructions,
//! on a white tile), or "approve in the app". Failures are a panel that says what to do next.
//! No password is ever asked for or typed here. State lives in [`crate::ui::login_flow`], every
//! string in [`strings`], and the demo-only controls in their own band at the bottom.

mod demo;
mod parts;
mod qr;
pub mod strings;
#[cfg(test)]
mod tests;

use super::login_flow::{Login, LoginError};
use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, glyph};
use crate::app::{App, LoginStep};
use mitid_auth::AppChallenge;
use parts::{
    Metrics, brand, card, field_border, header, icon_tile, note, note_ink, placeholder_ink,
    primary, rule_line, secondary, subtitle, title, waiting,
};
use rune::{Align, El, ScrollSpec, Tx, col, el, row, text, text_input};
use std::time::Duration;

/// Wakes `poll` so the flow's timers start right after a state change from a handler.
fn kick(tx: &mut Tx) {
    tx.wake_after(Duration::ZERO);
}

pub fn login(s: &App, t: &Theme) -> El {
    let l = &s.login;
    let m = Metrics::of(l.size);
    let card = match (&l.step, &l.challenge, l.error) {
        (LoginStep::Challenge, Some(challenge), _) => challenge_card(l, t, &m, challenge),
        (LoginStep::SigningIn, _, _) => signing_in_card(t, &m),
        (LoginStep::School, _, _) => school_card(s, t, &m),
        (_, _, Some(err)) if err != LoginError::UnknownUser => error_card(t, &m, err),
        _ => username_card(s, t, &m, l.error),
    };

    // The page scrolls when the window is too short for the card (a large OS text size in a
    // small window); the inner column centres the content whenever there is room to spare.
    let page = col()
        .key("login/page")
        .role("main")
        .label(strings::PAGE_LABEL)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .grow(1.0)
                .center()
                .px(space::S6)
                .py(m.page_pad)
                .gap(m.section)
                .child(brand(t, &m))
                .child(card)
                .child(
                    text(strings::unofficial_note())
                        .key("login/unofficial")
                        .font(m.small(400.0))
                        .color(t.text_secondary)
                        .wrap()
                        .align(Align::Center)
                        .max_w(m.card_w),
                ),
        );

    let mut root = col()
        .key("login")
        .w_full()
        .h_full()
        .fill(t.bg_base)
        // A faint accent glow behind the card: depth without chrome.
        .radial_gradient(
            [0.5, 0.42],
            [620.0, 420.0],
            [
                (0.0, t.accent_primary.alpha(0.09)),
                (1.0, t.accent_primary.alpha(0.0)),
            ],
        )
        // Tells the view how much room the window gives it (see `SizeClass`).
        .on_layout_tx(|s: &mut App, [_, _, w, h], tx: &mut Tx| {
            if s.login.set_viewport(w, h) {
                // Land the new metrics at once instead of springing the card to its new size.
                tx.instant();
            }
        })
        .child(page);
    if l.demo_controls {
        root = root.child(demo::demo_strip(l, t));
    }
    root
}

// --- username ----------------------------------------------------------------------------

fn username_card(s: &App, t: &Theme, m: &Metrics, error: Option<LoginError>) -> El {
    let input_style = m.body(400.0);
    let input_py = ((m.control_h - 2.0 - input_style.line_px()) / 2.0)
        .max(0.0)
        .round();
    let field = text_input(&s.login.username, input_style)
        .key("login/username")
        .label(strings::USERNAME_LABEL)
        .single_line()
        .on_edit(|s: &mut App| &mut s.login.username)
        .on_submit(|s: &mut App, tx: &mut Tx| {
            if s.login_continue() {
                kick(tx);
            }
        })
        .placeholder(strings::USERNAME_PLACEHOLDER, placeholder_ink(t))
        .caret_color(t.accent_primary)
        .color(t.text_primary)
        .h(m.control_h)
        .w_full()
        .px(space::S4)
        .py(input_py)
        .radius(radius::MD + 2.0)
        .fill(t.bg_base)
        .border(1.0, field_border(t))
        .hover_border(t.text_secondary)
        .focus_border(t.accent_primary)
        .no_focus_ring();

    let mut card = card(t, m, strings::USERNAME_TITLE, m.card_w).child(header(
        t,
        m,
        None,
        strings::USERNAME_TITLE,
        strings::USERNAME_SUBTITLE,
    ));
    if let Some(err) = error {
        card = card.child(error_banner(t, m, err));
    }
    card.child(
        col()
            .w_full()
            .gap(m.form_gap)
            .child(
                col()
                    .gap(space::S2)
                    .child(
                        text(strings::USERNAME_LABEL)
                            .font(m.small(600.0))
                            .color(t.text_primary.mix(t.text_secondary, 0.3)),
                    )
                    .child(field),
            )
            .child(
                primary(t, m, "login/continue", strings::CONTINUE).on_press_tx(
                    |s: &mut App, tx: &mut Tx| {
                        if s.login_continue() {
                            kick(tx);
                        } else {
                            tx.focus_when_shown("login/username", false);
                        }
                    },
                ),
            ),
    )
    .child(
        col()
            .w_full()
            .gap(space::S4)
            .child(rule_line(t))
            .child(note(t, m, Glyph::Lock, &strings::never_asks_password())),
    )
}

/// A short failure that belongs next to the field it is about.
fn error_banner(t: &Theme, m: &Metrics, err: LoginError) -> El {
    let (heading, body) = (err.title(), err.body());
    row()
        .key("login/error")
        .role("alert")
        .label(format!("{heading}. {body}"))
        .gap(space::S3)
        .padding(space::S4)
        .radius(radius::MD + 2.0)
        .fill(t.bg_surface.mix(t.status_cancelled, 0.12))
        .border(1.0, t.border_subtle.mix(t.status_cancelled, 0.6))
        .child(glyph(Glyph::Alert, 20.0, t.status_cancelled_text))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S1)
                .child(
                    text(heading)
                        .key("login/error-title")
                        .font(m.body(650.0))
                        .color(t.text_primary),
                )
                .child(
                    text(body)
                        .font(m.small(400.0))
                        .color(t.text_primary.mix(t.text_secondary, 0.3))
                        .wrap(),
                ),
        )
}

// --- failures ----------------------------------------------------------------------------

/// Sign-in stopped: say what happened and what to do next. One solid action, one quiet one.
fn error_card(t: &Theme, m: &Metrics, err: LoginError) -> El {
    let (heading, body) = (err.title(), err.body());
    let back = |solid: bool| {
        let label = strings::USE_OTHER_USERNAME;
        let button = if solid {
            primary(t, m, "login/back", label)
        } else {
            secondary(t, m, "login/back", label).w_full()
        };
        button.on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.login_back();
            tx.focus_when_shown("login/username", false);
        })
    };
    let actions = if err == LoginError::NoApp {
        // Trying again with the same account cannot help.
        col().w_full().gap(space::S3).child(back(true))
    } else {
        col()
            .w_full()
            .gap(space::S3)
            .child(
                primary(t, m, "login/retry", strings::TRY_AGAIN).on_press_tx(
                    |s: &mut App, tx: &mut Tx| {
                        if s.login_retry() {
                            kick(tx);
                        } else {
                            tx.focus_when_shown("login/username", false);
                        }
                    },
                ),
            )
            .child(back(false))
    };
    card(t, m, heading, m.card_w)
        .child(
            col()
                .key("login/error")
                .role("alert")
                .label(format!("{heading}. {body}"))
                .w_full()
                .child(header(
                    t,
                    m,
                    Some(icon_tile(
                        t,
                        m,
                        "login/error-icon",
                        Glyph::Alert,
                        t.status_cancelled_text,
                    )),
                    heading,
                    &body,
                )),
        )
        .child(actions)
}

// --- waiting on the connection or the MitID app --------------------------------------------

fn cancel_button(t: &Theme, m: &Metrics) -> El {
    secondary(t, m, "login/back", strings::CANCEL).on_press_tx(|s: &mut App, tx: &mut Tx| {
        s.login_back();
        tx.focus_when_shown("login/username", false);
    })
}

fn signing_in_card(t: &Theme, m: &Metrics) -> El {
    card(t, m, strings::SIGNING_TITLE, m.card_w)
        .child(
            col()
                .key("login/signing-in")
                .w_full()
                .items_center()
                .gap(m.section)
                .child(header(
                    t,
                    m,
                    Some(icon_tile(
                        t,
                        m,
                        "login/phone",
                        Glyph::Lock,
                        t.accent_primary,
                    )),
                    strings::SIGNING_TITLE,
                    strings::SIGNING_SUBTITLE,
                ))
                .child(waiting(t, m, strings::SIGNING_STATUS, Align::Center)),
        )
        .child(cancel_button(t, m).self_center())
}

fn challenge_card(l: &Login, t: &Theme, m: &Metrics, challenge: &AppChallenge) -> El {
    match challenge {
        AppChallenge::OpenApp => waiting_card(
            t,
            m,
            "login/open-app",
            strings::OPEN_APP_TITLE,
            strings::OPEN_APP_SUBTITLE,
            strings::OPEN_APP_STATUS,
        ),
        AppChallenge::AwaitingApproval => waiting_card(
            t,
            m,
            "login/awaiting",
            strings::APPROVE_TITLE,
            strings::APPROVE_SUBTITLE,
            strings::APPROVE_STATUS,
        ),
        AppChallenge::CodeApp(code) => code_card(t, m, code.code()),
        AppChallenge::Qr(_) => qr_card(l, t, m),
    }
}

/// "Open the app" and "approve in the app": a phone, what to do, and a quiet waiting line.
fn waiting_card(
    t: &Theme,
    m: &Metrics,
    key: &'static str,
    heading: &str,
    body: &str,
    status: &str,
) -> El {
    card(t, m, heading, m.card_w)
        .child(
            col()
                .key(key)
                .w_full()
                .items_center()
                .gap(m.section)
                .child(header(
                    t,
                    m,
                    Some(icon_tile(
                        t,
                        m,
                        "login/phone",
                        Glyph::Phone,
                        t.accent_primary,
                    )),
                    heading,
                    body,
                ))
                .child(waiting(t, m, status, Align::Center)),
        )
        .children(open_mitid_button(t, m))
        .child(cancel_button(t, m).self_center())
}

/// Android: the MitID app is on this same phone, so one tap switches to it (or to its store
/// page when it is missing). It opens MitID's app-switch link when the request has one, which
/// tells the app the sign-in is on this device so it skips the QR scan. On a desktop the app is
/// on another device and there is no button.
fn open_mitid_button(t: &Theme, m: &Metrics) -> Option<El> {
    #[cfg(target_os = "android")]
    {
        Some(
            primary(t, m, "login/open-mitid", strings::OPEN_MITID_APP).on_press(|app: &mut App| {
                crate::android::open_mitid_app(app.login.app_switch.as_ref());
            }),
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (t, m);
        None
    }
}

fn code_card(t: &Theme, m: &Metrics, code: &str) -> El {
    card(t, m, strings::CODE_TITLE, m.card_w)
        .child(
            col()
                .key("login/code-app")
                .w_full()
                .items_center()
                .gap(m.section)
                .child(header(
                    t,
                    m,
                    None,
                    strings::CODE_TITLE,
                    strings::CODE_SUBTITLE,
                ))
                .child(
                    row()
                        .key("login/code")
                        .role("text")
                        .label(strings::code_label(code))
                        .px(space::S6)
                        .py(space::S4)
                        .center()
                        .radius(radius::LG)
                        .fill(t.bg_base)
                        .border(1.0, field_border(t))
                        .child(text(code).font(m.code()).color(t.text_primary)),
                ),
        )
        .children(open_mitid_button(t, m))
        .child(cancel_button(t, m).self_center())
}

// --- QR ------------------------------------------------------------------------------------

fn qr_card(l: &Login, t: &Theme, m: &Metrics) -> El {
    let code = match l.qr_frames() {
        Some(frames) => qr::qr_block(l, t, m, frames.frame(0), frames.frame(1)),
        None => el(),
    };
    let steps = {
        let mut list = col()
            .key("login/qr/steps")
            .role("list")
            .label(strings::QR_STEPS_LABEL)
            .gap(space::S3);
        for (i, step) in strings::QR_STEPS.iter().enumerate() {
            list = list.child(
                row()
                    .key(format!("login/qr/step-{}", i + 1))
                    .role("listitem")
                    .gap(space::S3)
                    .child(
                        row()
                            .size(24.0, 24.0)
                            .center()
                            .radius(12.0)
                            .border(1.0, t.accent_primary)
                            .a11y_hidden()
                            .child(
                                text((i + 1).to_string())
                                    .font(ty::xs(650.0))
                                    .color(t.accent_primary),
                            ),
                    )
                    .child(
                        text(*step)
                            .font(m.body(400.0))
                            .color(t.text_primary)
                            .wrap()
                            .shrink()
                            .grow(1.0),
                    ),
            );
        }
        list
    };
    let hint = row()
        .key("login/qr/hint")
        .gap(space::S3)
        .padding(space::S4)
        .radius(radius::MD + 2.0)
        .fill(t.bg_base)
        .border(1.0, t.border_subtle)
        .child(glyph(Glyph::Info, 18.0, note_ink(t)))
        .child(
            text(strings::QR_HINT)
                .font(m.small(400.0))
                .color(note_ink(t))
                .wrap()
                .shrink()
                .grow(1.0),
        );
    let details = col()
        .key("login/qr-step")
        .grow(1.0)
        .min_w(0.0)
        .justify_between()
        .gap(m.section)
        .child(
            col()
                .gap(space::S4)
                .child(title(t, m, strings::QR_TITLE, Align::Start))
                .child(steps)
                .child(hint),
        )
        .child(
            col()
                .gap(space::S4)
                .child(waiting(t, m, strings::QR_STATUS, Align::Start))
                .children(open_mitid_button(t, m).map(|button| button.self_start()))
                .child(cancel_button(t, m).self_start()),
        );
    card(t, m, strings::QR_TITLE, m.wide_w).child(
        row()
            .w_full()
            .gap(m.section + space::S4)
            .child(code)
            .child(details),
    )
}

// --- school picker ------------------------------------------------------------------------

fn school_card(s: &App, t: &Theme, m: &Metrics) -> El {
    let mut schools = col().w_full().gap(space::S2);
    for school in &s.login.schools {
        let code = school.code.clone();
        let name = if school.name.trim().is_empty() {
            strings::SCHOOL_FALLBACK_NAME
        } else {
            school.name.as_str()
        };
        let key = format!("login/school/{}", school.code);
        schools = schools.child(
            row()
                .key(key)
                .role("button")
                .label(name)
                .focusable(true)
                .w_full()
                .min_h(m.control_h + 4.0)
                .px(space::S4)
                .py(space::S3)
                .center_y()
                .gap(space::S3)
                .radius(radius::MD + 2.0)
                .border(1.0, field_border(t))
                .hover_fill(t.bg_elevated)
                .press_fill(t.border_subtle)
                .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                    if s.select_school(code.clone()) {
                        kick(tx);
                    }
                })
                .child(
                    text(name)
                        .font(m.body(600.0))
                        .color(t.text_primary)
                        .wrap()
                        .shrink()
                        .grow(1.0),
                )
                .child(glyph(Glyph::ChevronRight, 16.0, t.text_secondary)),
        );
    }
    card(t, m, strings::SCHOOL_TITLE, m.card_w)
        .child(
            col()
                .w_full()
                .items_center()
                .gap(space::S2)
                .child(icon_tile(t, m, "login/phone", Glyph::Pin, t.accent_primary).mb(space::S2))
                .child(title(t, m, strings::SCHOOL_TITLE, Align::Center).w_full())
                .child(subtitle(t, m, &strings::school_subtitle(), Align::Center).w_full()),
        )
        .child(schools)
        .child(cancel_button(t, m).self_center())
}
