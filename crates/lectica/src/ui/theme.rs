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
    /// Rooms, teachers, metadata. Held at 4.5:1 or better on every lesson fill, including the
    /// in-progress lesson with a status tint (the mixes are linear-light, so they run brighter
    /// than an sRGB estimate suggests).
    pub text_secondary: Color,
    /// Active nav, current-time indicator, primary CTA.
    pub accent_primary: Color,
    /// Filled surfaces in the accent hue (primary buttons, the today marker, the now pill):
    /// dark enough that `on_accent` text on it reaches 4.5:1.
    pub accent_solid: Color,
    /// Text and icons drawn on `accent_solid`.
    pub on_accent: Color,
    pub status_cancelled: Color,
    pub status_changed: Color,
    pub status_added: Color,
    /// Homework / attachment indicator.
    pub homework: Color,
    /// Lighter siblings of the status colours for small text on their own tinted pills and
    /// lesson fills, where the saturated colour falls under 4.5:1.
    pub status_cancelled_text: Color,
    pub status_changed_text: Color,
    pub status_added_text: Color,
    pub homework_text: Color,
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
                text_secondary: hex("#AEB4C0"),
                accent_primary: hex("#3B82F6"),
                accent_solid: hex("#2563EB"),
                on_accent: hex("#FFFFFF"),
                status_cancelled: hex("#EF4444"),
                status_changed: hex("#F59E0B"),
                status_added: hex("#10B981"),
                homework: hex("#8B5CF6"),
                status_cancelled_text: hex("#FECACA"),
                status_changed_text: hex("#FDE68A"),
                status_added_text: hex("#A7F3D0"),
                homework_text: hex("#C4B5FD"),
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

/// How much of the accent tints the in-progress lesson's fill.
pub const CURRENT_MIX: f32 = 0.08;

/// Applies the theme-wide Rune settings once per view build: the focus ring, Enter activating a
/// focused control (Rune's default is Space only, with Enter going to a default button), and the
/// OS text-size preference (Windows Settings > Accessibility > Text size) as a page zoom, so every
/// size, target and gap grows with the text and the layout reflows into the room left.
pub fn install(cx: &mut Cx<crate::app::App>, t: &Theme) {
    cx.focus_ring(2.0, 1.0, t.accent_primary);
    cx.press_on_return();
    cx.zoom(cx.system_text_scale());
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

    /// An off-scale size for the large-window classes (a maximised window on a big display);
    /// tabular figures like the rest of the scale.
    pub const fn sized(size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight).features(TNUM)
    }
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

/// WCAG contrast ratio of two tokens, for the accessibility tests in sibling modules.
#[cfg(test)]
pub(crate) fn contrast(a: Color, b: Color) -> f64 {
    tests::ratio(a, b)
}

#[cfg(test)]
mod tests {
    //! WCAG 2.x contrast of the tokens against the surfaces they are drawn on. Small text needs
    //! 4.5:1, non-text indicators 3:1.

    use super::{CURRENT_MIX, Theme};
    use rune::Color;

    /// Relative luminance. Rune colours are already linear-light sRGB, so no gamma decode.
    fn luminance(c: Color) -> f64 {
        0.2126 * f64::from(c.r) + 0.7152 * f64::from(c.g) + 0.0722 * f64::from(c.b)
    }

    pub(crate) fn ratio(a: Color, b: Color) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Every surface small text can sit on: the three app backgrounds, the status-tinted lesson
    /// fills and the in-progress lesson (accent mix) over each of them. (A cancelled lesson is
    /// never in progress.)
    fn surfaces(t: &Theme) -> Vec<(&'static str, Color)> {
        let now = |fill: Color| fill.mix(t.accent_primary, CURRENT_MIX);
        let cancelled = t.bg_elevated.mix(t.status_cancelled, 0.09);
        let changed = t.bg_elevated.mix(t.status_changed, 0.06);
        let added = t.bg_elevated.mix(t.status_added, 0.07);
        vec![
            ("base", t.bg_base),
            ("surface", t.bg_surface),
            ("elevated", t.bg_elevated),
            ("cancelled lesson", cancelled),
            ("changed lesson", changed),
            ("added lesson", added),
            ("current lesson", now(t.bg_elevated)),
            ("current changed lesson", now(changed)),
            ("current added lesson", now(added)),
        ]
    }

    #[test]
    fn small_text_reaches_aa_on_every_surface_it_sits_on() {
        let t = Theme::dark();
        let mut failures = Vec::new();
        let mut check = |what: String, ink: Color, bg: Color| {
            let r = ratio(ink, bg);
            if r < 4.5 {
                failures.push(format!("{what}: {r:.2}"));
            }
        };
        for (name, bg) in surfaces(&t) {
            // Teacher initials, rooms, muted badges, timestamps, homework, time deltas.
            check(format!("text_secondary on {name}"), t.text_secondary, bg);
            check(format!("text_primary on {name}"), t.text_primary, bg);
            check(format!("homework_text on {name}"), t.homework_text, bg);
            check(format!("status_changed on {name}"), t.status_changed, bg);
            // Change badges: ink on a 16% tint of the status colour over the surface.
            if name != "base" {
                for (label, color, ink) in [
                    ("cancelled", t.status_cancelled, t.status_cancelled_text),
                    ("changed", t.status_changed, t.status_changed_text),
                    ("added", t.status_added, t.status_added_text),
                ] {
                    check(format!("{label} badge on {name}"), ink, bg.mix(color, 0.16));
                }
            }
        }
        assert!(failures.is_empty(), "under 4.5:1: {failures:#?}");
    }

    #[test]
    fn filled_accent_surfaces_carry_readable_text() {
        let t = Theme::dark();
        let r = ratio(t.on_accent, t.accent_solid);
        assert!(r >= 4.5, "on_accent over accent_solid: {r:.2}");
        let r = ratio(t.accent_primary, t.bg_surface);
        assert!(r >= 4.5, "accent text on surface: {r:.2}");
    }

    #[test]
    fn error_banner_text_is_readable() {
        let t = Theme::dark();
        let banner = t.bg_surface.mix(t.status_cancelled, 0.12);
        let r = ratio(t.status_cancelled_text, banner);
        assert!(r >= 4.5, "retry label on the banner: {r:.2}");
        let r = ratio(t.text_primary.mix(t.text_secondary, 0.3), banner);
        assert!(r >= 4.5, "banner body: {r:.2}");
    }

    #[test]
    fn the_switch_off_state_is_visible() {
        let t = Theme::dark();
        let r = ratio(t.text_secondary, t.bg_surface);
        assert!(r >= 3.0, "switch outline vs card: {r:.2}");
    }
}
