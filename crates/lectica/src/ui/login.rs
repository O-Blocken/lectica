//! Sign-in (DESIGN §6.1): a centered 380 px card. Step 1 asks for the MitID username, step 2
//! shows the alternating QR code, and a banner covers the STIL bot check. No password is ever
//! asked for or typed here.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, button, glyph};
use crate::app::{App, LoginError, LoginStep};
use rune::{Beat, El, LoopSpec, Sequence, Shape, Tx, canvas, col, el, row, text, text_input};

pub const CARD_W: f32 = 380.0;
const MODULE: f32 = 6.0;
const QUIET: usize = 4;

pub fn login(s: &App, t: &Theme) -> El {
    let mut card = col()
        .key("login/card")
        .role("form")
        .label("Sign in with MitID")
        .w(CARD_W)
        .padding(space::S6)
        .gap(space::S4)
        .radius(radius::LG + 2.0)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .child(brand(t))
        .child(heading(s, t));

    if let Some(err) = s.login.error {
        card = card.child(error_banner(t, err)); // keyed inside
    }
    card = match s.login.step {
        LoginStep::Username => card.child(username_step(s, t).key("login/step-username")),
        LoginStep::Qr => card.child(qr_step(s, t).key("login/step-qr")),
    };

    col()
        .key("login")
        .w_full()
        .h_full()
        .center()
        .fill(t.bg_base)
        .child(card)
}

fn brand(t: &Theme) -> El {
    row()
        .center_y()
        .gap(space::S3)
        .child(
            row()
                .size(28.0, 28.0)
                .center()
                .radius(8.0)
                .fill(t.accent_primary)
                .child(text("L").font(ty::lg(700.0)).color(t.on_accent)),
        )
        .child(text("Lectica").font(ty::lg(700.0)).color(t.text_primary))
}

fn heading(s: &App, t: &Theme) -> El {
    let (title, step) = match s.login.step {
        LoginStep::Username => ("Sign in with MitID", "Step 1 of 2"),
        LoginStep::Qr => ("Approve in the MitID app", "Step 2 of 2"),
    };
    col()
        .gap(space::S1)
        .child(text(step).font(ty::xs(600.0)).color(t.accent_primary))
        .child(
            text(title)
                .role("heading")
                .font(ty::lg(650.0))
                .color(t.text_primary),
        )
}

fn username_step(s: &App, t: &Theme) -> El {
    let field = text_input(&s.login.username, ty::base(400.0))
        .key("login/username")
        .label("MitID username")
        .single_line()
        .on_edit(|s: &mut App| &mut s.login.username)
        .on_submit(|s: &mut App, _tx: &mut rune::Tx| s.login_continue())
        .placeholder("MitID username", t.text_secondary.alpha(0.7))
        .caret_color(t.accent_primary)
        .color(t.text_primary)
        .h(40.0)
        .w_full()
        .px(space::S3)
        .center_y()
        .radius(radius::MD)
        .fill(t.bg_base)
        .border(1.0, t.border_subtle)
        .focus_border(t.accent_primary)
        .no_focus_ring();

    col()
        .gap(space::S3)
        .child(
            col()
                .gap(space::S2)
                .child(
                    text("MitID username")
                        .font(ty::sm(600.0))
                        .color(t.text_secondary),
                )
                .child(field),
        )
        .child(
            button(t, "login/continue", "Continue", ButtonKind::Primary)
                .w_full()
                .on_press(|s: &mut App| s.login_continue()),
        )
        .child(
            row()
                .center_y()
                .gap(space::S2)
                .child(glyph(Glyph::Lock, 13.0, t.text_secondary))
                .child(
                    text("Lectica never asks for your password.")
                        .font(ty::sm(400.0))
                        .color(t.text_secondary),
                ),
        )
}

