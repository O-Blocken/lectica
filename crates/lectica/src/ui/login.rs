//! Sign-in (DESIGN §6.1): a centered 380 px card. Step 1 asks for the MitID username; step 2
//! shows what the MitID app needs (open it, a code to type, the alternating QR code, or "approve
//! in the app"); failures show an inline banner with Retry. No password is ever asked for or
//! typed here. State lives in [`crate::ui::login_flow`].

use super::login_flow::{ChallengeKind, DemoStep, Login, LoginError};
use super::theme::{Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, button, eyebrow, glyph};
use crate::app::{App, LoginStep};
use mitid_auth::AppChallenge;
use mitid_auth::qr::QrFrame;
use rune::tok::TextStyle;
use rune::{Beat, El, Live, LoopSpec, Sequence, Shape, Tx, canvas, col, el, row, text, text_input};
use std::time::Duration;

pub const CARD_W: f32 = 380.0;
/// Quiet zone the QR standard asks for, in modules. `mitid-auth`'s matrices already hold one.
const QUIET: usize = 4;
const QR_MAX_SIDE: f32 = 240.0;
/// Room the demo controls take at the bottom edge.
const DEMO_STRIP_H: f32 = 62.0;

/// Wakes `poll` so the flow's timers start right after a state change from a handler.
fn kick(tx: &mut Tx) {
    tx.wake_after(Duration::ZERO);
}

pub fn login(s: &App, t: &Theme) -> El {
    let l = &s.login;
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
        .child(heading(l, t));

    if let Some(err) = l.error {
        card = card.child(error_banner(t, err)); // keyed inside
    }
    card = match (&l.step, &l.challenge) {
        (LoginStep::Challenge, Some(challenge)) => {
            card.child(challenge_step(l, t, challenge).key("login/step-challenge"))
        }
        (LoginStep::SigningIn, _) => card.child(signing_in_step(t).key("login/step-signing-in")),
        (LoginStep::School, _) => card.child(school_step(s, t).key("login/step-school")),
        _ => card.child(username_step(s, t).key("login/step-username")),
    };

    let mut root = col()
        .key("login")
        .w_full()
        .h_full()
        .center()
        .fill(t.bg_base)
        .child(card);
    if l.demo_controls {
        // Keep the card clear of the strip pinned to the bottom edge.
        root = root.pb(DEMO_STRIP_H).child(demo_strip(l, t));
    }
    root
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
                .fill(t.accent_solid)
                .child(text("L").font(ty::lg(700.0)).color(t.on_accent)),
        )
        .child(text("Lectica").font(ty::lg(700.0)).color(t.text_primary))
}

