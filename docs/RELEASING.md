# Releasing Lectica

Step-by-step checklist for cutting a release. Windows packaging details live in
[`packaging/windows/README.md`](../packaging/windows/README.md); repository rules in
`AGENTS.md` (gates, commit style, `docs/ARCHITECTURE.md` freshness) apply unchanged.

## 0. Owner calls before anything else

- [ ] Decide the version number (SemVer; the workspace version is `[workspace.package]`
      in the root `Cargo.toml`).
- [ ] Decide about CI: GitHub Actions are intentionally absent from the repository so
      far. If CI is enabled for this release, commit the workflow under
      `.github/workflows/` first and make it run the same gates as below; otherwise run
      every gate locally.
- [ ] Decide about code signing (see "Signing and SmartScreen" below). Unsigned is
      acceptable for a first release, with the SmartScreen caveat stated in the release
      notes.

## 1. Gates (all green, on a clean tree)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python -I -m unittest discover -s scripts/tests
```

Also run the Rune pin check from a checkout of the pinned Rune revision
(`scripts/check_rune_pins.py` there, pointed at this repository's `Cargo.toml` and
`Cargo.lock`) so the `rune`/`winit`/`[patch.crates-io]` revisions are still in lockstep.

Icon check (needs `resvg` + Pillow):

```bash
python packaging/windows/make_icons.py --check
```

Leak check: run the repository's leak scanner over `git ls-files` output (see
`AGENTS.md` for the known-baseline hits) and over any new fixtures or docs. Nothing in
the release may contain tokens, CPR numbers, real names or raw API captures.

## 2. Version bump and changelog

- [ ] Bump `version` in `[workspace.package]` (root `Cargo.toml`); `cargo check` to
      refresh `Cargo.lock`.
- [ ] Fill in `CHANGELOG.md`: move the entries under `## Unreleased` into a dated
      `## x.y.z` section, keeping the Added/Changed/Fixed/Security groups and dropping
      the `Unreleased` heading until the next cycle.
- [ ] Update `docs/ARCHITECTURE.md` if anything structural changed since the last
      commit; `docs/IDEA.md`/`docs/DESIGN.md` scope markers if the release moves a
      feature across the v1.0/v1.1 line.
- [ ] Commit (`chore(release): x.y.z` or `docs(changelog): ...`), no machine-specific
      paths, no references to files that are not committed.

## 3. Build

```bash
cargo build -p lectica --release --features rune/tooling
```

The `rune/tooling` feature is required for the step-5 smoke test: Rune parses `--snap`,
`--scene` and `--scale` only in debug builds or with its `tooling` feature, and a release
binary without it ignores those flags and launches the app normally. If the owner prefers
a smaller exe without agent tooling, drop the feature and replace the `--snap` smoke test
with a manual launch check.

- [ ] The exe carries the icon and version resource (`crates/lectica/build.rs`):
      right-click `lectica.exe` -> Properties -> Details shows Product name `Lectica`
      and the right File version; Explorer shows the app icon.
- [ ] Record the exe size for the release notes.

## 4. Package (Windows)

```bash
python packaging/windows/package.py
```

Produces in `dist/`:

- `lectica-<version>-windows-<arch>-setup.exe` — per-user installer
  (`%LOCALAPPDATA%\Programs\Lectica`, Start Menu shortcut, optional desktop shortcut off
  by default, uninstaller; no admin rights, no autostart registration).
- `lectica-<version>-windows-<arch>-portable.zip` — `Lectica/` with `Lectica.exe`,
  `LICENSE`, `README.md`.

- [ ] Record both artifact sizes.

## 5. Smoke test the artifacts

From a terminal, with the setup exe path (silent install; `/D=<dir>` without quotes as
the last argument installs to a scratch directory instead of the default):

```bash
lectica-<version>-windows-<arch>-setup.exe /S
```

- [ ] Start Menu: `Lectica` folder with the `Lectica` shortcut (right-click -> Properties
      -> shows the app icon).
- [ ] No desktop shortcut appears (the optional task was not ticked).
- [ ] Headless render from the *installed* location:
      `"%LOCALAPPDATA%\Programs\Lectica\Lectica.exe" --snap snap.png --scene week --scale 1`
      writes a non-blank PNG of the week grid.
- [ ] Launch normally once: window and taskbar icons show the app mark, tray shows the
      idle glyph, tooltips/menus work. (This writes `%LOCALAPPDATA%\lectica\data\cache.db`;
      delete it afterwards.)
- [ ] Uninstall from Settings > Apps (or `"Uninstall Lectica.exe" /S` in the install
      directory): install directory, Start Menu folder and the HKCU uninstall entry are
      gone; `%LOCALAPPDATA%\lectica\` (user data) is intentionally kept.
- [ ] Unpack the portable zip to a scratch folder and repeat the `--snap` check there.

## 6. Checksums and tag

```bash
sha256sum dist/lectica-<version>-windows-<arch>-setup.exe \
          dist/lectica-<version>-windows-<arch>-portable.zip > dist/SHA256SUMS.txt
git tag -a v<version> -m "Lectica <version>"
git push origin main v<version>
```

- [ ] GitHub release for `v<version>`: attach both artifacts and `SHA256SUMS.txt`, paste
      the changelog section, and state plainly that the build is unsigned (SmartScreen
      warning on first run) if that is still the case.

## Signing and SmartScreen (not set up yet)

Unsigned downloads trigger Microsoft SmartScreen ("Windows protected your PC" -> "More
info" -> "Run anyway") until the binary and publisher build reputation; the warning is
expected and should be mentioned in the release notes. To sign later (owner call):

1. Obtain a code-signing certificate (EV gets immediate SmartScreen reputation; OV needs
   reputation to accumulate).
2. Sign with the Windows SDK's `signtool`, e.g.
   `signtool sign /fd SHA256 /tr <timestamp URL> /td SHA256 /a lectica.exe` before
   packaging, then the same for the setup exe after `package.py` (or sign once and
   re-run the installer build).
3. Verify with `signtool verify /pa` on both artifacts, and check the signature tab in
   Explorer.
