//! Lectica desktop app: Rune UI plus OS plumbing (tray, notifications, keyring, autostart).
//!
//! Run it with `cargo run -p lectica`, or render a named scene headless with
//! `cargo run -p lectica -- --snap out.png --scene week` (`--list-scenes` lists them).

mod app;
mod demo;
mod scenes;
mod timeline;
mod ui;

use app::App;
use rune::AppSpec;

fn main() {
    rune::run(AppSpec::<App> {
        scenes: scenes::ALL,
        min_size: Some((900.0, 600.0)),
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        ..AppSpec::new("Lectica", (1100.0, 720.0), App::live_demo, ui::view)
    });
}
