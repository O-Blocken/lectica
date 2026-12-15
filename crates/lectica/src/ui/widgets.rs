//! Small building blocks shared by every view: vector glyphs, buttons, badges and the segmented
//! control. Everything interactive is focusable and carries a role and an accessible label.

use super::theme::{Theme, radius, space, ty};
use rune::tok::TextStyle;
use rune::{
    Color, El, LineCap, Link, LinkPaint, Shape, Span, Tx, canvas, col, el, rich, row, text,
};

/// Line glyphs on a 24×24 grid (Lucide-style geometry), drawn as stroked vector paths so they
/// stay crisp at any scale and take any colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Calendar,
    CheckSquare,
    Swap,
    Refresh,
    Sliders,
    ChevronLeft,
    ChevronRight,
    Book,
    Close,
    Alert,
    Lock,
    Clock,
    Plus,
    Pin,
    User,
    Note,
    Phone,
    SidebarCollapse,
    SidebarExpand,
    Info,
    Paperclip,
    Copy,
    ExternalLink,
    Check,
    CheckCircle,
    GraduationCap,
    ClipboardList,
    Search,
    Zap,
    /// Four tiles: the dashboard.
    Grid,
    /// A pie with a slice out: the absence figures.
    PieChart,
    /// A door with an arrow leaving it: log out.
    LogOut,
    /// Three dots: the phone's "More" tab.
    More,
}

impl Glyph {
    /// The drawing mirrored left to right, for icons that point along the reading direction
    /// (previous/next, the sidebar's collapse, "opens elsewhere"); `None` for the rest, which
    /// keep their drawing in a right-to-left layout.
    fn mirrored_path(self) -> Option<&'static str> {
        Some(match self {
            Glyph::ChevronLeft => Glyph::ChevronRight.path(),
            Glyph::ChevronRight => Glyph::ChevronLeft.path(),
            Glyph::SidebarCollapse => {
                "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M15 3v18 M8 15l3-3-3-3"
            }
            Glyph::SidebarExpand => {
                "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M15 3v18 M10 9l-3 3 3 3"
            }
            Glyph::ExternalLink => {
                "M6 13v6a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-6 M9 3H3v6 M14 14L3 3"
            }
            Glyph::LogOut => "M15 21h4a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2h-4 M8 17l-5-5 5-5 M3 12h12",
            _ => return None,
        })
    }

    fn path(self) -> &'static str {
        match self {
            Glyph::Calendar => {
                "M8 2v4 M16 2v4 M3 10h18 M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z"
            }
            Glyph::CheckSquare => {
                "M9 11l3 3L22 4 M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11"
            }
            Glyph::Swap => "M8 3L4 7l4 4 M4 7h16 M16 21l4-4-4-4 M20 17H4",
            Glyph::Refresh => "M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8 M21 3v5h-5",
            Glyph::Sliders => {
                "M21 4h-7 M10 4H3 M21 12h-9 M8 12H3 M21 20h-5 M12 20H3 M14 2v4 M8 10v4 M16 18v4"
            }
            Glyph::ChevronLeft => "M15 18l-6-6 6-6",
            Glyph::ChevronRight => "M9 18l6-6-6-6",
            Glyph::Book => {
                "M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z M22 3h-6a4 4 0 0 0-4 4v14a3 3 0 0 1 3-3h7z"
            }
            Glyph::Close => "M18 6L6 18 M6 6l12 12",
            Glyph::Alert => {
                "M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z M12 9v4 M12 17h.01"
            }
            Glyph::Lock => {
                "M5 11h14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2z M7 11V7a5 5 0 0 1 10 0v4"
            }
            Glyph::Clock => "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z M12 6v6l4 2",
            Glyph::Plus => "M12 5v14 M5 12h14",
            Glyph::Pin => {
                "M20 10c0 6-8 12-8 12S4 16 4 10a8 8 0 0 1 16 0z M12 13a3 3 0 1 0 0-6 3 3 0 0 0 0 6z"
            }
            Glyph::User => {
                "M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2 M12 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8z"
            }
            Glyph::Note => {
                "M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z M14 3v6h6 M8 13h8 M8 17h5"
            }
            Glyph::SidebarCollapse => {
                "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M9 3v18 M16 15l-3-3 3-3"
            }
            Glyph::SidebarExpand => {
                "M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z M9 3v18 M14 9l3 3-3 3"
            }
            Glyph::Info => "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20z M12 16v-4 M12 8h.01",
            Glyph::Paperclip => {
                "M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48"
            }
            Glyph::Copy => {
                "M20 9h-9a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h9a2 2 0 0 0 2-2v-9a2 2 0 0 0-2-2z M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"
            }
            Glyph::ExternalLink => {
                "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6 M15 3h6v6 M10 14L21 3"
            }
            Glyph::Check => "M20 6L9 17l-5-5",
            Glyph::CheckCircle => "M22 11.08V12a10 10 0 1 1-5.93-9.14 M22 4L12 14.01l-3-3",
            Glyph::GraduationCap => "M22 10v6 M2 10l10-5 10 5-10 5z M6 12v5c3 3 9 3 12 0v-5",
            Glyph::ClipboardList => {
                "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2 M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z M9 12h6 M9 16h4"
            }
            Glyph::Search => "M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z M21 21l-4.35-4.35",
            Glyph::Zap => "M13 2L3 14h9l-1 8 10-12h-9z",
            Glyph::Grid => {
                "M4 3h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z M15 3h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z M15 14h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-5a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1z M4 14h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-5a1 1 0 0 1 1-1z"
            }
            Glyph::PieChart => "M21.21 15.89A10 10 0 1 1 8 2.83 M22 12A10 10 0 0 0 12 2v10z",
            Glyph::LogOut => "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4 M16 17l5-5-5-5 M21 12H9",
            Glyph::More => {
                "M5 13.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M12 13.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z M19 13.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z"
            }
            Glyph::Phone => {
                "M7 2h10a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2z M12 18h.01"
            }
        }
    }
}

