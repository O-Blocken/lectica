# Lectica for Android

The Android app is the same Rune app as the desktop build: `crates/lectica` is a library with a
desktop `main.rs` and an Android entry point, and `crates/lectica-android` is the `cdylib` the APK
loads. There is no Gradle project. `scripts/android.sh` compiles the Rust library, the Kotlin host
and the resources with the SDK tools directly and signs the APK.

## Toolchain

Everything comes from the Nix flake's Android shell:

```bash
nix develop .#android
```

It provides the pinned Rust toolchain with the `x86_64-linux-android` and `aarch64-linux-android`
targets, the Android SDK (platform 35, build-tools 35.0.0, NDK, emulator, an x86_64 Google APIs
system image), JDK 17, Kotlin, Python 3 and `zip`, and sets `ANDROID_HOME`, `ANDROID_SDK_ROOT`,
`ANDROID_NDK_LATEST_HOME` and `JAVA_HOME`. The SDK is unfree; the shell accepts its licence through
a separate nixpkgs instance, so the default shell stays free.

## Building and running

```bash
scripts/android.sh check                  # cargo check for the Android target
scripts/android.sh clippy                 # clippy with -D warnings
scripts/android.sh build [--release] [--abi x86_64|arm64-v8a]
scripts/android.sh run   [--release] [--abi x86_64|arm64-v8a]   # build, install, start
scripts/android.sh release [--abi x86_64|arm64-v8a]              # optimised APK, your signing key
```

The default ABI is `x86_64` (the emulator); use `--abi arm64-v8a` for a phone. The APK lands in
`target/android/<abi>/<debug|release>/lectica-<abi>.apk`. Debug and release builds are signed with
one debug key per user, `~/.android/lectica-debug.keystore` (override with
`LECTICA_DEBUG_KEYSTORE`), created on first use and shared by every checkout and worktree, so a
build from any branch updates the installed app in place with `adb install -r`. With different
keys Android refuses the update, and the only way past that is an uninstall, which deletes the
app's data and its saved sign-in; never uninstall an app that holds a real account.
A distributable release needs its own signing key: `scripts/android.sh release` builds an
optimised (LTO, stripped) APK, arm64-v8a by default, signs it with the keystore named by
`LECTICA_KEYSTORE`, `LECTICA_KEY_ALIAS`, `LECTICA_KEYSTORE_PASSWORD` and optionally
`LECTICA_KEY_PASSWORD`, verifies it and prints the certificate fingerprint. It refuses to start
without those variables and never installs. Creating the keystore and the release checklist are in
[`RELEASING.md`](RELEASING.md#android-apk); keystores (`*.jks`, `*.keystore`) are git-ignored and
must never be committed.

The script builds `liblectica_android.so` with the NDK's clang for API 26, compiles Rune's Kotlin
host (found through `cargo metadata`), `dk.lectica.app` and the vendored verifier class together,
dexes them with the Kotlin standard library, links the resources with `aapt2` and aligns and signs
the result. The launcher icons come from `assets/icons/lectica-*.png`, and the notification icon
from `assets/icons/tray-idle-*.png`.

### Emulator

```bash
avdmanager create avd -n lectica-api35 -k "system-images;android-35;google_apis;x86_64" -d pixel_7
emulator -avd lectica-api35 -gpu host
```

If the host has no usable GPU, use `-gpu swiftshader_indirect -feature -Vulkan`. SwiftShader's
Vulkan can crash the emulator when wgpu opens a device; without Vulkan, Rune falls back to GLES.

Debug builds take two extras:

- `adb shell am start -n dk.lectica.app/.LecticaActivity --ez demo true` starts in demo mode
  (`LECTICA_DEMO=1`).
- `--ez selftest true` runs a self-test and logs it under the `lectica` tag: a throwaway
  credential written, read and deleted in the Keystore, one test notification, the sync job
  scheduled, and an HTTPS request to Studica.

`adb shell cmd jobscheduler run -f dk.lectica.app 19525` runs the background sync job at once
(it exists only while a session is active).

The emulator's host keyboard must be on (`hw.keyboard=yes` in the AVD's `config.ini`) to type with the laptop keyboard.

## How the platform pieces work

