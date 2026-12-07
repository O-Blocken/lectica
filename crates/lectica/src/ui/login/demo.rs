//! The demo's stand-in for MitID's answers: jump the scripted flow to any state. Shown in demo
//! mode only, as its own band at the bottom edge: amber-tinted, labelled "Demo", and separated
//! by a rule, so it never reads as part of the real sign-in. Goes away with the scripted driver.

use super::strings;
use crate::app::App;
use crate::ui::login_flow::{ChallengeKind, DemoStep, Login, LoginError};
use crate::ui::theme::{Theme, radius, space, ty};
use crate::ui::widgets::badge;
use rune::{El, Tx, col, row, text};
use std::time::Duration;

pub fn demo_strip(l: &Login, t: &Theme) -> El {
    let mut chips = row().w_full().flex_wrap().gap(space::S2).center_y();
    for step in DemoStep::ALL {
        let active = is_active(l, step);
        chips = chips.child(
            row()
                .key(format!("login/demo/{}", step.key()))
                .role("button")
                .label(format!("{}{}", strings::DEMO_CHIP_PREFIX, step.label()))
                .checked(active)
                .focusable(true)
                .h(28.0)
                .px(space::S3)
                .center()
                .radius(radius::MD)
                .fill(if active {
                    t.bg_elevated
                } else {
                    rune::Color::TRANSPARENT
                })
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
                    tx.wake_after(Duration::ZERO);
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
        .label(strings::DEMO_GROUP_LABEL)
        .w_full()
        .px(space::S6)
        .py(space::S3)
        .gap(space::S2)
        .fill(t.bg_base.mix(t.status_changed, 0.07))
        .border_sides([0.0, 1.0, 0.0, 0.0], t.status_changed.alpha(0.45))
        .child(
            row()
                .center_y()
                .gap(space::S3)
                .child(badge(
                    strings::DEMO_BADGE,
                    t.status_changed,
                    t.status_changed_text,
                ))
                .child(
                    text(strings::DEMO_CAPTION)
                        .font(ty::sm(400.0))
                        .color(t.text_secondary),
                ),
        )
        .child(chips)
}

fn is_active(l: &Login, step: DemoStep) -> bool {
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
