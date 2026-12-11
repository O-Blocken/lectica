//! The two-frame MitID QR code: white tile, crisp whole-device-pixel modules, and the small
//! "which image is showing" indicator. Both frames stay in the tree; their opacities are
//! [`Live`] values flipped from `poll` (see `QrPlayer`), so alternating them rebuilds nothing.

use super::parts::Metrics;
use super::strings;
use crate::ui::login_flow::Login;
use crate::ui::theme::{Theme, ThemeMode, space};
use mitid_auth::qr::QrFrame;
use rune::{Align, El, Live, Shape, canvas, col, el, row, text};

/// Quiet zone the QR standard asks for, in modules. `mitid-auth`'s matrices already hold one.
const QUIET: usize = 4;
const TILE_RADIUS: f32 = 12.0;

/// Points per module: a whole number of *device* pixels, so every module edge lands on a pixel
/// boundary at 100%, 125%, 150% and any other scale (a 5 pt module at 125% is 6.25 px, and
/// modules then alternate between 6 and 7 px wide). `scale` is the device pixel ratio.
pub fn module_points(modules: usize, scale: f32, target_side: f32) -> f32 {
    let scale = if scale.is_finite() && scale >= 0.5 {
        scale
    } else {
        1.0
    };
    let px = (target_side * scale / modules.max(1) as f32)
        .floor()
        .max(3.0);
    px / scale
}

/// Modules per side of the tile for these two frames: the larger matrix plus the rest of the
/// quiet zone (the matrices hold one module of it already).
pub fn tile_modules(a: &QrFrame, b: &QrFrame) -> usize {
    let wide = a.matrix().width().max(b.matrix().width());
    let high = a.matrix().height().max(b.matrix().height());
    wide.max(high) + 2 * (QUIET - 1)
}

/// The tile, with the "image 1 of 2" indicator underneath.
pub fn qr_block(l: &Login, t: &Theme, m: &Metrics, a: &QrFrame, b: &QrFrame) -> El {
    col()
        .key("login/qr-block")
        .items_center()
        .gap(space::S4)
        .child(qr_tile(l, t, m, a, b))
        .child(frame_indicator(l, t, m))
}

fn qr_tile(l: &Login, t: &Theme, m: &Metrics, a: &QrFrame, b: &QrFrame) -> El {
    let modules = tile_modules(a, b);
    let module = module_points(modules, l.scale, m.qr_side);
    let side = modules as f32 * module;

    let frame = |key: &'static str, f: &QrFrame, live: &Live<f32>| {
        canvas(qr_shape(t, f, side, module))
            .key(key)
            .a11y_hidden()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .live_opacity(live)
    };
    el().key("login/qr")
        .role("img")
        .label(strings::QR_LABEL)
        .description(strings::QR_DESCRIPTION)
        .size(side, side)
        .radius(TILE_RADIUS)
        .fill(t.qr_paper)
        .child(frame("login/qr/a", a, &l.qr.live[0]))
        .child(frame("login/qr/b", b, &l.qr.live[1]))
        .child(tile_edge(t))
}

/// The tile's edge: the paper is white and so is the light card, so the tile gets a hairline
/// there, drawn above the code (the frames paint over their parent's own border). On the dark
/// card the white tile stands out on its own and needs none.
fn tile_edge(t: &Theme) -> El {
    let edge = el()
        .key("login/qr/edge")
        .a11y_hidden()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(TILE_RADIUS);
    match t.mode {
        ThemeMode::Light => edge.border(1.0, t.border_subtle),
        ThemeMode::Dark => edge,
    }
}

/// Which of the code's two images is on screen: two segments, the current one filled, and a
/// caption that changes with them ("Image 1 of 2"). The first image is held for two seconds, so
/// without this the code looks stuck before its first change. Decorative for assistive
/// technology (the hint beside the code says it alternates); the caption's words, not the
/// colour, carry the state.
fn frame_indicator(l: &Login, t: &Theme, m: &Metrics) -> El {
    let segment = |key: &'static str, live: &Live<f32>| {
        el().key(key)
            .w(28.0)
            .h(4.0)
            .radius(2.0)
            .fill(t.border_subtle.mix(t.text_secondary, 0.35))
            .child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(2.0)
                    .fill(t.accent_primary)
                    .live_opacity(live),
            )
    };
    let caption = |key: &'static str, label: &'static str, live: &Live<f32>| {
        text(label)
            .key(key)
            .font(m.small(600.0))
            .color(t.text_primary)
            .align(Align::Center)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .live_opacity(live)
    };
    let line = m.small(600.0).line_px();
    col()
        .key("login/qr-indicator")
        .a11y_hidden()
        .items_center()
        .gap(space::S2)
        .child(
            row()
                .gap(space::S2)
                .child(segment("login/qr/seg-a", &l.qr.live[0]))
                .child(segment("login/qr/seg-b", &l.qr.live[1])),
        )
        .child(
            el().w(120.0)
                .h(line)
                .child(caption(
                    "login/qr/caption-a",
                    strings::QR_IMAGE_CAPTIONS[0],
                    &l.qr.live[0],
                ))
                .child(caption(
                    "login/qr/caption-b",
                    strings::QR_IMAGE_CAPTIONS[1],
                    &l.qr.live[1],
                )),
        )
}

/// Crisp square modules: each horizontal run of dark modules is one rectangle on a whole-pixel
/// grid. The frame's matrix is centred on the paper; the rest of the margin is white.
pub fn qr_shape(t: &Theme, frame: &QrFrame, side: f32, module: f32) -> Shape {
    let rows = frame.matrix().rows();
    let width = frame.matrix().width() as f32;
    let height = frame.matrix().height() as f32;
    let ox = ((side - width * module) / 2.0 / module).floor() * module;
    let oy = ((side - height * module) / 2.0 / module).floor() * module;
    let mut shape = Shape::new().rect([0.0, 0.0, side, side], t.qr_paper);
    for (y, line) in rows.iter().enumerate() {
        let mut x = 0;
        while x < line.len() {
            if line.get(x).copied().unwrap_or(false) {
                let start = x;
                while line.get(x).copied().unwrap_or(false) {
                    x += 1;
                }
                shape = shape.rect(
                    [
                        ox + start as f32 * module,
                        oy + y as f32 * module,
                        (x - start) as f32 * module,
                        module,
                    ],
                    t.qr_ink,
                );
            } else {
                x += 1;
            }
        }
    }
    shape
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_are_whole_device_pixels_at_every_common_scale() {
        for modules in [37, 41, 45, 49, 53, 57, 65] {
            for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
                let px = module_points(modules, scale, 288.0) * scale;
                assert!(
                    (px - px.round()).abs() < 1e-4 && px >= 3.0,
                    "{modules} modules at {scale}x: {px} px per module"
                );
                let side_px = modules as f32 * px;
                assert!(
                    side_px / scale <= 289.0 || px <= 3.0,
                    "{modules} modules at {scale}x: tile {side_px} px"
                );
            }
        }
    }

    #[test]
    fn a_nonsense_scale_falls_back_to_one() {
        assert_eq!(
            module_points(47, f32::NAN, 288.0),
            module_points(47, 1.0, 288.0)
        );
        assert_eq!(module_points(47, 0.0, 288.0), module_points(47, 1.0, 288.0));
    }
}