fn heading(l: &Login, t: &Theme) -> El {
    let (step, title) = match (&l.step, l.kind()) {
        (LoginStep::Challenge, Some(kind)) => (
            "Step 2 of 2",
            match kind {
                ChallengeKind::OpenApp => "Open the MitID app",
                ChallengeKind::Code => "Enter the code in the app",
                ChallengeKind::Qr => "Scan with MitID app",
                ChallengeKind::AwaitingApproval => "Approve in the MitID app",
            },
        ),
        (LoginStep::SigningIn, _) => ("Secure MitID login", "Signing in…"),
        (LoginStep::School, _) => ("One more step", "Choose your school"),
        _ => ("Step 1 of 2", "Sign in with MitID"),
    };
    col()
        .gap(space::S1)
        .child(text(step).font(ty::xs(600.0)).color(t.accent_primary))
        .child(
            text(title)
                .key("login/title")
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
        .on_submit(|s: &mut App, tx: &mut Tx| {
            if s.login_continue() {
                kick(tx);
            }
        })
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
                .on_press_tx(|s: &mut App, tx: &mut Tx| {
                    if s.login_continue() {
                        kick(tx);
                    } else {
                        tx.focus_when_shown("login/username", false);
                    }
                }),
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

fn signing_in_step(t: &Theme) -> El {
    col()
        .center()
        .gap(space::S3)
        .child(phone_tile(t))
        .child(caption(
            t,
            "Opening the secure Studica and MitID login. Your username is kept only in memory.",
        ))
        .child(progress(t))
        .child(
            button(t, "login/back", "Cancel", ButtonKind::Ghost)
                .w_full()
                .on_press_tx(|s: &mut App, tx: &mut Tx| {
                    s.login_back();
                    tx.focus_when_shown("login/username", false);
                }),
        )
}

fn school_step(s: &App, t: &Theme) -> El {
    let mut schools = col().w_full().gap(space::S2);
    for school in &s.login.schools {
        let code = school.code.clone();
        let name = if school.name.trim().is_empty() {
            "Studica school"
        } else {
            school.name.as_str()
        };
        schools = schools.child(
            button(
                t,
                &format!("login/school/{}", school.code),
                name,
                ButtonKind::Ghost,
            )
            .key(format!("login/school/{}", school.code))
            .w_full()
            .border(1.0, t.border_subtle)
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                if s.select_school(code.clone()) {
                    kick(tx);
                }
            }),
        );
    }
    col()
        .w_full()
        .gap(space::S3)
        .child(caption(
            t,
            "This account can access more than one school. Choose the one whose schedule Lectica should sync.",
        ))
        .child(schools)
}

fn challenge_step(l: &Login, t: &Theme, challenge: &AppChallenge) -> El {
    let body = match challenge {
        AppChallenge::OpenApp => open_app(t),
        AppChallenge::CodeApp(code) => code_app(t, code.code()),
        AppChallenge::Qr(_) => qr_step(l, t),
        AppChallenge::AwaitingApproval => awaiting(t),
    };
    col().gap(space::S4).child(body).child(
        button(
            t,
            "login/back",
            "Use a different username",
            ButtonKind::Ghost,
        )
        .w_full()
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.login_back();
            tx.focus_when_shown("login/username", false);
        }),
    )
}

fn caption(t: &Theme, body: &str) -> El {
    text(body)
        .font(ty::sm(400.0))
        .color(t.text_secondary)
        .wrap()
}

/// A rounded tile holding a large glyph: the visual anchor of the non-QR challenges.
fn phone_tile(t: &Theme) -> El {
    row()
        .key("login/phone")
        .size(64.0, 64.0)
        .center()
        .radius(16.0)
        .fill(t.bg_elevated)
        .border(1.0, t.border_subtle)
        .child(glyph(Glyph::Phone, 30.0, t.accent_primary))
}

fn open_app(t: &Theme) -> El {
    col()
        .key("login/open-app")
        .center()
        .gap(space::S3)
        .child(phone_tile(t))
        .child(
            text("Open the MitID app on your phone")
                .font(ty::base(650.0))
                .color(t.text_primary),
        )
        .child(caption(
            t,
            "A sign-in request is on its way to the app. Open it and follow the steps there.",
        ))
        .child(progress(t))
}

fn code_app(t: &Theme, code: &str) -> El {
    col()
        .key("login/code-app")
        .center()
        .gap(space::S3)
        .child(
            row()
                .key("login/code")
                .role("text")
                .label(format!("Your code is {code}"))
                .px(space::S6)
                .py(space::S4)
                .center()
                .radius(radius::LG)
                .fill(t.bg_base)
                .border(1.0, t.border_subtle)
                .child(
                    text(code)
                        .font(
                            TextStyle::new(32.0, 700.0)
                                .features("'tnum' 1")
                                .tracking(3.0),
                        )
                        .color(t.text_primary),
                ),
        )
        .child(
            text("Enter this code in the MitID app")
                .font(ty::base(650.0))
                .color(t.text_primary),
        )
        .child(caption(
            t,
            "Open the MitID app and type the code when it asks. It is only valid for this sign-in.",
        ))
}

