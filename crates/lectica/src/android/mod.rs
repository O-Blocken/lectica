//! Android integration: the app entry point, the host objects handed over by the Kotlin side,
//! notifications, the Keystore-backed credential store, the biometric lock and the background
//! sync job.
//!
//! Everything here is safe Rust over `jni`'s checked API. The raw JNI entry points (and the one
//! `ndk-context` initialisation) live in `crates/lectica-android`, the only crate allowed `unsafe`.
//! It calls [`install`] once per process before the UI or the background job runs.

pub mod background;
pub mod biometric;
pub(crate) mod credentials;
pub mod widget;

use jni::objects::{Global, JClass, JObject, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::android_foreground::{Foreground, ForegroundGuard};

/// The objects the Kotlin side hands over in `LecticaNative.initialize`.
pub struct Host {
    /// The application `Context` (never an `Activity`, so it outlives every page).
    pub context: Global<JObject<'static>>,
    /// `dk.lectica.app.LecticaPlatform`, resolved on a thread that sees the app's class loader:
    /// native threads cannot `FindClass` app classes themselves.
    pub platform: Global<JClass<'static>>,
    /// `Context.getFilesDir()`: app-private storage for the cache, settings and markers.
    pub files_dir: PathBuf,
}

static HOST: OnceLock<Host> = OnceLock::new();

/// Set when the UI's backend thread runs in this process, so the background job stays out of its
/// way (both would otherwise sync the same SQLite cache and session).
static FOREGROUND: Foreground = Foreground::new();

/// Stores the host objects. The first call wins; later calls (a recreated activity, the sync job
/// in a process that already has a UI) keep the original objects and return `false`.
pub fn install(host: Host) -> bool {
    HOST.set(host).is_ok()
}

/// The raw application-context reference the installed [`Host`] keeps alive for the whole
/// process. `crates/lectica-android` hands it to `ndk-context` for the crates that read it there.
pub fn context_raw() -> Option<jni::sys::jobject> {
    HOST.get().map(|host| host.context.as_raw())
}

pub(crate) fn files_dir() -> Option<&'static Path> {
    HOST.get().map(|host| host.files_dir.as_path())
}

/// The UI entry point `rune::android_main!` runs when `RuneView` starts.
pub fn run() {
    crate::init_logging();
    if HOST.get().is_none() {
        tracing::error!("android host objects missing; LecticaNative.initialize did not run");
        return;
    }
    crate::run_native();
}

pub(crate) fn foreground_backend_guard() -> ForegroundGuard<'static> {
    FOREGROUND.enter()
}

pub(crate) fn foreground_running() -> bool {
    FOREGROUND.running()
}

/// Runs `f` with a JNI environment on the current thread (attaching it if needed), the
/// application context and the `LecticaPlatform` class. `None` before [`install`] or when the
/// call failed; a thrown Java exception is caught and reported as a failure, never left pending.
pub(crate) fn with_platform<T>(
    f: impl FnOnce(&mut Env, &JObject<'static>, &JClass<'static>) -> jni::errors::Result<T>,
) -> Option<T> {
    let host = HOST.get()?;
    let vm = match JavaVM::singleton() {
        Ok(vm) => vm,
        Err(error) => {
            tracing::warn!(%error, "java vm unavailable");
            return None;
        }
    };
    match vm.attach_current_thread(|env| f(env, &host.context, &host.platform)) {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::warn!(%error, "android platform call failed");
            None
        }
    }
}

/// Posts (or replaces, for the same `tag`) a notification through `LecticaPlatform.notify`.
/// Returns whether Android accepted it; `false` also when notifications are not permitted.
pub(crate) fn post_notification(tag: &str, title: &str, body: &str) -> bool {
    with_platform(|env, context, platform| {
        let tag = env.new_string(tag)?;
        let title = env.new_string(title)?;
        let body = env.new_string(body)?;
        env.call_static_method(
            platform,
            jni_str!("notify"),
            jni_sig!(
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z"
            ),
            &[
                JValue::Object(context),
                JValue::Object(&tag),
                JValue::Object(&title),
                JValue::Object(&body),
            ],
        )?
        .z()
    })
    .unwrap_or(false)
}

/// Asks Android to show the notification permission prompt (Android 13+) when it has not been
/// granted yet. A no-op on older versions and when no activity is in front.
pub(crate) fn request_notification_permission() {
    let _ = with_platform(|env, _, platform| {
        env.call_static_method(
            platform,
            jni_str!("requestNotificationPermission"),
            jni_sig!("()V"),
            &[],
        )
        .map(|_| ())
    });
}

