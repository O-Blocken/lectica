//! Assignments & Homework view (DESIGN §6.3). There is no assignment model until the Studica
//! sync is mapped, so this is a deliberate empty state that explains what will appear.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, glyph, muted_badge};
use rune::{El, col, row, text};

pub fn assignments(t: &Theme) -> El {
    let groups = ["Overdue", "Due today", "This week", "Upcoming"];
    let mut preview = row().role("list").label("Groups to come").gap(space::S2);
    for g in groups {
        preview = preview.child(muted_badge(t, g).role("listitem"));
    }

    col()
        .key("assignments")
        .role("region")
        .label("Assignments")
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
            text("No assignments yet")
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .mt(space::S2),
        )
        .child(
            text("Assignments arrive once Studica sync is connected.")
                .font(ty::base(400.0))
                .color(t.text_secondary),
        )
        .child(preview.mt(space::S3))
        .child(
            text("Until then, lessons with homework carry a book icon in the Schedule.")
                .font(ty::sm(400.0))
                .color(t.text_secondary.alpha(0.75))
                .mt(space::S3),
        )
}