/// A decorative glyph (screen readers skip it; give the *control* the label).
pub fn glyph(g: Glyph, size: f32, color: Color) -> El {
    let stroke = (size / 24.0 * 1.9).max(1.2);
    let path = if RTL.get() {
        g.mirrored_path().unwrap_or(g.path())
    } else {
        g.path()
    };
    canvas(
        Shape::new()
            .stroke_svg(path, stroke, LineCap::Round, color)
            .view_box(24.0, 24.0),
    )
    .size(size, size)
}

thread_local! {
    /// Whether the view being built lays out right to left. Rune mirrors layout but not a
    /// vector drawing, so [`glyph`] picks the mirrored drawing of a directional icon itself.
    static RTL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Sets the direction [`glyph`] draws for, at the start of each view build (`ui::view`).
pub fn set_rtl(rtl: bool) {
    RTL.set(rtl);
}

/// A filled dot.
pub fn dot(size: f32, color: Color) -> El {
    el().size(size, size).radius(size / 2.0).fill(color)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Ghost,
}

/// A text button. Attach the handler with `.on_press(..)`.
pub fn button(t: &Theme, key: &str, label: &str, kind: ButtonKind) -> El {
    button_with(t, key, label, kind, None)
}

/// A text button with a leading glyph in the label's colour.
pub fn button_icon(t: &Theme, key: &str, label: &str, kind: ButtonKind, g: Glyph) -> El {
    button_with(t, key, label, kind, Some(g))
}

fn button_with(t: &Theme, key: &str, label: &str, kind: ButtonKind, g: Option<Glyph>) -> El {
    let (fill, hover, ink, border) = match kind {
        ButtonKind::Primary => (
            t.accent_solid,
            t.accent_solid.mix(Color::WHITE, 0.12),
            t.on_accent,
            t.accent_solid,
        ),
        ButtonKind::Ghost => (
            Color::TRANSPARENT,
            t.bg_elevated,
            t.text_secondary,
            Color::TRANSPARENT,
        ),
    };
    let mut button = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(36.0)
        .px(space::S4)
        .center()
        .gap(space::S2)
        .radius(radius::MD)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .press_fill(fill.mix(Color::BLACK, 0.15));
    if let Some(g) = g {
        button = button.child(glyph(g, 15.0, ink));
    }
    button.child(text(label).font(ty::base(600.0)).color(ink))
}

/// A square icon-only button; the label is what assistive technology and tooltips read.
pub fn icon_button(t: &Theme, key: &str, label: &str, g: Glyph, size: f32) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(size, size)
        .center()
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .child(glyph(g, size * 0.55, t.text_secondary))
}

