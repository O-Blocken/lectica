//! The "Log out?" confirmation behind the sidebar's Log out button: a small modal dialog that
//! says what logging out removes, with Cancel (focused first, so Enter by accident keeps the
//! session) and Log out, which runs the regular sign-out flow (`App::sign_out`). Escape, a click
//! on the backdrop and Cancel close it and focus returns to the Log out button.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, button, button_icon, glyph};
use crate::app::{App, Screen};
use crate::i18n::{self, k};
use rune::{El, ScrollSpec, Tx, col, el, row, text};

/// The dialog's width on a large window.
const DIALOG_W: f32 = 400.0;
/// Button height on the phone layout (thumb-sized).
const PHONE_BUTTON_H: f32 = 48.0;

/// The dialog over everything, while [`App::logout_confirm`] is set.
pub fn dialog(s: &App, t: &Theme, phone: bool) -> Option<El> {
    if !s.logout_confirm || s.screen != Screen::Main {
        return None;
    }
    let tr = s.tr();
    let title = i18n::t(tr, k::LOGOUT_TITLE);
    let body = i18n::t(tr, k::LOGOUT_BODY);
    let cancel = button(
        t,
        "logout/cancel",
        &i18n::t(tr, k::LOGOUT_CANCEL),
        ButtonKind::Ghost,
    )
    .border(1.0, t.border_subtle)
    .autofocus()
    .on_press(|s: &mut App| s.cancel_logout());
    let confirm = button_icon(
        t,
        "logout/confirm",
        &i18n::t(tr, k::LOGOUT_CONFIRM),
        ButtonKind::Primary,
        Glyph::LogOut,
    )
    .on_press_tx(|s: &mut App, tx: &mut Tx| {
        s.confirm_logout();
        tx.focus_when_shown("login/username", false);
    });
    let actions = if phone {
        col()
            .w_full()
            .gap(space::S2)
            .child(confirm.w_full().h(PHONE_BUTTON_H))
            .child(cancel.w_full().h(PHONE_BUTTON_H))
    } else {
        row()
            .w_full()
            .gap(space::S2)
            .justify_end()
            .flex_wrap()
            .child(cancel)
            .child(confirm)
    };
    let card = col()
        .key("logout")
        .role("alertdialog")
        .label(title.clone())
        .description(body.clone())
        .focus_return("logout")
        .modal(true, |s: &mut App| s.cancel_logout())
        .w_full()
        .max_w(DIALOG_W)
        .padding(space::S6)
        .gap(space::S4)
        .radius(radius::LG)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
        .shadow(0.0, 24.0, rune::Color::BLACK.alpha(0.5))
        .child(
            row()
                .gap(space::S3)
                .center_y()
                .child(
                    row()
                        .size(36.0, 36.0)
                        .min_w(36.0)
                        .center()
                        .radius(radius::LG)
                        .fill(t.status_changed.alpha(0.16))
                        .a11y_hidden()
                        .child(glyph(Glyph::LogOut, 18.0, t.status_changed_text)),
                )
                .child(
                    text(title)
                        .key("logout/title")
                        .role("heading")
                        .level(2)
                        .font(ty::lg(650.0))
                        .color(t.text_primary)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        )
        .child(
            text(body)
                .key("logout/body")
                .font(ty::base(400.0))
                .color(t.text_secondary)
                .wrap(),
        )
        .child(actions);
    Some(
        el().key("logout/overlay")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("logout/scrim")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .fill(t.scrim),
            )
            .child(
                col()
                    .key("logout/scroll")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .scroll(ScrollSpec::default())
                    .child(
                        col()
                            .w_full()
                            .grow(1.0)
                            .center()
                            .px(if phone { space::S4 } else { space::S6 })
                            .py(space::S6)
                            .child(card),
                    ),
            ),
    )
}
