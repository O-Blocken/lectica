# Windows packaging

Everything needed to make the Windows build of Lectica installable: the app and tray
icons, the embedded executable icon/version resource, and a per-user installer plus a
portable zip. `docs/RELEASING.md` is the release checklist that uses these files.

| File | Purpose |
| --- | --- |
| `build.rs` | Kept as a reference copy; the resource step lives in `crates/lectica/build.rs` (`embed_windows_resources`), which embeds `assets/icons/lectica.ico` (icon resource name ID 1) and the version strings into `Lectica.exe`. |
| `lectica.nsi` | NSIS installer script: per-user install to `%LOCALAPPDATA%\Programs\Lectica`, Start Menu shortcut, optional desktop shortcut (unchecked by default), uninstaller and HKCU uninstall entry. Never registers autostart. |
| `package.py` | Builds both release artefacts from `lectica.exe` (see below). |
| `make_icons.py` | Regenerates every PNG and the multi-size `.ico` from the SVG sources in `assets/icons/`. |

## Icons

`assets/icons/*.svg` are the source of truth (DESIGN.md language: `accent_primary`
`#3B82F6` rounded square with a light `L`; tray glyphs are single-color with knocked-out
alpha so they work as macOS template images). Regenerate all rasters with:

```bash
python packaging/windows/make_icons.py          # render + verify
python packaging/windows/make_icons.py --check  # verify only
```

Requirements: `resvg` (`scoop install resvg`) and Pillow (`python -m pip install pillow`).
Outputs: `lectica-16..512.png`, `lectica.ico` (16/24/32/48/64/128/256, PNG-compressed
entries so the small sizes stay pixel-exact), and `tray-{idle,alert}-16/20/24/32.png`.
The alert tray glyph carries an amber (`#F59E0B`) badge; swap the SVG's badge fill to
`#EF4444` for a red one. The 16 px renders are checked by eye and by pixel counts.

## Embedded exe icon and version info

`winresource` (MIT OR Apache-2.0, `https://github.com/rust-cross/winresource`) generates
and compiles the Windows resource: icon (name ID 1) plus `ProductName`, `CompanyName`,
`FileDescription`, `LegalCopyright`, `OriginalFilename`, `InternalName`, with
`FileVersion`/`ProductVersion` taken from the Cargo version. It drives MSVC's `rc.exe`
(Windows SDK, found via the SDK registry keys) or MinGW's `windres`. Non-Windows builds
are unaffected: the script body runs only when the *target* is Windows.

`build.rs` must live at `crates/lectica/build.rs` (next to `Cargo.toml`) together with a
build-dependency. Snippet for `crates/lectica/Cargo.toml`:

```toml
[build-dependencies]
winresource = { workspace = true }
```

and, in the root `Cargo.toml` under `[workspace.dependencies]` (with the other `lectica`
entries):

```toml
# lectica (Windows exe icon/version resource; used by crates/lectica/build.rs only).
winresource = "0.1"
```

## App icon and tray icons at runtime (snippets)

Rune already owns window and tray icons, so no new OS glue is needed (checked at the
pinned revision `e50348f`: `rune::set_app_icon_resource`, `rune::set_app_icon`,
`TrayIcon::from_png`, `TrayIcon::with_representation`). Rune ships macOS bundle scripts
but no Windows installer support, which is why `lectica.nsi` exists here.

`crates/lectica/src/main.rs`, at the top of `main()` (after `init_logging()`), so every
window opened later carries the icon:

```rust
    // Windows shows the executable's embedded icon (resource name ID 1, embedded by
    // `build.rs`); other platforms use the bundled 256 px PNG. Rune applies it to every
    // window opened after this call.
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    #[cfg(not(target_os = "windows"))]
    if let Err(error) = rune::set_app_icon(&include_bytes!("../../../assets/icons/lectica-256.png")[..])
    {
        tracing::warn!(%error, "app icon could not be set");
    }
```

`crates/lectica/src/platform/tray.rs`, replacing the in-code `fn icon` (the tests below it
stay as they are):