| Need | Android implementation |
| --- | --- |
| Saved login | `TokenStore` (`crates/lectica/src/platform/keyring.rs`) writes through `src/android/credentials.rs`, which uses `android-native-keyring-store`: an AES-GCM key in the Android Keystore encrypts the secret, and the ciphertext is kept in app-private SharedPreferences. The chunked token format is the same as on desktop. `allowBackup` is off, so a backup cannot carry it to another device |
| Biometric unlock | Opt-in (Settings > Security). `src/lock.rs` locks the app at start and after 60 s in the background; `src/android/biometric.rs` shows the system BiometricPrompt through `robius-authentication`, with fingerprint, face or the device PIN/pattern/password. Turning the setting on needs one successful prompt. The lock covers the UI; background sync keeps running |
| Calendar export | Not offered. Settings > Calendar (the desktop `.ics` export through Rune's `save_file` dialog) is hidden on Android, whose path-based dialogs are refused. Sharing the file needs a `FileProvider` and an `ACTION_SEND` intent from `LecticaPlatform`; this is not built yet |
| Notifications | `rune-notify` has no Android backend, so `RuneToastSink` calls `LecticaPlatform.notify` over JNI and posts to the "Schedule changes" channel. Android 13+ asks for the notification permission once a session is active |
| Background polling | No tray or always-on process. While signed in, `LecticaSyncJob` (a `JobService`) is scheduled every 30 minutes with a network constraint, persisted across reboots. Each run calls `backgroundSync` in Rust: one `sync_once` against the cache, notifications for the changes, nothing if the app's own poller is running. The same pass delivers the deadline reminders, new-grade notices and weekly preview that are due, so they arrive when the job runs (about every 30 minutes, at JobScheduler's discretion) rather than at the exact minute. An expired or missing session posts one notification (expired only) and cancels the job |
| TLS | `reqwest` with rustls checks certificates with `rustls-platform-verifier`, which calls the vendored `org.rustls.platformverifier.CertificateVerifier` class. It carries one patch (see its `README.md`): a certificate fails revocation only when Android reports it revoked, because Android cannot determine the status of certificates without an OCSP URL, such as Studica's Let's Encrypt one, and upstream rejected those as revoked |
| MitID app | On the open-app, approve and code steps of sign-in, an Open MitID app button calls `LecticaPlatform.openMitIdApp`: it starts `dk.mitid.app.android` (declared under `<queries>` so Android 11+ lets the app see it), or opens its Play Store page, or the web listing without a store. The desktop has no button, as the app is on another device |
| Home-screen widget | `LecticaWidget` (an `AppWidgetProvider`, 4x2 by default, resizable) lays out `RemoteViews` from the JSON `LecticaNative.widgetSnapshot` returns. Rust (`lectica::widget`, `src/android/widget.rs`) reads today's lessons and the change log from the cache and builds the whole model: the current or next lesson, the rest of today, change statuses, today's change count, every string from the catalogs and the language's reading direction (the LTR or RTL layout is chosen from it, so the app's language decides, not the phone's); it carries no tokens. Redraws: whenever Rust reports a snapshot, session expiry, sign-out or settings change (`LecticaPlatform.updateWidgets`, from the UI's backend or the sync job), when the sync job ends, when the widget is added or resized, and at the next lesson boundary or midnight through one inexact `AlarmManager.set` alarm (no exact-alarm permission, so Android may delay it a few minutes; a 30-minute `updatePeriodMillis` is the safety net). The number of upcoming lessons follows the widget's height. A `session-expired` marker file in the files directory tells the snapshot about an expired session, which the cache does not record. Colours come from `res/values/colors.xml` and `values-night/colors.xml`; tapping opens the app (not a specific lesson) |
| Storage | The cache and settings live in the app's private files directory, which Kotlin passes to Rust at start; logs go to logcat |
| Insets | The UI is drawn edge to edge, and `ui::safe_area` pads it by Rune's safe area and keyboard inset |

`crates/lectica-android/src/lib.rs` holds the JNI exports (`LecticaNative.initialize`,
`backgroundSync`, and in debug builds `selfTest`). `initialize` stores the application context and
files directory and initialises `ndk-context` and the TLS verifier. It runs before the UI and in
the job, which can start without an activity. These exports are the only `unsafe` code in the
workspace; the crate overrides the workspace's `forbid(unsafe_code)` with `deny` plus a scoped
allow, and every block has a `SAFETY` comment.

On Android the app leaves out the desktop-only parts: tray, autostart, single instance and the
`--hidden` start, and the schedule opens in Day view by default.

On a phone (a screen whose shorter side is below 600 pt, in either orientation) the app uses
the phone layout in `crates/lectica/src/ui/phone.rs`. A bottom tab bar replaces the sidebar, and
the schedule becomes an agenda: in Day view a strip of the week's days over that day's lesson
cards, in Week view every school day with its lessons. The top bar stacks its controls and gets
the sync button, and the detail panel takes the full width. It behaves like an Android app:
Back closes the lesson panel or calendar, then returns to the Schedule tab, and only then leaves
the app; a sideways swipe on the schedule turns the day or week; tabs, day chips and swipes tick
the haptics; and a running sync lights the sync button and a bar under the top bar. The calendar opens as a bottom sheet over a scrim and the school Microsoft sign-in as a full-screen dialog, both with 48 dp touch targets; Back closes them. Changes,
Absence and Settings use tighter margins and stack what would otherwise squeeze. The app follows the device's light or dark mode unless Settings > Appearance fixes one. Only the Android build turns the
layout on (`App::phone`); a tablet keeps the regular layout, and the desktop never gets it. Render
it headless with `cargo run -p lectica -- --snap out.png --scene phone-day --size 412x915`.

## Known issues

- On the emulator with `-gpu host`, the UI sometimes renders washed out (lighter greys) after
  focus changes. It could not be reproduced on demand and has not been checked on a phone.