/// A small pill: `ink` text on a tinted `color` fill. `ink` is the status colour's `*_text`
/// sibling, so the 11 px label keeps 4.5:1 on every lesson fill it can land on.
pub fn badge(label: &str, color: Color, ink: Color) -> El {
    badge_sized(label, color, ink, 11.0)
}

/// [`badge`] with a `px` label, its height and padding following the type size (11 px: 18 tall).
pub fn badge_sized(label: &str, color: Color, ink: Color, px: f32) -> El {
    row()
        .h((px * 1.65).round())
        .px((px * 0.55).round())
        .shrink()
        .center()
        .radius(radius::SM)
        .fill(color.alpha(0.16))
        // Shrinks with an ellipsis rather than spilling out of a narrow lesson block.
        .child(
            text(label)
                .font(ty::sized(px, 600.0))
                .color(ink)
                .truncate()
                .shrink()
                .grow(1.0),
        )
}

/// The muted inline variant for minor changes (`Teacher: ABC → DEF`, `Note updated`).
pub fn muted_badge(t: &Theme, label: &str) -> El {
    muted_badge_sized(t, label, 11.0)
}

/// [`muted_badge`] with a `px` label.
pub fn muted_badge_sized(t: &Theme, label: &str, px: f32) -> El {
    row()
        .h((px * 1.65).round())
        .px((px * 0.55).round())
        .shrink()
        .center()
        .radius(radius::SM)
        .border(1.0, t.border_subtle)
        .child(
            text(label)
                .font(ty::sized(px, 500.0))
                .color(t.text_secondary)
                .truncate()
                .shrink()
                .grow(1.0),
        )
}

