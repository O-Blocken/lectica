//! The lock screen shown while the biometric app lock is engaged (`crate::lock`): what is going
//! on, an Unlock button that reopens the system prompt, the reason a prompt failed, and Sign out
//! as the way out when the phone can no longer unlock.

use super::theme::{Theme, space, ty};
use super::widgets::{ButtonKind, Glyph, button, button_icon, glyph};
use crate::app::App;
use crate::i18n::{self, k};
use crate::lock::Notice;
use rune::{Align, El, ScrollSpec, Tx, col, text};

const CARD_W: f32 = 360.0;

pub fn lock_screen(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let mut card = col()
        .w_full()
        .max_w(CARD_W)
        .items_center()
        .gap(space::S4)
        .child(glyph(Glyph::Lock, 40.0, t.text_secondary))
        .child(
            text(i18n::t(tr, k::LOCK_TITLE))
                .key("lock/title")
                .role("heading")
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .wrap()
                .align(Align::Center),
        )
        .child(
            text(i18n::t(tr, k::LOCK_BODY))
                .font(ty::base(400.0))
                .color(t.text_secondary)
                .wrap()
                .align(Align::Center),
        );
    if let Some(notice) = s.lock.notice {
        let key = match notice {
            Notice::Unavailable => k::LOCK_UNAVAILABLE,
            Notice::Failed => k::LOCK_FAILED,
        };
        card = card.child(
            text(i18n::t(tr, key))
                .key("lock/notice")
                .role("alert")
                .font(ty::sm(500.0))
                .color(t.text_primary)
                .wrap()
                .align(Align::Center),
        );
    }
    let unlock = button_icon(
        t,
        "lock/unlock",
        &i18n::t(tr, k::LOCK_UNLOCK),
        ButtonKind::Primary,
        Glyph::Lock,
    )
    .on_press(|s: &mut App| s.request_unlock());
    let sign_out = button(
        t,
        "lock/sign-out",
        &i18n::t(tr, k::SETTINGS_SIGN_OUT),
        ButtonKind::Ghost,
    )
    .border(1.0, t.border_subtle)
    .on_press_tx(|s: &mut App, tx: &mut Tx| {
        s.sign_out_from_lock();
        tx.focus_when_shown("login/username", false);
    });
    card = card.child(
        col()
            .w_full()
            .gap(space::S2)
            .pt(space::S2)
            .child(unlock)
            .child(sign_out),
    );

    col()
        .key("lock/page")
        .role("main")
        .label(i18n::t(tr, k::LOCK_TITLE))
        .w_full()
        .h_full()
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .grow(1.0)
                .center()
                .px(space::S6)
                .py(space::S6)
                .child(card),
        )
}
