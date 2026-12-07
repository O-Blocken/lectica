//! Windows build script for `lectica`: embeds the application icon (Explorer, taskbar,
//! Alt+Tab) and the version resource into `Lectica.exe`.
//!
//! This file is kept in `packaging/windows/` so parallel work lanes do not collide; it
//! belongs at `crates/lectica/build.rs`, with the `[build-dependencies]` snippet from
//! `packaging/windows/README.md` added to `crates/lectica/Cargo.toml`.
//!
//! Non-Windows builds are untouched: the resource step runs only when the *target* is
//! Windows and the host can run a resource compiler (MSVC: `rc.exe` from the Windows SDK,
//! found through the SDK registry keys; GNU: `windres`). The icon is embedded with the
//! resource name ID 1, which `rune::set_app_icon_resource(1)` in `src/main.rs` names so
//! Rune's windows reuse the executable's icon instead of decoding one at launch.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/lectica.ico");
    // `CARGO_CFG_TARGET_OS` describes the target being compiled for, so a cross-build that
    // is not aimed at Windows skips the resource compiler entirely.
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() != Some(std::ffi::OsStr::new("windows")) {
        return;
    }
    #[cfg(windows)]
    {
        let manifest_dir = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default(),
        );
        let icon = manifest_dir.join("../../assets/icons/lectica.ico");
        let mut resource = winresource::WindowsResource::new();
        resource
            // Icon with name ID 1 -> `rune::set_app_icon_resource(1)` in `src/main.rs`.
            .set_icon(&icon.to_string_lossy())
            // Version strings; FileVersion/ProductVersion default to the Cargo version.
            .set("ProductName", "Lectica")
            .set("CompanyName", "Lectica contributors")
            .set("FileDescription", "Lectica - unofficial Studica desktop client")
            .set("LegalCopyright", "Copyright (C) Lectica contributors")
            .set("OriginalFilename", "Lectica.exe")
            .set("InternalName", "lectica");
        if let Err(error) = resource.compile() {
            panic!("lectica: embedding the Windows icon/version resource failed: {error}");
        }
    }
}
