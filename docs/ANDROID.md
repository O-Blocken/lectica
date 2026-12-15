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
| Biometric unlock | Opt-in (Settings > Security). `src/lock.rs` locks the app at start and after 60 s in the background. `src/android/biometric.rs` shows the system BiometricPrompt through `robius-authentication`, with fingerprint, face or the device PIN/pattern/password. Turning the setting on needs one successful prompt. The widget shows a lock message for as long as the setting is enabled. Background sync keeps running |
| Calendar export | Not offered. Settings > Calendar (the desktop `.ics` export through Rune's `save_file` dialog) is hidden on Android, whose path-based dialogs are refused. Sharing the file needs a `FileProvider` and an `ACTION_SEND` intent from `LecticaPlatform`; this is not built yet |
| Notifications | `rune-notify` has no Android backend, so `RuneToastSink` calls `LecticaPlatform.notify` over JNI and posts to the "Schedule changes" channel. Android 13+ asks for the notification permission once a session is active |
| Background polling | No tray or always-on process. While signed in, `LecticaSyncJob` (a `JobService`) is scheduled every 30 minutes with a network constraint, persisted across reboots. Each run calls `backgroundSync` in Rust: one `sync_once` against the cache, notifications for the changes, nothing if the app's own poller is running. The same pass delivers the deadline reminders, new-grade notices and weekly preview that are due, so they arrive when the job runs (about every 30 minutes, at JobScheduler's discretion) rather than at the exact minute. An expired or missing session posts one notification (expired only) and cancels the job |
| TLS | `reqwest` with rustls checks certificates with `rustls-platform-verifier`, which calls the vendored `org.rustls.platformverifier.CertificateVerifier` class. The local patch checks the end-entity CRL before OCSP when the server staples no OCSP response, so a certificate without an OCSP responder whose CRL cannot be fetched counts as undetermined rather than untrusted, and allows the revocation pass to continue with a warning only for `UNDETERMINED_REVOCATION_STATUS`. It returns `Revoked` for `REVOKED` and `UnknownCert` for every other certificate-path validation exception reason. See the verifier's `README.md` |
| MitID app | Sign-in on the phone works like MitID's own mobile web client: `init-auth` reports an `AppSwitch` channel binding in its risk data, and on the open-app, approve, code and QR steps an Open MitID app button calls `LecticaPlatform.openMitIdApp` with MitID's app-switch link (`https://appswitch.mitid.dk/?ticket=...&returnUrl=undefined`), so the MitID app opens on the request as a same-device sign-in and skips its QR scan. Without a link it starts `dk.mitid.app.android` (declared under `<queries>` so Android 11+ lets the app see it), or opens its Play Store page, or the web listing without a store. The MitID app cannot switch back to Lectica itself (MitID's `returnUrl` only takes browsers), so once the poll sees the approval while Lectica is behind, Lectica brings itself back: `LecticaPlatform.returnFromMitIdApp` relaunches the `singleTask` `LecticaActivity` with `CLEAR_TOP`, which closes the MitID screen the open-app button started inside Lectica's task. Android allows the start because Lectica has an activity in the foreground task. Android cuts the network of an app in the background or behind the lock screen, so the app poll and the Studica bootstrap after MitID retry transient failures (about three and two minutes) and finish once Lectica is back in front. The requests between the approval and that bootstrap (MitID's finish, NemLog-in and the broker) do not retry, and failed when the approval arrived behind the MitID app; the login driver now holds them until `LecticaActivity` is resumed again (`crate::focus`, fed by `onResume`/`onPause` through `LecticaNative.setInFront`), whether Lectica returns by itself or the user comes back with Back or the launcher. The Microsoft device-code poll does the same until its code expires. The desktop has no button, as the app is on another device |
| Home-screen widget | `LecticaWidget` (an `AppWidgetProvider`, 4x2 by default, resizable) lays out `RemoteViews` from the JSON `LecticaNative.widgetSnapshot` returns. Rust reads today's lessons and changes from the cache and builds the model with the current or next lesson, the rest of today, change statuses, today's change count, catalog strings and the app language's reading direction. The widget redraws when the backend reports a snapshot, finishes loading a schedule window, reports session expiry or sign-out, or applies settings, and when the widget is added or resized. An inexact `AlarmManager.set` alarm redraws at the next lesson boundary or midnight, with a 30-minute `updatePeriodMillis` as a fallback. The widget's height determines how many rows are visible, and the overflow count includes every hidden lesson. Marker files distinguish sign-out and expiry from an empty or missing cache. Colours come from `res/values/colors.xml` and `values-night/colors.xml`. Tapping opens the app |
| Storage | The cache and settings live in the app's private files directory, which Kotlin passes to Rust at start; logs go to logcat |
| Insets | The UI is drawn edge to edge, and `ui::safe_area` pads it by Rune's safe area and keyboard inset |

`crates/lectica-android/src/lib.rs` holds the JNI exports (`LecticaNative.initialize`,
`backgroundSync`, `widgetSnapshot`, `setInFront`, and in debug builds `selfTest`). `initialize` stores the application context and
files directory and initialises `ndk-context` and the TLS verifier. It runs before the UI and in
the job, which can start without an activity. These exports are the only `unsafe` code in the
workspace. The crate opts out of the workspace lint table and sets its own
`unsafe_code = "deny"` with scoped allows. Every unsafe block has a `SAFETY` comment.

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
