//! Assignments & Homework view (DESIGN §6.3). There is no assignment model until the Studica
//! sync is mapped, so this is a deliberate empty state that explains what will appear. All
//! wording comes from the message catalogs.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, glyph, muted_badge};
use crate::i18n::{self, I18n, k};
use rune::{El, col, row, text};

pub fn assignments(tr: &I18n, t: &Theme) -> El {
    let groups = [
        i18n::t(tr, k::ASSIGNMENTS_OVERDUE),
        i18n::t(tr, k::ASSIGNMENTS_DUE_TODAY),
        i18n::t(tr, k::ASSIGNMENTS_THIS_WEEK),
        i18n::t(tr, k::ASSIGNMENTS_UPCOMING),
    ];
    let mut preview = row()
        .role("list")
        .label(i18n::t(tr, k::ASSIGNMENTS_GROUPS_LABEL))
        .gap(space::S2);
    for g in groups {
        preview = preview.child(muted_badge(t, &g).role("listitem"));
    }

    col()
        .key("assignments")
        .role("region")
        .label(i18n::t(tr, k::VIEW_ASSIGNMENTS))
        .w_full()
        .h_full()
        .center()
        .gap(space::S3)
        .fill(t.bg_base)
        .child(
            row()
                .size(64.0, 64.0)
                .center()
                .radius(radius::LG + 6.0)
                .fill(t.bg_surface)
                .border(1.0, t.border_subtle)
                .child(glyph(Glyph::CheckSquare, 28.0, t.text_secondary)),
        )
        .child(
            text(i18n::t(tr, k::ASSIGNMENTS_EMPTY_TITLE))
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .mt(space::S2),
        )
        .child(
            text(i18n::t(tr, k::ASSIGNMENTS_EMPTY_BODY))
                .font(ty::base(400.0))
                .color(t.text_secondary),
        )
        .child(preview.mt(space::S3))
        .child(
            text(i18n::t(tr, k::ASSIGNMENTS_EMPTY_HINT))
                .font(ty::sm(400.0))
                .color(t.text_secondary.alpha(0.75))
                .mt(space::S3),
        )
}
