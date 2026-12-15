//! The shared library the Lectica APK loads (`liblectica_android.so`).
//!
//! It holds only the JNI entry points; the app itself is the `lectica` library. This is the one
//! workspace crate allowed `unsafe` (see `Cargo.toml`): exporting a JNI symbol needs
//! `#[unsafe(no_mangle)]`, and `ndk-context` can only be initialised through an `unsafe fn`.
//! Everything else goes through `jni`'s checked API.
//!
//! Entry points, all called from Kotlin in `android/src/main/java/dk/lectica/app/`:
//!
//! - `JNI_OnLoad` (from `rune::android_main!`): binds Rune's `RuneView` and registers
//!   `lectica::android::run` as the UI entry.
//! - `LecticaNative.initialize(context, filesDir)`: runs first in every process (activity or sync job).
//!   It hands the application context to `lectica`, `rustls-platform-verifier` (TLS certificate
//!   checks through Android's trust store) and `ndk-context` (read by the Keystore credential
//!   store and the biometric prompt).
//! - `LecticaNative.backgroundSync()`: one background sync pass for `LecticaSyncJob`.
//! - `LecticaNative.widgetSnapshot()`: the home-screen widget's content as JSON, for `LecticaWidget`.
//! - `LecticaNative.setInFront(inFront)`: `LecticaActivity`'s resume and pause, for work that waits
//!   until Lectica is in front again (`lectica::android::set_in_front`).
#![cfg(target_os = "android")]

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JObject, JString};
use jni::sys::{jboolean, jint};
use jni::{EnvUnowned, jni_sig, jni_str};
use std::path::PathBuf;
use std::sync::Once;

rune::android_main!(lectica::android::run);

static NDK_CONTEXT: Once = Once::new();

/// `LecticaNative.initialize(Context, String)`. Idempotent: the first call in a process wins.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_lectica_app_LecticaNative_initialize<'caller>(
    mut unowned: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
    files_dir: JString<'caller>,
) {
    unowned
        .with_env(|env| -> jni::errors::Result<()> {
            let application = env
                .call_method(
                    &context,
                    jni_str!("getApplicationContext"),
                    jni_sig!("()Landroid/content/Context;"),
                    &[],
                )?
                .l()?;
            let files_dir = PathBuf::from(files_dir.try_to_string(env)?);
            // Resolved here, on a Java thread whose class loader sees the app's classes.
            let platform = env.find_class(jni_str!("dk/lectica/app/LecticaPlatform"))?;
            let host = lectica::android::Host {
                context: env.new_global_ref(&application)?,
                platform: env.new_global_ref(&platform)?,
                files_dir,
            };
            if !lectica::android::install(host) {
                return Ok(());
            }
            if let Err(error) = rustls_platform_verifier::android::init_with_env(env, application) {
                tracing::error!(%error, "TLS certificate verifier could not be initialised");
            }
            let vm = env.get_java_vm()?.get_raw();
            if let Some(context) = lectica::android::context_raw() {
                NDK_CONTEXT.call_once(|| {
                    // SAFETY: `vm` is this process's JavaVM, valid for the process's lifetime.
                    // `context` is a JNI global reference owned by the `Host` that
                    // `lectica::android::install` just stored in a process-wide `OnceLock`, so it
                    // is never deleted. `call_once` keeps this to the single call `ndk-context`
                    // allows.
                    unsafe { ndk_context::initialize_android_context(vm.cast(), context.cast()) }
                });
            }
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `LecticaNative.backgroundSync(): Int`, run by `LecticaSyncJob` on a worker thread.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_lectica_app_LecticaNative_backgroundSync<'caller>(
    mut unowned: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> jint {
    unowned
        .with_env(|_env| -> jni::errors::Result<jint> {
            Ok(lectica::android::background::background_sync())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `LecticaNative.widgetSnapshot(): String`, called by `LecticaWidget` on a worker thread.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_lectica_app_LecticaNative_widgetSnapshot<'caller>(
    mut unowned: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JString<'caller> {
    unowned
        .with_env(|env| -> jni::errors::Result<JString<'caller>> {
            JString::from_str(env, lectica::android::widget::snapshot_json())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `LecticaNative.setInFront(Boolean)`, called from `LecticaActivity.onResume` and `onPause`.
#[allow(unsafe_code)] // `no_mangle` exports the JNI symbol; the body is safe code.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_lectica_app_LecticaNative_setInFront<'caller>(
    mut unowned: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    in_front: jboolean,
) {
    unowned
        .with_env(|_env| -> jni::errors::Result<()> {
            lectica::android::set_in_front(in_front);
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}

/// `LecticaNative.selfTest(): String`. Debug builds only (see `lectica::android::self_test`).
#[cfg(debug_assertions)]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dk_lectica_app_LecticaNative_selfTest<'caller>(
    mut unowned: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JString<'caller> {
    unowned
        .with_env(|env| -> jni::errors::Result<JString<'caller>> {
            JString::from_str(env, lectica::android::self_test())
        })
        .resolve::<ThrowRuntimeExAndDefault>()
}
