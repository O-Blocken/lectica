//! Semantic design tokens (DESIGN §2–§3). Views never contain hex values: they ask the `Theme`
//! for a role (`bg_surface`, `status_cancelled`, …) so Light Mode and community themes (v1.1+)
//! only have to supply another `Theme`.

use rune::color::{self, oklch};
use rune::tok::TextStyle;
use rune::{Color, Cx};

/// Which palette is active. Only Dark ships in v1.0; the Light column of DESIGN §2 is already
/// in the token set, so adding it later is one more arm in [`Theme::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Main window background.
    pub bg_base: Color,
    /// Cards, sidebar, schedule grid.
    pub bg_surface: Color,
    /// Modals, popovers, hover states.
    pub bg_elevated: Color,
    /// Grid lines, dividers.
    pub border_subtle: Color,
    /// Titles, subject names, times.
    pub text_primary: Color,
    /// Rooms, teachers, metadata.
    pub text_secondary: Color,
    /// Active nav, current-time indicator, primary CTA.
    pub accent_primary: Color,
    /// Text and icons drawn on `accent_primary`.
    pub on_accent: Color,
    pub status_cancelled: Color,
    pub status_changed: Color,
    pub status_added: Color,
    /// Homework / attachment indicator.
    pub homework: Color,
    /// Dimming layer behind the slide-over.
    pub scrim: Color,
    /// QR code ink and paper (always max contrast, whatever the theme).
    pub qr_ink: Color,
    pub qr_paper: Color,
}

fn hex(s: &str) -> Color {
    color::hex(s).unwrap_or(Color::BLACK)
}

impl Theme {
    pub fn new(mode: ThemeMode) -> Theme {
        match mode {
            ThemeMode::Dark => Theme {
                bg_base: hex("#0F1115"),
                bg_surface: hex("#161920"),
                bg_elevated: hex("#1F242E"),
                border_subtle: hex("#262B36"),
                text_primary: hex("#F3F4F6"),
                text_secondary: hex("#9CA3AF"),
                accent_primary: hex("#3B82F6"),
                on_accent: hex("#FFFFFF"),
                status_cancelled: hex("#EF4444"),
                status_changed: hex("#F59E0B"),
                status_added: hex("#10B981"),
                homework: hex("#8B5CF6"),
                scrim: Color::BLACK.alpha(0.5),
                qr_ink: hex("#000000"),
                qr_paper: hex("#FFFFFF"),
            },
        }
    }

    pub fn dark() -> Theme {
        Theme::new(ThemeMode::Dark)
    }

    /// A stable, muted hue per subject for the lesson's left strip.
    pub fn subject_hue(&self, subject: &str) -> Color {
        let hash = subject.bytes().fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        let hue = (hash % 360) as f32;
        oklch(0.68, 0.09, hue)
    }
}

/// Applies the theme-wide Rune settings (focus ring) once per view build.
pub fn install(cx: &mut Cx<crate::app::App>, t: &Theme) {
    cx.focus_ring(2.0, 1.0, t.accent_primary);
}

/// Spacing grid: a strict 4 px base unit (DESIGN §3).
pub mod space {
    pub const S1: f32 = 4.0;
    pub const S2: f32 = 8.0;
    pub const S3: f32 = 12.0;
    pub const S4: f32 = 16.0;
    pub const S6: f32 = 24.0;
}

pub mod radius {
    pub const SM: f32 = 4.0;
    pub const MD: f32 = 6.0;
    pub const LG: f32 = 10.0;
}

/// Type scale (DESIGN §3): `xs` 11, `sm` 13, `base` 14, `lg` 18. Every style turns on tabular
/// figures so timestamps, rooms and counts line up vertically.
pub mod ty {
    use super::TextStyle;

    const TNUM: &str = "'tnum' 1";

    pub const fn xs(weight: f32) -> TextStyle {
        TextStyle::new(11.0, weight).features(TNUM)
    }
    pub const fn sm(weight: f32) -> TextStyle {
        TextStyle::new(13.0, weight).features(TNUM)
    }
    pub const fn base(weight: f32) -> TextStyle {
        TextStyle::new(14.0, weight).features(TNUM)
    }
    pub const fn lg(weight: f32) -> TextStyle {
        TextStyle::new(18.0, weight).features(TNUM)
    }
}
