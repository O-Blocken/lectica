# Releasing Lectica

Step-by-step checklist for cutting a release. Windows packaging details live in
[`packaging/windows/README.md`](../packaging/windows/README.md). See [Linux AppImage](#linux-appimage)
for the Linux release. Repository rules in
`AGENTS.md` (gates, commit style, `docs/ARCHITECTURE.md` freshness) apply unchanged.

## 0. Owner calls before anything else

- [ ] Decide the version number (SemVer; the workspace version is `[workspace.package]`
      in the root `Cargo.toml`).
- [ ] Decide about CI: the only workflow is the nightly build (see
      [Nightly builds](#nightly-builds)), which packages but runs no gates. Run every
      gate below locally.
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

Leak check: scan the files listed by `git ls-files`, including fixtures and release
docs, for credentials and personal data. Review matches without printing sensitive
values. Nothing in the release may contain tokens, CPR numbers, real names or raw API
captures. `scripts/tests/synthetic.har.json` is synthetic test input.

## 2. Version bump and changelog

- [ ] Bump `version` in `[workspace.package]` (root `Cargo.toml`); `cargo check` to
      refresh `Cargo.lock`.
- [ ] Re-accept the two `settings` accessibility trees: they print the version label,
      so a new number changes both of them. Run
      `INSTA_UPDATE=always cargo test -p lectica --lib -- tree_snapshot_tests::settings`
      and commit the two rewritten
      `crates/lectica/src/ui/snapshots/lectica__ui__tree_snapshot_tests__settings_{en,ar}.snap`
      files together with the bump (`git diff` then shows only the version line changing).
- [ ] Fill in `CHANGELOG.md`: move the entries under `## Unreleased` into a dated
      `## x.y.z` section, keeping the Added/Changed/Fixed/Security groups and dropping
      the `Unreleased` heading until the next cycle.
- [ ] Update `docs/ARCHITECTURE.md` if anything structural changed since the last
      commit; `docs/IDEA.md`/`docs/DESIGN.md` scope markers if the release moves a
      feature across the v1.0/v1.1 line.
- [ ] Commit (`chore(release): x.y.z` or `docs(changelog): ...`), no machine-specific
      paths, no references to files that are not committed.

## 3. Build (Windows)

```bash
cargo build -p lectica --release --features rune/tooling
```

The `rune/tooling` feature is required for the step-5 smoke test: Rune parses `--snap`,
`--scene` and `--scale` only in debug builds or with its `tooling` feature, and a release
binary without it ignores those flags and launches the app normally. If the owner prefers
a smaller exe without agent tooling, drop the feature and replace the `--snap` smoke test
with a manual launch check.

- [ ] Check the executable's embedded icon and version resource. In Explorer,
      `lectica.exe` shows the app icon, and Properties > Details shows product name
      `Lectica` and the workspace version. Check the application executable itself,
      since the setup executable has its own icon and version resource.
- [ ] Record the exe size in bytes and its SHA-256 hash.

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

- [ ] Record both artifact sizes in bytes and their SHA-256 hashes. In PowerShell,
      use `Get-Item` for the file length and `Get-FileHash -Algorithm SHA256` for the hash.

## 5. Smoke test the artifacts (Windows)

Use a disposable Windows user profile with an interactive desktop for this test.
The scratch install directory limits where the program files go, but the installer
still uses the current user's Start Menu and uninstall registry entry. Start with
no installed or running copy of Lectica in the test profile.

In PowerShell, substitute the generated setup filename. Keep `/D=` last and pass
the install path without embedded quotes, as NSIS expects.

```powershell
$env:LECTICA_DEMO = '1'
$setup = Resolve-Path '.\dist\lectica-<version>-windows-<arch>-setup.exe'
$scratch = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $scratch | Out-Null
$install = Join-Path $scratch 'installed'
$result = Start-Process -FilePath $setup.Path -ArgumentList "/S /D=$install" -Wait -PassThru
if ($result.ExitCode -ne 0) { throw "Installer exit code: $($result.ExitCode)" }
```

- [ ] Start Menu: `Lectica` folder with the `Lectica` shortcut (right-click -> Properties
      -> shows the app icon).
- [ ] No desktop shortcut appears (the optional task was not ticked).
- [ ] From the same shell, run `& (Join-Path $install 'Lectica.exe') --snap
      (Join-Path $scratch 'installed-week.png') --scene week --scale 1`. Open the PNG
      and check that it shows the demo week grid.
- [ ] Launch the installed exe from the same shell with no flags. Check that the
      window and taskbar icons show the app mark and the tray shows the idle glyph
      with a working tooltip and menu. Stay in demo mode and skip sign-in. The live
      demo writes `%LOCALAPPDATA%\lectica\data\cache-demo.db` in the test profile.
- [ ] Maximize the window, close it with the title-bar Close button, then launch the
      same exe again. Check that the existing process reopens a maximized window.
      Close it again and repeat via **Open Lectica** in the tray menu. Restore the
      window, move and resize it, and repeat both reopen paths. Check the restored
      size, position, and unmaximized state each time.
- [ ] Quit from the tray, relaunch with `--hidden`, and check that the tray icon
      appears before any window is shown. Choose **Open Lectica** and check that the
      demo week is usable, then quit from the tray again.
- [ ] Uninstall from Windows Settings > Apps or run `Start-Process -FilePath
      (Join-Path $install 'Uninstall Lectica.exe') -ArgumentList '/S' -Wait`. Check
      that the install directory, Start Menu folder and `HKCU` uninstall entry are
      gone and that the demo cache is preserved.
- [ ] Unpack the portable zip to a separate scratch folder. From that folder run
      `& .\Lectica\Lectica.exe --snap (Join-Path $scratch 'portable-week.png') --scene
      week --scale 1`, then open the PNG and check the demo week grid again.

## 6. Checksums and tag

```bash
sha256sum dist/lectica-<version>-windows-<arch>-setup.exe \
          dist/lectica-<version>-windows-<arch>-portable.zip \
          dist/lectica-<version>-linux-<arch>.AppImage > dist/SHA256SUMS.txt
git tag -a v<version> -m "Lectica <version>"
git push origin main v<version>
```

- [ ] GitHub release for `v<version>`: attach the packaged artifacts and `SHA256SUMS.txt`, paste
      the changelog section, and state plainly that the build is unsigned (SmartScreen
      warning on first run) if that is still the case.

## Linux AppImage

Build on Ubuntu 24.04 LTS for each release architecture. The build host
determines the minimum glibc version. Install the pinned Rust toolchain and the
[Ubuntu build and runtime packages](../.github/CONTRIBUTING.md#ubuntu-2404-lts).
Use Python 3.11 or newer, `desktop-file-utils`, `appstream`, and the matching
[appimagetool](https://github.com/AppImage/appimagetool/releases) executable.
Record the appimagetool version used for the build.

Add a `<releases>` element to the metainfo with the version and release date, then run
these commands from the repository root. Set `APPIMAGETOOL` to its executable
path if it is outside `PATH`. When appimagetool is itself an AppImage, the
environment variable runs it without FUSE. Appimagetool downloads its Type 2
runtime by default. To package offline after fetching the locked Cargo
dependencies, point `APPIMAGETOOL_RUNTIME_FILE` at a matching downloaded runtime
and set `CARGO_NET_OFFLINE=true`.

```bash
desktop-file-validate packaging/linux/dk.lectica.app.desktop
appstreamcli validate --no-net packaging/linux/dk.lectica.app.metainfo.xml
APPIMAGE_EXTRACT_AND_RUN=1 python3 packaging/linux/package.py
```

The script builds the locked release with `rune/tooling`, stages the executable,
desktop entry, metainfo, license and existing icons, validates the AppDir's
metadata offline, then writes
`dist/lectica-<version>-linux-<arch>.AppImage`. It prints the size in bytes.
The bundle uses the host's Linux libraries and desktop services. Record the
size and include the AppImage in the release checksums.

Run the headless smoke test from the packaged image. Substitute the actual
version and architecture before running the commands.

```bash
image=dist/lectica-VERSION-linux-ARCH.AppImage
env -u DISPLAY -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS \
  "$image" --appimage-extract-and-run --snap week.png --scene week --scale 1
```

Check that `week.png` is a non-blank PNG of the demo week. The test needs a
Vulkan driver, such as Mesa's software Vulkan driver. Also launch the image
from a normal desktop session to check native integration. If testing FUSE
mounting on Ubuntu 24.04, install `fuse3` (for `fusermount3`, required by
`appimagetool`'s `type2-runtime`) and omit `--appimage-extract-and-run`.

### Offline desktop smoke test

Use a disposable home and XDG directories with a graphical session, or run
`dbus-run-session` around an Xvfb session and its desktop processes. Start a
StatusNotifierItem host, a notification daemon such as `dunst -print`, and
an unlocked Secret Service provider in the same session. Disable external
network access before launching the app and preserve local access to the
display and session bus.

1. Run `LECTICA_DEMO_CHANGES=1 cargo run -p lectica` (or launch the packaged
   AppImage with `LECTICA_DEMO=1`). Check the tray icon in the host and check
   the watcher on the session bus.

   ```bash
   busctl --user get-property org.kde.StatusNotifierWatcher /StatusNotifierWatcher \
     org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems
   ```

2. Leave notifications enabled and wait for demo schedule mutations. Confirm
   receipt from the notification daemon log.
3. Close the first window to the tray and launch the app again with the same
   demo setting. Confirm that the second process exits, the first process
   reopens its window with its previous size and position restored (the app
   releases its GPU device while closed to the tray), and quitting from the
   tray exits cleanly.
4. Toggle **Start Lectica when I log in** in Settings. Confirm that the XDG autostart
   entry appears, inspect its `Exec` line, and confirm the entry is removed
   when toggled off. Repeat from the AppImage with FUSE enabled and check that `Exec` points
   to the AppImage at its stable path.
5. Check the Secret Service provider with a disposable `secret-tool`
   store/lookup/clear round trip. In the clean keyring, use
   `secret-tool lookup service lectica >/dev/null` before and after the demo
   and check its exit status. Demo mode does not write a login credential.
   A network-isolated real-mode start with an empty keyring should look for a
   saved refresh token and remain signed out. Leave the login flow untouched.
   Use bus method names and return statuses as evidence and keep credential
   values out of the logs.

## Android APK

The Android release is a signed APK built without Gradle by `scripts/android.sh release`
(see [`ANDROID.md`](ANDROID.md) for the toolchain). Debug builds are signed with a throwaway
local key; a release must be signed with a key you keep, because Android only updates an app
in place when the new APK carries the same signing certificate. **Losing the keystore means
users have to uninstall and reinstall to get any later version.** Back it up outside the
repository (a password manager or an encrypted drive) and never commit it: `*.jks` and
`*.keystore` are git-ignored.

### Create the keystore (once)

Run this from `nix develop .#android` (it provides `keytool`), anywhere outside the checkout:

```bash
keytool -genkeypair -v -keystore ~/lectica-release.jks -alias lectica \
  -keyalg RSA -keysize 4096 -validity 10000
```

`keytool` asks for a keystore password, a key password and the certificate's name fields. Note
the alias (`lectica` above). The same command with `-keystore /tmp/...` and made-up passwords
makes a throwaway key for checking that the build works.

### Build

Bump `android:versionCode` (an integer that must grow with every release) and `android:versionName`
in `crates/lectica-android/android/AndroidManifest.xml` to match the workspace version, then:

```bash
export LECTICA_KEYSTORE=~/lectica-release.jks   # path to the keystore
export LECTICA_KEY_ALIAS=lectica                # the alias chosen above
export LECTICA_KEYSTORE_PASSWORD=...            # keystore password (read it from your password manager)
export LECTICA_KEY_PASSWORD=...                 # optional: key password, defaults to the keystore password
nix develop .#android -c bash scripts/android.sh release              # arm64-v8a, for phones
nix develop .#android -c bash scripts/android.sh release --abi x86_64 # emulator image, if needed
```

The command builds with LTO and symbol stripping, aligns the APK, signs it with the keystore
and runs `apksigner verify`. It never installs anything. The result is
`target/android/<abi>/release/lectica-<abi>.apk`; the script prints its size and the signing
certificate's SHA-256, which stays the same for every release signed with the key. Add the APK
to the release checksums next to the other artifacts. The passwords go to `apksigner` through
environment variables, not the command line, so they do not show in the process list; set them
for the one command (`LECTICA_KEYSTORE_PASSWORD=... bash ...`) or from a secret manager rather
than saving them in a shell profile.

Smoke test on a real device or emulator before publishing: install over a previous release
build to confirm the in-place update works, sign in and check the schedule loads.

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

## Nightly builds

`.github/workflows/nightly.yml` runs on every push to the `nightly` branch (and from the
Actions tab, *Run workflow*). It builds Linux, Windows, Android, macOS and iOS artifacts
and publishes them as a GitHub pre-release tagged `nightly-YYYYMMDD-<short sha>`, with
`SHA256SUMS.txt`; it keeps the newest 14 nightly pre-releases and deletes older ones with
their tags. A newer push cancels a build in progress.

| Job | Artifact | How |
| --- | --- | --- |
| `linux-x86_64`, `linux-aarch64` | `lectica-<version>-linux-<arch>.AppImage` | `packaging/linux/package.py` in an `ubuntu:24.04` container (glibc 2.39 floor); aarch64 is cross-compiled with Ubuntu's `gcc-aarch64-linux-gnu`. appimagetool 1.9.1 and type2-runtime 20251108 are downloaded and checked against pinned SHA-256 hashes |
| `windows-x86_64` | `-setup.exe`, `-portable.zip` | `cargo build --target x86_64-pc-windows-gnu` and `packaging/windows/package.py` inside `nix develop .#windows` (MinGW-w64, NSIS) |
| `android-arm64-v8a`, `android-x86_64` | `lectica-<version>-android-<abi>.apk` | `scripts/android.sh` inside `nix develop .#android` |
| `macos-universal` | `lectica-<version>-macos-universal.zip` | `packaging/macos/package.sh` on a disposable `ci-lectica-macos-x64` VM: both architectures combined with `lipo` into `Lectica.app` (Info.plist, `.icns` from the PNG icons), signed ad hoc, zipped with `ditto` |
| `ios-arm64` | `lectica-<version>-ios-unsigned.ipa` | `packaging/ios/package.sh` on the same macOS pool: the `lectica` binary for `aarch64-apple-ios` (iOS 15+), bundled by the pinned Rune's `scripts/ios-app` with `--no-sign`. `CFBundleVersion` is the workflow run number |

If a target fails, the others are still published and the release notes name the
missing ones. Nightlies are unsigned on Windows and untested; they are not releases.

The macOS app is signed ad hoc and not notarized: macOS reports a downloaded copy as
damaged until its quarantine attribute is removed
(`xattr -dr com.apple.quarantine /Applications/Lectica.app`). The iOS `.ipa` is unsigned and
has never run on a device; nothing iOS-specific has been tested beyond compiling and linking.

### AltStore source

When the iOS job succeeds, the release job rewrites `altstore.json` on the orphan `altstore`
branch with `scripts/altstore.py`, through the contents API. AltStore and SideStore users add
`https://raw.githubusercontent.com/O-Blocken/lectica/altstore/altstore.json` as a source; they
re-sign the `.ipa` with their own Apple ID on install. The source lists only the newest
nightly, because older nightly releases and their `.ipa` are deleted. Its version, build
number, bundle ID and minimum iOS are read from the `.ipa`'s `Info.plist`, since AltStore
rejects an `.ipa` that disagrees with its source.

### Runner

The remaining jobs run on self-hosted disposable single-job KVM VMs labelled `self-hosted`,
`Linux`, `X64` and `ci-lectica-x64`. Three runners share the label, so three build jobs
run at once and the rest queue. Each job boots a fresh VM (4 vCPUs, 8 GiB) with Docker
and Nix, so nothing (Cargo, Nix store, Android SDK) is cached between jobs, and every job
downloads and compiles from scratch. Because the repository is public, the pool admits
it only while, in *Settings → Actions → General*, fork pull request workflows require
approval for all external contributors and the default `GITHUB_TOKEN` permission is
read-only. The release job asks for `contents: write` itself.

### Android signing secrets

So each nightly APK installs over the previous one, set these repository secrets
(*Settings → Secrets and variables → Actions*) from a dedicated nightly keystore, made
as in [Create the keystore](#create-the-keystore-once). Do not reuse the release key.

- `ANDROID_KEYSTORE_BASE64`: the keystore file, `base64 -w0 nightly.jks`
- `ANDROID_KEY_ALIAS`, `ANDROID_KEYSTORE_PASSWORD`, optionally `ANDROID_KEY_PASSWORD`

Without them the APKs are signed with a key made for that run only, and a phone has to
uninstall one nightly before it can install the next.
