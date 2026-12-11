//! Building blocks local to the sign-in views: the size metrics (regular and large windows), the
//! brand lockup, the card, buttons and field sized for a sign-in (taller than the dense app's),
//! and the waiting indicator. Colours, spacing and radii come from the shared theme tokens;
//! only the sizes in [`Metrics`] are new.

use super::strings;
use crate::ui::login_flow::SizeClass;
use crate::ui::theme::{Theme, ThemeMode, radius, space};
use crate::ui::widgets::{ButtonKind, Glyph, button, glyph};
use rune::tok::TextStyle;
use rune::{Align, Beat, Color, El, LoopSpec, Sequence, col, el, row, text};

/// Every size the sign-in uses, per window-size class. All on the 4 pt grid.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    /// Card width for every state except the QR code.
    pub card_w: f32,
    /// The QR state puts the code beside its instructions.
    pub wide_w: f32,
    pub pad: f32,
    /// Vertical room above the brand and below the footer line.
    pub page_pad: f32,
    /// Space between the card's sections (header, form, footer).
    pub section: f32,
    /// Space between the controls of one form.
    pub form_gap: f32,
    /// Height of the primary and secondary buttons and of the username field.
    pub control_h: f32,
    pub tile: f32,
    pub glyph: f32,
    pub mark: f32,
    /// The QR tile aims at this many points a side.
    pub qr_side: f32,
    title: f32,
    body: f32,
    small: f32,
    brand: f32,
    code: f32,
}

impl Metrics {
    pub fn of(class: SizeClass) -> Metrics {
        match class {
            SizeClass::Compact => Metrics {
                card_w: 440.0,
                wide_w: 720.0,
                pad: 28.0,
                page_pad: 16.0,
                section: 20.0,
                form_gap: 16.0,
                control_h: 40.0,
                tile: 48.0,
                glyph: 24.0,
                mark: 32.0,
                qr_side: 224.0,
                title: 20.0,
                body: 14.0,
                small: 13.0,
                brand: 18.0,
                code: 32.0,
            },
            SizeClass::Regular => Metrics {
                card_w: 460.0,
                wide_w: 760.0,
                pad: 36.0,
                page_pad: 24.0,
                section: 28.0,
                form_gap: 20.0,
                control_h: 44.0,
                tile: 56.0,
                glyph: 26.0,
                mark: 36.0,
                qr_side: 288.0,
                title: 22.0,
                body: 14.0,
                small: 13.0,
                brand: 20.0,
                code: 36.0,
            },
            SizeClass::Large => Metrics {
                card_w: 560.0,
                wide_w: 960.0,
                pad: 48.0,
                page_pad: 32.0,
                section: 36.0,
                form_gap: 24.0,
                control_h: 52.0,
                tile: 72.0,
                glyph: 32.0,
                mark: 44.0,
                qr_side: 380.0,
                title: 28.0,
                body: 16.0,
                small: 14.0,
                brand: 24.0,
                code: 44.0,
            },
        }
    }

    fn style(size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight)
            .lh((size * 1.45).round())
            .features("'tnum' 1")
    }

    pub fn title(&self) -> TextStyle {
        TextStyle::new(self.title, 650.0).lh((self.title * 1.25).round())
    }
    pub fn body(&self, weight: f32) -> TextStyle {
        Self::style(self.body, weight)
    }
    pub fn small(&self, weight: f32) -> TextStyle {
        Self::style(self.small, weight)
    }
    pub fn code(&self) -> TextStyle {
        TextStyle::new(self.code, 700.0)
            .features("'tnum' 1")
            .tracking(4.0)
    }
}

pub const CARD_RADIUS: f32 = 16.0;

pub fn brand(t: &Theme, m: &Metrics) -> El {
    let style = TextStyle::new(m.brand, 700.0).lh((m.brand * 1.2).round());
    row()
        .key("login/brand")
        .center_y()
        .gap(space::S3)
        .child(
            row()
                .size(m.mark, m.mark)
                .center()
                .radius(m.mark * 0.28)
                .fill(t.accent_solid)
                .a11y_hidden()
                .child(text(strings::APP_INITIAL).font(style).color(t.on_accent)),
        )
        .child(text(strings::APP_NAME).font(style).color(t.text_primary))
}

/// The card every state sits in; `label` names it for assistive technology.
pub fn card(t: &Theme, m: &Metrics, label: &str, max_w: f32) -> El {
    col()
        .key("login/card")
        .role("form")
        .label(label)
        .w_full()
        .max_w(max_w)
        .padding(m.pad)
        .gap(m.section)
        .radius(CARD_RADIUS)
        .fill(t.bg_surface)
        .border(1.0, t.border_subtle)
}

pub fn title(t: &Theme, m: &Metrics, label: &str, align: Align) -> El {
    text(label)
        .key("login/title")
        .role("heading")
        .level(1)
        .font(m.title())
        .color(t.text_primary)
        .wrap()
        .align(align)
}

pub fn subtitle(t: &Theme, m: &Metrics, body: &str, align: Align) -> El {
    text(body)
        .font(m.body(400.0))
        .color(t.text_secondary)
        .wrap()
        .align(align)
}

