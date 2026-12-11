//! Lectica desktop binary. The app itself lives in the `lectica` library, which the Android
//! entry point (`crates/lectica-android`) shares.
//!
//! Run it with `cargo run -p lectica`, or render a named scene headless with
//! `cargo run -p lectica -- --snap out.png --scene week` (`--list-scenes` lists them).

fn main() {
    lectica::desktop_main();
}