/// `LecticaActivity` resumed (`true`) or paused (`false`): see [`crate::focus`].
pub fn set_in_front(in_front: bool) {
    crate::focus::set_in_front(in_front);
}

/// What [`open_mitid_app`] did; mirrors the `MITID_*` codes in `LecticaPlatform.kt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MitIdLaunch {
    /// The MitID app came to the front.
    Opened,
    /// The app is not installed; its store page opened instead.
    Store,
    /// Nothing could be opened.
    Failed,
}

/// Opens the MitID app on this phone, where a pending sign-in request waits, or its store page
/// when it is not installed. With an app-switch link the app opens on that request and skips its
/// QR scan; the link carries a session ticket and is never logged.
pub(crate) fn open_mitid_app(app_switch: Option<&mitid_auth::AppSwitchLink>) -> MitIdLaunch {
    let code = with_platform(|env, context, platform| {
        let link = match app_switch {
            Some(link) => env.new_string(link.url().as_str())?.into(),
            None => JObject::null(),
        };
        env.call_static_method(
            platform,
            jni_str!("openMitIdApp"),
            jni_sig!("(Landroid/content/Context;Ljava/lang/String;)I"),
            &[JValue::Object(context), JValue::Object(&link)],
        )?
        .i()
    });
    let launch = match code {
        Some(0) => MitIdLaunch::Opened,
        Some(1) => MitIdLaunch::Store,
        _ => MitIdLaunch::Failed,
    };
    tracing::info!(?launch, app_switch = app_switch.is_some(), "open MitID app");
    launch
}

/// Brings Lectica back in front after MitID approved a sign-in in the MitID app, closing the
/// MitID screen that [`open_mitid_app`] put on top of it. Whether Android allowed it shows in the
/// in-front state (`crate::focus`), not here: a blocked start can still return true.
pub(crate) fn return_from_mitid_app() {
    let started = with_platform(|env, context, platform| {
        env.call_static_method(
            platform,
            jni_str!("returnFromMitIdApp"),
            jni_sig!("(Landroid/content/Context;)Z"),
            &[JValue::Object(context)],
        )?
        .z()
    });
    tracing::info!(started = started.unwrap_or(false), "return from MitID app");
}

/// Schedules (or cancels) the periodic background sync job through `LecticaPlatform`.
pub(crate) fn set_background_sync(enabled: bool) {
    let _ = with_platform(|env, context, platform| {
        env.call_static_method(
            platform,
            jni_str!("setBackgroundSync"),
            jni_sig!("(Landroid/content/Context;Z)V"),
            &[JValue::Object(context), JValue::Bool(enabled)],
        )
        .map(|_| ())
    });
}

/// Debug builds only: exercises the Android integration on a device without signing in and
/// returns one line per check. Started with `adb shell am start -n dk.lectica.app/.LecticaActivity
/// --ez selftest true` (see docs/ANDROID.md). Touches only a throwaway credential, one test
/// notification and an unauthenticated request to the Studica web host; never a real session.
#[cfg(debug_assertions)]
pub fn self_test() -> String {
    let mut lines = Vec::new();
    let keystore = (|| -> Result<String, String> {
        let store = credentials::AndroidCredentials::system().map_err(|e| e.to_string())?;
        let service = "lectica/self-test";
        store
            .write(service, b"self-test-value")
            .map_err(|e| e.to_string())?;
        let read = store.read(service).map_err(|e| e.to_string())?;
        store.delete(service).map_err(|e| e.to_string())?;
        let gone = store.read(service).map_err(|e| e.to_string())?.is_none();
        Ok(
            if read.as_deref() == Some(&b"self-test-value"[..]) && gone {
                "ok".to_owned()
            } else {
                "mismatch".to_owned()
            },
        )
    })();
    lines.push(format!("keystore: {}", keystore.unwrap_or_else(|e| e)));
    let posted = post_notification("self-test", "Lectica self-test", "Notifications work.");
    lines.push(format!(
        "notification: {}",
        if posted { "posted" } else { "not permitted" }
    ));
    set_background_sync(true);
    lines.push("sync job: scheduled".to_owned());
    let tls = std::thread::spawn(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(async {
            let response = reqwest::Client::new()
                .get("https://app.studica.dk/")
                .send()
                .await
                .map_err(|e| format!("error: {e:?}"))?;
            Ok::<_, String>(format!("HTTP {}", response.status().as_u16()))
        })
    })
    .join()
    .unwrap_or_else(|_| Err("panicked".to_owned()));
    lines.push(format!("tls: {}", tls.unwrap_or_else(|e| e)));
    let report = lines.join("\n");
    tracing::info!("self-test\n{report}");
    report
}