/// One option of a segmented control. `group` names the radio group for assistive technology.
pub fn segment(t: &Theme, key: &str, label: &str, active: bool) -> El {
    let ink = if active {
        t.text_primary
    } else {
        t.text_secondary
    };
    row()
        .key(key)
        .role("radio")
        .label(label)
        .checked(active)
        .focusable(true)
        // A click must not park focus in the group: its arrows select a segment, while the
        // window-level Left/Right step the period right after a click on Week or Day.
        .keyboard_focus_only()
        .focus_selected(active)
        .h(26.0)
        .px(space::S4)
        .center()
        .radius(radius::MD - 1.0)
        .fill(if active {
            t.bg_elevated
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if active {
                t.border_subtle
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { t.bg_elevated } else { t.bg_surface })
        .child(
            text(label)
                .font(ty::sm(if active { 600.0 } else { 500.0 }))
                .color(ink),
        )
}

/// The track that holds segments. It is one Tab stop (on the active segment); Left and Right
/// move between the segments and select them, as a native radio group does.
pub fn segmented(t: &Theme, label: &str, segments: Vec<El>) -> El {
    segmented_keyed(t, "topbar/segmented", label, segments)
}

/// [`segmented`] with its own element key, for a second toggle on a page.
pub fn segmented_keyed(t: &Theme, key: &str, label: &str, segments: Vec<El>) -> El {
    row()
        .key(key)
        .role("radiogroup")
        .label(label)
        .focus_group()
        .padding(2.0)
        .gap(2.0)
        .radius(radius::MD + 2.0)
        .fill(t.bg_base)
        .border(1.0, t.border_subtle)
        .children(segments)
}

/// A keycap-style hint (`4`).
pub fn keycap(t: &Theme, label: &str) -> El {
    row()
        .min_w(18.0)
        .h(18.0)
        .px(5.0)
        .center()
        .radius(radius::SM)
        .border(1.0, t.border_subtle)
        .child(text(label).font(ty::xs(500.0)).color(t.text_secondary))
}

/// Section label: small, uppercase-looking, muted. A level-2 heading for assistive technology
/// (the accessible name keeps the original case).
pub fn eyebrow(t: &Theme, label: &str) -> El {
    eyebrow_at(t, label, 2)
}

/// [`eyebrow`] at an explicit heading `level`.
pub fn eyebrow_at(t: &Theme, label: &str, level: u32) -> El {
    text(label.to_uppercase())
        .role("heading")
        .level(level)
        .label(label)
        .font(TextStyle::new(11.0, 600.0).tracking(0.6))
        .color(t.text_secondary)
}

/// A small numbered disc for steps (decorative: the step's heading carries the order in words).
pub fn number_disc(t: &Theme, label: &str) -> El {
    row()
        .size(24.0, 24.0)
        .center()
        .radius(12.0)
        .fill(t.bg_elevated)
        .border(1.0, t.border_subtle)
        .a11y_hidden()
        .child(text(label).font(ty::sm(650.0)).color(t.text_primary))
}

/// A horizontal hairline.
pub fn rule(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.border_subtle)
}

/// An on/off switch row: label and optional description on the left, the switch on the right.
/// The whole row is the control (role `switch`), so the hit target is the full 52 px row.
pub fn toggle_row(
    t: &Theme,
    key: &str,
    label: &str,
    description: &str,
    on: bool,
    flip: fn(&mut crate::app::App),
) -> El {
    let (w, h, knob) = (38.0, 22.0, 18.0);
    let inset = (h - knob) / 2.0;
    let switch = el()
        .key(format!("{key}/switch"))
        .size(w, h)
        .radius(h / 2.0)
        .fill(if on { t.accent_solid } else { t.border_subtle })
        .border(1.0, if on { t.accent_solid } else { t.text_secondary })
        .a11y_hidden()
        .child(
            el().key(format!("{key}/knob"))
                .size(knob, knob)
                .absolute(if on { w - knob - inset } else { inset }, inset - 1.0)
                .radius(knob / 2.0)
                .fill(if on { t.on_accent } else { t.text_secondary }),
        );
    row()
        .key(key)
        .role("switch")
        .label(label)
        .description(description)
        .checked(on)
        .focusable(true)
        .w_full()
        .min_h(52.0)
        .px(space::S4)
        .py(space::S3)
        .center_y()
        .gap(space::S4)
        .radius(radius::MD)
        .hover_fill(t.bg_elevated)
        .press_fill(t.border_subtle)
        .on_press(flip)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .a11y_hidden()
                .child(text(label).font(ty::base(600.0)).color(t.text_primary))
                .child(
                    text(description)
                        .font(ty::sm(400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        )
        .child(switch)
}

/// `content` as text whose web addresses ([`crate::links`]) are links: in the accent colour,
/// underlined while hovered, focused or pressed, and opened in the browser (Android: the app
/// that handles the address). Callers style and wrap it like any [`text`].
pub fn linked_text(t: &Theme, content: String) -> El {
    let found = crate::links::find(&content);
    if found.is_empty() {
        return text(content);
    }
    let spans = found
        .iter()
        .map(|f| Span::new(f.range.start, f.range.end).color(t.accent_primary))
        .collect();
    let mut linked = rich(content, spans);
    for f in found {
        let hover = LinkPaint::new().underline(t.accent_primary);
        let pressed = LinkPaint::new()
            .underline(t.accent_primary)
            .bg(t.border_subtle);
        linked = linked.link(
            Link::new(f.range, f.url.clone())
                .href(f.url)
                .hover(hover)
                .pressed(pressed),
        );
    }
    linked.on_link(|_: &mut crate::app::App, url: &str, tx: &mut Tx| {
        // The address can carry personal tokens: only the failure is logged, never the URL.
        if let Err(error) = tx.open_url(url) {
            tracing::warn!(%error, "opening a link failed");
        }
    })
}