/// Centered heading block: an optional tile, the title and one explanatory paragraph.
pub fn header(t: &Theme, m: &Metrics, tile: Option<El>, heading: &str, body: &str) -> El {
    let mut block = col().w_full().items_center().gap(space::S2);
    if let Some(tile) = tile {
        block = block.child(tile.mb(space::S2));
    }
    block
        .child(title(t, m, heading, Align::Center).w_full())
        .child(subtitle(t, m, body, Align::Center).w_full())
}

/// A rounded tile holding a large glyph: the visual anchor of the non-QR states. `ink` is the
/// glyph colour; the tile is a faint wash of it.
pub fn icon_tile(t: &Theme, m: &Metrics, key: &str, g: Glyph, ink: Color) -> El {
    row()
        .key(key)
        .size(m.tile, m.tile)
        .center()
        .radius(radius::LG + 4.0)
        .fill(t.bg_surface.mix(ink, 0.14))
        .border(1.0, t.bg_surface.mix(ink, 0.35))
        .a11y_hidden()
        .child(glyph(g, m.glyph, ink))
}

/// The solid call to action: one per state, full width.
pub fn primary(t: &Theme, m: &Metrics, key: &str, label: &str) -> El {
    button(t, key, label, ButtonKind::Primary)
        .h(m.control_h)
        .w_full()
        .radius(radius::MD + 2.0)
        .default_button()
}

/// The quiet alternative to the primary action (or the only action while waiting).
pub fn secondary(t: &Theme, m: &Metrics, key: &str, label: &str) -> El {
    button(t, key, label, ButtonKind::Ghost)
        .h(m.control_h)
        .min_w(160.0)
        .radius(radius::MD + 2.0)
        .border(1.0, t.border_subtle.mix(t.text_secondary, 0.35))
}

/// The border of a text field: clearly visible against the card (3:1 or better in both modes),
/// brighter on hover, accent while focused. The light card is white, so its border needs a much
/// larger share of the secondary ink than the dark card's.
pub fn field_border(t: &Theme) -> Color {
    let share = match t.mode {
        ThemeMode::Dark => 0.5,
        ThemeMode::Light => 0.85,
    };
    t.bg_surface.mix(t.text_secondary, share)
}

/// The placeholder ink of a text field: the secondary ink, softened so it reads as a hint but
/// still 4.5:1 against the field's fill in both modes.
pub fn placeholder_ink(t: &Theme) -> Color {
    t.text_secondary.alpha(placeholder_alpha(t))
}

/// How much of the secondary ink a placeholder keeps (the rest shows the field's fill).
pub fn placeholder_alpha(t: &Theme) -> f32 {
    match t.mode {
        ThemeMode::Dark => 0.8,
        ThemeMode::Light => 0.95,
    }
}

/// Text colour for the short reassurances: between secondary and primary, easy to read.
pub fn note_ink(t: &Theme) -> Color {
    t.text_primary.mix(t.text_secondary, 0.45)
}

/// A glyph and a short sentence, centred on one line (wrapping under the glyph's edge when the
/// sentence is long). The glyph box matches the line height so the two share a centre line.
pub fn note(t: &Theme, m: &Metrics, g: Glyph, body: &str) -> El {
    let line = m.small(500.0).line_px();
    row()
        .w_full()
        .center()
        .gap(space::S2)
        .child(row().size(line, line).center().a11y_hidden().child(glyph(
            g,
            line - 2.0,
            note_ink(t),
        )))
        .child(
            text(body)
                .font(m.small(500.0))
                .color(note_ink(t))
                .wrap()
                .shrink(),
        )
}

pub fn rule_line(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.border_subtle)
}

const TRACK_W: f32 = 240.0;
const BAR_W: f32 = 72.0;
/// One sweep there and back. Under Reduce Motion the runtime holds the first pose, so the line
/// of status text next to it carries the meaning on its own.
const SWEEP: &[Beat] = &[
    Beat::new(0.0).translate(0.0, 0.0),
    Beat::new(1.4).translate(TRACK_W - BAR_W, 0.0),
    Beat::new(2.8).translate(0.0, 0.0),
];

/// "Still working" feedback: a status line (announced politely) over a thin indeterminate bar
/// that sweeps on the render thread.
pub fn waiting(t: &Theme, m: &Metrics, label: &str, align: Align) -> El {
    let block = col().key("login/status").gap(space::S3);
    let block = if align == Align::Center {
        block.items_center()
    } else {
        block.items_start()
    };
    block
        .child(
            text(label)
                .key("login/status-text")
                .role("status")
                .font(m.small(500.0))
                .color(t.text_secondary)
                .align(align)
                .wrap(),
        )
        .child(
            row()
                .key("login/progress")
                .a11y_hidden()
                .w(TRACK_W)
                .h(4.0)
                .radius(2.0)
                .fill(t.border_subtle)
                .child(
                    el().key("login/progress-bar")
                        .w(BAR_W)
                        .h(4.0)
                        .radius(2.0)
                        .fill(t.accent_primary)
                        .looping(LoopSpec::sequence(Sequence::new(SWEEP).repeating())),
                ),
        )
}