fn awaiting(t: &Theme) -> El {
    col()
        .key("login/awaiting")
        .center()
        .gap(space::S3)
        .child(phone_tile(t))
        .child(
            text("Waiting for your approval")
                .font(ty::base(650.0))
                .color(t.text_primary),
        )
        .child(caption(
            t,
            "Check that the name in the app matches, then approve with your fingerprint, face or PIN.",
        ))
        .child(progress(t))
}

const TRACK_W: f32 = 200.0;
const BAR_W: f32 = 64.0;
/// One sweep there and back.
const SWEEP: &[Beat] = &[
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(1.2).translate(TRACK_W - BAR_W, 0.0),
    Beat::new(2.4).translate(0.0, 0.0),
];

/// A thin indeterminate progress bar: a segment sweeping back and forth on the render thread.
fn progress(t: &Theme) -> El {
    row()
        .key("login/progress")
        .role("progressbar")
        .label("Waiting for the MitID app")
        .w(TRACK_W)
        .h(3.0)
        .radius(1.5)
        .fill(t.border_subtle)
        .child(
            el().key("login/progress-bar")
                .w(BAR_W)
                .h(3.0)
                .radius(1.5)
                .fill(t.accent_primary)
                .looping(LoopSpec::sequence(Sequence::new(SWEEP).repeating())),
        )
}

fn qr_step(l: &Login, t: &Theme) -> El {
    let tile = match l.qr_frames() {
        Some(frames) => qr_tile(l, t, frames.frame(0), frames.frame(1)),
        None => el(),
    };
    col()
        .key("login/qr-step")
        .center()
        .gap(space::S3)
        .child(tile)
        .child(caption(
            t,
            "Open the MitID app and tap “Scan QR code”. The code alternates between two images; keep both in view.",
        ))
}

const PULSE: &[Beat] = &[
    Beat::new(0.0).opacity(1.0),
    Beat::new(1.1).opacity(0.35),
    Beat::new(2.2).opacity(1.0),
];

/// Both QR frames on white paper with the standard quiet zone, inside a softly pulsing accent
/// frame. The frames sit stacked; their opacities are live values that `poll` flips (see
/// `QrPlayer`), so alternating them rebuilds nothing.
fn qr_tile(l: &Login, t: &Theme, a: &QrFrame, b: &QrFrame) -> El {
    let wide = a.matrix().width().max(b.matrix().width());
    let high = a.matrix().height().max(b.matrix().height());
    // The matrices carry one module of quiet zone already; pad the rest up to QUIET.
    let modules = (wide.max(high) + 2 * (QUIET - 1)) as f32;
    // Whole points per module keep every edge on a device pixel at 1× and 2×.
    let module = (QR_MAX_SIDE / modules).floor().clamp(3.0, 8.0);
    let side = modules * module;

    let frame = |key: &'static str, f: &QrFrame, live: &Live<f32>| {
        canvas(qr_shape(t, f, side, module))
            .key(key)
            .a11y_hidden()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .live_opacity(live)
    };
    let paper = el()
        .key("login/qr")
        .role("img")
        .label("MitID QR code. It alternates between two images; the MitID app reads both.")
        .size(side, side)
        .radius(6.0)
        .fill(t.qr_paper)
        .child(frame("login/qr/a", a, &l.qr.live[0]))
        .child(frame("login/qr/b", b, &l.qr.live[1]));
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
        .child(paper)
}