fn qr_step(s: &App, t: &Theme) -> El {
    let tile = qr_tile(t, &s.login.qr);
    col()
        .gap(space::S4)
        .child(
            col()
                .center()
                .gap(space::S3)
                .child(tile)
                .child(
                    row()
                        .center_y()
                        .gap(space::S2)
                        .child(glyph(Glyph::Phone, 16.0, t.accent_primary))
                        .child(
                            text("Scan with MitID app")
                                .font(ty::base(650.0))
                                .color(t.text_primary),
                        ),
                )
                .child(
                    text("Open the MitID app and tap “Scan QR code”. The code refreshes every second.")
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        )
        .child(
            button(t, "login/back", "Use a different username", ButtonKind::Ghost)
                .w_full()
                .on_press_tx(|s: &mut App, tx: &mut Tx| {
                    s.login_back();
                    tx.focus_when_shown("login/username", false);
                }),
        )
}

const PULSE: &[Beat] = &[
    Beat::new(0.0).opacity(1.0),
    Beat::new(1.1).opacity(0.35),
    Beat::new(2.2).opacity(1.0),
];

/// The QR code on a white tile with a quiet zone, inside a softly pulsing accent frame.
fn qr_tile(t: &Theme, matrix: &[Vec<bool>]) -> El {
    let n = matrix.len();
    let side = (n + 2 * QUIET) as f32 * MODULE;
    let code = canvas(qr_shape(t, matrix, side))
        .key("login/qr")
        .role("img")
        .label("MitID QR code. Scan it with the MitID app to sign in.")
        .size(side, side)
        .radius(6.0);
    el().size(side + 20.0, side + 20.0)
        .radius(18.0)
        .center()
        .child(
            el().key("login/qr-pulse")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(18.0)
                .border(2.0, t.accent_primary)
                .looping(LoopSpec::sequence(Sequence::new(PULSE).repeating())),
        )
        .child(code)
}

/// Crisp square modules: each horizontal run of dark modules is one rectangle on a whole-point
/// grid, so edges land on device pixels at 1× and 2×.
fn qr_shape(t: &Theme, matrix: &[Vec<bool>], side: f32) -> Shape {
    let mut shape = Shape::new().rect([0.0, 0.0, side, side], t.qr_paper);
    for (y, line) in matrix.iter().enumerate() {
        let mut x = 0;
        while x < line.len() {
            if line.get(x).copied().unwrap_or(false) {
                let start = x;
                while line.get(x).copied().unwrap_or(false) {
                    x += 1;
                }
                shape = shape.rect(
                    [
                        (start + QUIET) as f32 * MODULE,
                        (y + QUIET) as f32 * MODULE,
                        (x - start) as f32 * MODULE,
                        MODULE,
                    ],
                    t.qr_ink,
                );
            } else {
                x += 1;
            }
        }
    }
    shape
}

fn error_banner(t: &Theme, err: LoginError) -> El {
    let (title, body) = match err {
        LoginError::BotCheck => (
            "Security check triggered",
            "security-check.stil.dk asked for a bot check. Disable any VPN or proxy, then retry.",
        ),
    };
    row()
        .key("login/error")
        .role("alert")
        .label(format!("{title}. {body}"))
        .gap(space::S3)
        .padding(space::S3)
        .radius(radius::MD)
        .fill(t.bg_surface.mix(t.status_cancelled, 0.12))
        .border(1.0, t.border_subtle.mix(t.status_cancelled, 0.6))
        .child(glyph(Glyph::Alert, 18.0, t.status_cancelled))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S1)
                .child(text(title).font(ty::base(650.0)).color(t.text_primary))
                .child(
                    text(body)
                        .font(ty::sm(400.0))
                        .color(t.text_primary.mix(t.text_secondary, 0.3))
                        .wrap(),
                )
                .child(
                    row().mt(space::S1).child(
                        row()
                            .key("login/retry")
                            .role("button")
                            .label("Retry")
                            .focusable(true)
                            .h(28.0)
                            .px(space::S3)
                            .center()
                            .radius(radius::MD)
                            .border(1.0, t.status_cancelled.alpha(0.6))
                            .hover_fill(t.status_cancelled.alpha(0.14))
                            .on_press(|s: &mut App| s.login_dismiss_error())
                            .child(text("Retry").font(ty::sm(650.0)).color(t.status_cancelled)),
                    ),
                ),
        )
}
