//! Semantic design tokens (DESIGN §2–§3). Views never contain hex values: they ask the `Theme`
//! for a role (`bg_surface`, `status_cancelled`, …) so Light Mode and community themes (v1.1+)
//! only have to supply another `Theme`. [`ThemeMode`] picks the palette; the Settings preference
//! ([`crate::settings::ThemePref`]) resolves to it, following the OS appearance by default.

use rune::color::{self, oklch};
use rune::tok::TextStyle;
use rune::{Color, Cx};

/// Which palette is active: the Dark and Light columns of DESIGN §2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Which palette this is.
    pub mode: ThemeMode,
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
                mode,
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
            // DESIGN §2's Light column. The status colours darken so the ones that serve as ink
            // (the amber of a time delta) and the `*_text` siblings keep 4.5:1 on white and on the
            // pale tinted lesson fills; the siblings flip from pastel to deep.
            ThemeMode::Light => Theme {
                mode,
                bg_base: hex("#F8F9FA"),
                bg_surface: hex("#FFFFFF"),
                bg_elevated: hex("#F1F3F5"),
                border_subtle: hex("#E2E6EC"),
                text_primary: hex("#111827"),
                text_secondary: hex("#4B5563"),
                accent_primary: hex("#2563EB"),
                accent_solid: hex("#2563EB"),
                on_accent: hex("#FFFFFF"),
                status_cancelled: hex("#DC2626"),
                status_changed: hex("#A04A0B"),
                status_added: hex("#059669"),
                homework: hex("#7C3AED"),
                status_cancelled_text: hex("#B91C1C"),
                status_changed_text: hex("#92400E"),
                status_added_text: hex("#065F46"),
                homework_text: hex("#6D28D9"),
                scrim: Color::BLACK.alpha(0.4),
                qr_ink: hex("#000000"),
                qr_paper: hex("#FFFFFF"),
            },
        }
    }

    #[cfg(test)]
    pub fn light() -> Theme {
        Theme::new(ThemeMode::Light)
    }

    #[cfg(test)]
    pub fn dark() -> Theme {
        Theme::new(ThemeMode::Dark)
    }

    /// A stable, muted hue per subject for the lesson's left strip.
    pub fn subject_hue(&self, subject: &str) -> Color {
        let hash = subject.bytes().fold(0x811c_9dc5_u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        let hue = (hash % 360) as f32;
        match self.mode {
            ThemeMode::Dark => oklch(0.68, 0.09, hue),
            // A deeper tone so the strip and dots stay visible on white.
            ThemeMode::Light => oklch(0.58, 0.10, hue),
        }
    }
}

/// How much of the accent tints the in-progress lesson's fill.
pub const CURRENT_MIX: f32 = 0.08;

/// Applies the theme-wide Rune settings once per view build: the focus ring, Enter activating a
/// focused control (Rune's default is Space only, with Enter going to a default button), and the
/// OS text-size preference (Windows Settings > Accessibility > Text size) as a page zoom, so every
/// size, target and gap grows with the text and the layout reflows into the room left.
pub fn install(cx: &mut Cx<crate::app::App>, t: &Theme) {
    // Text and fields that name no colour follow the palette (white by default).
    cx.foreground(t.text_primary);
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

/// Type scale (DESIGN §3): `xs` 11, `sm` 13, `base` 14, `lg` 18, set with proportional figures.
/// Wrap a style in [`ty::tabular`] where figures must line up (times, grades, percentages,
/// counts and dates that stack in a column). Prose stays proportional: the font's tabular set
/// also gives the hyphen a figure's width, which opens gaps in words such as `A-level`.
pub mod ty {
    use super::TextStyle;

    const TNUM: &str = "'tnum' 1";

    /// An off-scale size for the large-window classes (a maximised window on a big display).
    pub const fn sized(size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight)
    }
    pub const fn xs(weight: f32) -> TextStyle {
        TextStyle::new(11.0, weight)
    }
    pub const fn sm(weight: f32) -> TextStyle {
        TextStyle::new(13.0, weight)
    }
    pub const fn base(weight: f32) -> TextStyle {
        TextStyle::new(14.0, weight)
    }
    pub const fn lg(weight: f32) -> TextStyle {
        TextStyle::new(18.0, weight)
    }
    /// `style` with tabular figures, for numbers that line up vertically.
    pub const fn tabular(style: TextStyle) -> TextStyle {
        style.features(TNUM)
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

    /// Both palettes, named for failure messages.
    fn themes() -> [(&'static str, Theme); 2] {
        [("dark", Theme::dark()), ("light", Theme::light())]
    }

    #[test]
    fn small_text_reaches_aa_on_every_surface_it_sits_on() {
        let mut failures = Vec::new();
        for (mode, t) in themes() {
            let mut check = |what: String, ink: Color, bg: Color| {
                let r = ratio(ink, bg);
                if r < 4.5 {
                    failures.push(format!("{mode}: {what}: {r:.2}"));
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
        }
        assert!(failures.is_empty(), "under 4.5:1: {failures:#?}");
    }

    #[test]
    fn filled_accent_surfaces_carry_readable_text() {
        for (mode, t) in themes() {
            let r = ratio(t.on_accent, t.accent_solid);
            assert!(r >= 4.5, "{mode}: on_accent over accent_solid: {r:.2}");
            let r = ratio(t.accent_primary, t.bg_surface);
            assert!(r >= 4.5, "{mode}: accent text on surface: {r:.2}");
        }
    }

    #[test]
    fn error_banner_text_is_readable() {
        for (mode, t) in themes() {
            let banner = t.bg_surface.mix(t.status_cancelled, 0.12);
            let r = ratio(t.status_cancelled_text, banner);
            assert!(r >= 4.5, "{mode}: retry label on the banner: {r:.2}");
            let r = ratio(t.text_primary.mix(t.text_secondary, 0.3), banner);
            assert!(r >= 4.5, "{mode}: banner body: {r:.2}");
        }
    }

    #[test]
    fn the_switch_off_state_is_visible() {
        for (mode, t) in themes() {
            let r = ratio(t.text_secondary, t.bg_surface);
            assert!(r >= 3.0, "{mode}: switch outline vs card: {r:.2}");
        }
    }

    #[test]
    fn non_text_marks_reach_three_to_one() {
        for (mode, t) in themes() {
            // The status accent bars, the homework dot and the focus ring on the page and cards.
            for (what, color) in [
                ("cancelled", t.status_cancelled),
                ("changed", t.status_changed),
                ("added", t.status_added),
                ("homework", t.homework),
                ("accent", t.accent_primary),
            ] {
                for bg in [t.bg_base, t.bg_surface] {
                    let r = ratio(color, bg);
                    assert!(r >= 3.0, "{mode}: {what} mark: {r:.2}");
                }
            }
        }
    }

    #[test]
    fn the_light_palette_is_light_and_the_dark_one_dark() {
        let (dark, light) = (Theme::dark(), Theme::light());
        assert!(luminance(light.bg_base) > 0.8 && luminance(dark.bg_base) < 0.05);
        assert!(luminance(light.text_primary) < 0.05 && luminance(dark.text_primary) > 0.8);
        assert_eq!(
            (dark.mode, light.mode),
            (super::ThemeMode::Dark, super::ThemeMode::Light)
        );
    }
}