/// Crisp square modules: each horizontal run of dark modules is one rectangle on a whole-point
/// grid. The frame's matrix is centred on the paper; the rest of the margin is white.
fn qr_shape(t: &Theme, frame: &QrFrame, side: f32, module: f32) -> Shape {
    let rows = frame.matrix().rows();
    let width = frame.matrix().width() as f32;
    let height = frame.matrix().height() as f32;
    let ox = ((side - width * module) / 2.0 / module).floor() * module;
    let oy = ((side - height * module) / 2.0 / module).floor() * module;
    let mut shape = Shape::new().rect([0.0, 0.0, side, side], t.qr_paper);
    for (y, line) in rows.iter().enumerate() {
        let mut x = 0;
        while x < line.len() {
            if line.get(x).copied().unwrap_or(false) {
                let start = x;
                while line.get(x).copied().unwrap_or(false) {
                    x += 1;
                }
                shape = shape.rect(
                    [
                        ox + start as f32 * module,
                        oy + y as f32 * module,
                        (x - start) as f32 * module,
                        module,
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
    let (title, body) = (err.title(), err.body());
    row()
        .key("login/error")
        .role("alert")
        .label(format!("{title}. {body}"))
        .gap(space::S3)
        .padding(space::S3)
        .radius(radius::MD)
        .fill(t.bg_surface.mix(t.status_cancelled, 0.12))
        .border(1.0, t.border_subtle.mix(t.status_cancelled, 0.6))
        .child(glyph(Glyph::Alert, 18.0, t.status_cancelled_text))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S1)
                .child(
                    text(title)
                        .key("login/error-title")
                        .font(ty::base(650.0))
                        .color(t.text_primary),
                )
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
                            .h(32.0)
                            .px(space::S4)
                            .center()
                            .radius(radius::MD)
                            .border(1.0, t.status_cancelled.alpha(0.6))
                            .hover_fill(t.status_cancelled.alpha(0.14))
                            .on_press_tx(|s: &mut App, tx: &mut Tx| {
                                if s.login_retry() {
                                    kick(tx);
                                } else {
                                    tx.focus_when_shown("login/username", false);
                                }
                            })
                            .child(
                                text("Retry")
                                    .font(ty::sm(650.0))
                                    .color(t.status_cancelled_text),
                            ),
                    ),
                ),
        )
}

/// The demo's stand-in for MitID's answers: jump the scripted flow to any state. Goes away with
/// the scripted driver.
fn demo_strip(l: &Login, t: &Theme) -> El {
    let mut chips = row().gap(space::S2).center_y();
    for step in DemoStep::ALL {
        let active = demo_active(l, step);
        chips = chips.child(
            row()
                .key(format!("login/demo/{}", step.key()))
                .role("button")
                .label(format!("Demo: {}", step.label()))
                .checked(active)
                .focusable(true)
                .h(28.0)
                .px(space::S3)
                .center()
                .radius(radius::MD)
                .border(
                    1.0,
                    if active {
                        t.accent_primary
                    } else {
                        t.border_subtle
                    },
                )
                .hover_fill(t.bg_elevated)
                .press_fill(t.border_subtle)
                .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                    s.login_demo(step);
                    kick(tx);
                })
                .child(
                    text(step.label())
                        .font(ty::sm(if active { 650.0 } else { 500.0 }))
                        .color(if active {
                            t.text_primary
                        } else {
                            t.text_secondary
                        }),
                ),
        );
    }
    col()
        .key("login/demo")
        .role("group")
        .label("Demo flow controls")
        .pin(Some(0.0), None, Some(0.0), Some(space::S3))
        .center()
        .gap(space::S2)
        .child(eyebrow(t, "Demo flow · simulates MitID's answers"))
        .child(chips)
}

fn demo_active(l: &Login, step: DemoStep) -> bool {
    matches!(
        (step, l.kind(), l.error),
        (DemoStep::OpenApp, Some(ChallengeKind::OpenApp), _)
            | (DemoStep::Code, Some(ChallengeKind::Code), _)
            | (DemoStep::Qr, Some(ChallengeKind::Qr), _)
            | (
                DemoStep::Approving,
                Some(ChallengeKind::AwaitingApproval),
                _
            )
            | (DemoStep::Rejected, _, Some(LoginError::Rejected))
            | (DemoStep::Expired, _, Some(LoginError::Expired))
            | (DemoStep::BotCheck, _, Some(LoginError::BotCheck))
            | (DemoStep::Offline, _, Some(LoginError::Network))
    )
}