```rust
/// Tray glyphs ship as PNGs under `assets/icons/` (rasterised from the SVGs by
/// `packaging/windows/make_icons.py`): 32 px is the primary bitmap and the 16/20/24 px
/// renders ride along so the system can pick a pixel-exact one. Alert mode adds the amber
/// badge (DESIGN.md section 7).
fn icon(alert: bool) -> TrayIcon {
    let (primary, extras) = if alert {
        (
            &include_bytes!("../../../../assets/icons/tray-alert-32.png")[..],
            [
                &include_bytes!("../../../../assets/icons/tray-alert-16.png")[..],
                &include_bytes!("../../../../assets/icons/tray-alert-20.png")[..],
                &include_bytes!("../../../../assets/icons/tray-alert-24.png")[..],
            ],
        )
    } else {
        (
            &include_bytes!("../../../../assets/icons/tray-idle-32.png")[..],
            [
                &include_bytes!("../../../../assets/icons/tray-idle-16.png")[..],
                &include_bytes!("../../../../assets/icons/tray-idle-20.png")[..],
                &include_bytes!("../../../../assets/icons/tray-idle-24.png")[..],
            ],
        )
    };
    let mut icon = match TrayIcon::from_png(primary) {
        Ok(icon) => icon,
        Err(error) => {
            tracing::warn!(%error, "tray icon PNG could not be decoded");
            TrayIcon::rgba(32, 32, vec![0; 32 * 32 * 4])
        }
    };
    for png in extras {
        if let Ok(representation) = TrayIcon::from_png(png) {
            icon = icon.with_representation(representation);
        }
    }
    icon.template(!alert)
}
```

## Installer choice

Evaluated for licence, toolchain availability on this project's Windows machines and
per-user (no admin) support:

| Tool | Licence | Toolchain | Per-user install | Verdict |
| --- | --- | --- | --- | --- |
| cargo-packager | Apache-2.0 OR MIT | `cargo install cargo-packager`; downloads NSIS/WiX toolchains at build time | NSIS template installs to `%LOCALAPPDATA%\<product>`, not `%LOCALAPPDATA%\Programs\<product>`, unless a custom template is maintained | Rejected: heavyweight for one platform, and the default install layout does not match the required one |
| cargo-wix (MSI) | MIT OR Apache-2.0 | WiX Toolset v3 (Legacy, .NET 3.5) or v4+, not installed here | MSI `INSTALLDIR` works per-user but needs non-trivial authoring | Rejected: WiX toolchain is not present, MSI authoring is heavier than needed |
| Inno Setup | Inno Setup licence (freeware, not OSI) | `iscc`, not installed here | `PrivilegesRequired=lowest` is first-class | Viable alternative to NSIS, but the licence is less clear for a GPL project and the toolchain was not present |
| **NSIS (chosen)** | **zlib/libpng (permissive)** | **`makensis` (`scoop install nsis`), NSIS 3** | **`RequestExecutionLevel user`, `InstallDir "$LOCALAPPDATA\Programs\Lectica"`** | **Full control of layout, shortcuts and uninstall; silent `/S` + `/D=` installs make smoke testing easy** |

## Building the release artefacts

```bash
cargo build -p lectica --release --features rune/tooling
python packaging/windows/package.py            # or: --exe <path> --dist <dir>
```

`--features rune/tooling` matters: Rune compiles its CLI tooling (`--snap`, `--scene`,
`--scale`, ...) out of release builds by default ("debug builds always have it"), so a
release binary without the feature silently ignores those flags and opens the app
normally. The installed-app smoke test in `docs/RELEASING.md` needs them; the feature
costs a few MB of exe. It can alternatively be pinned once in `crates/lectica/Cargo.toml`
(`rune = { workspace = true, features = ["tooling"] }`) instead of passing the flag on
every release build.

`package.py` needs `makensis` on PATH and Python 3.11+ (stdlib only). It reads the
version from `[workspace.package]` and writes into `dist/` (git-ignore that directory or
build elsewhere with `--dist`):

- `lectica-<version>-windows-<arch>-setup.exe` — per-user installer. Silent install and
  uninstall for smoke tests: `Lectica-Setup.exe /S` (add `/D=<dir>` to install to another
  directory; no quotes, last argument). Close Lectica before installing over it. The
  installer copies `lectica.ico` alongside `Lectica.exe` and uses it for the app's
  shortcuts and Windows Settings entry.
- `lectica-<version>-windows-<arch>-portable.zip` — `Lectica/` folder with `Lectica.exe`,
  `LICENSE`, `README.md`. No installer, no shortcuts; the app still stores its data under
  `%LOCALAPPDATA%\lectica\` (there is no portable-mode data directory yet).

The installer keeps user data (`%LOCALAPPDATA%\lectica\`) on uninstall on purpose, and
never writes HKLM or the Run key: starting with Windows stays opt-in in the app's own
settings.

## Code signing (not done yet)

Builds are unsigned for now: expect a Microsoft SmartScreen warning ("Windows protected
your PC") when running the downloaded installer the first time, until the binary builds
reputation. Signing later needs a code-signing certificate (EV certificates get
immediate SmartScreen reputation), `signtool` from the Windows SDK, and `signtool sign
/trfdigest SHA256 /tr <timestamp URL> /td SHA256` on `Lectica.exe` **before** packaging
and on the setup exe after; see `docs/RELEASING.md`.
