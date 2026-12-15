//! Lectica app: Rune UI plus OS plumbing (tray, notifications, keyring, autostart).
//!
//! The desktop binary (`src/main.rs`) calls [`desktop_main`]; the Android entry point
//! (`crates/lectica-android`) calls into [`android`].

#[cfg(target_os = "android")]
pub mod android;
#[cfg(any(target_os = "android", test))]
#[path = "android/foreground.rs"]
mod android_foreground;
#[cfg(test)]
mod android_review_tests;
#[cfg(any(target_os = "android", test))]
#[path = "android/widget_cache.rs"]
mod android_widget_cache;
mod app;
mod backend;
mod demo;
mod focus;
mod i18n;
mod links;
mod lock;
mod microsoft;
mod palette;
mod platform;
mod real;
mod scenes;
mod settings;
mod timeline;
mod ui;
#[cfg_attr(not(target_os = "android"), allow(dead_code))] // the widget is Android-only
mod widget;

use app::App;
use backend::AppPaths;
use platform::notify::NotificationDispatcher;
#[cfg(not(target_os = "android"))]
use platform::tray::TrayController;
use rune::AppSpec;
use studica_core::Cache;
use tracing_subscriber::EnvFilter;

pub const APP_ID: &str = "dk.lectica.app";

/// Desktop entry point: headless scene rendering, single-instance hand-off, then the app.
pub fn desktop_main() {
    init_logging();
    // Rune parses its own flags here, before any OS or backend state is initialized.
    if rune::is_headless() {
        rune::run(spec());
        return;
    }
    // Windows shows the executable's embedded icon (resource name ID 1, embedded by
    // `build.rs`); other platforms use the bundled 256 px PNG. Rune applies it to every window
    // opened after this call.
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    #[cfg(not(target_os = "windows"))]
    if let Err(error) =
        rune::set_app_icon(&include_bytes!("../../../assets/icons/lectica-256.png")[..])
    {
        tracing::warn!(%error, "app icon could not be set");
    }
    rune::set_app_id(APP_ID);
    if !rune::single_instance(APP_ID) {
        tracing::info!("second launch handed off to the running Lectica instance");
        return;
    }
    run_native();
}

fn spec() -> AppSpec<App> {
    AppSpec::<App> {
        scenes: scenes::ALL,
        min_size: if cfg!(target_os = "android") {
            None
        } else {
            Some((900.0, 600.0))
        },
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        ..AppSpec::new("Lectica", (1100.0, 720.0), App::live_demo, ui::view)
    }
}

fn run_native() {
    #[cfg(not(target_os = "android"))]
    if let Err(error) = platform::notify::register() {
        tracing::warn!(%error, "native notification identity could not be registered");
    }
    let paths = match AppPaths::discover() {
        Ok(paths) => paths,
        Err(error) => {
            tracing::error!(%error, "OS storage directories could not be resolved");
            return;
        }
    };
    let settings = settings::load(&paths.settings_toml);
    let demo_changes = backend::demo_changes_requested();
    let demo_mode = backend::demo_requested();
    let cache_path = paths.cache_path(demo_mode).to_path_buf();
    tracing::debug!(
        cache = if demo_mode { "demo" } else { "real" },
        "schedule cache file selected"
    );
    if let Some(parent) = cache_path.parent()
        && let Err(error) = backend::prepare_cache_directory(parent)
    {
        tracing::error!(%error, "cache directory could not be created");
        return;
    }
    let cache_existed = backend::cache_file_existed(&cache_path);
    let cache = match Cache::open(&cache_path) {
        Ok(cache) => cache,
        Err(error) => {
            tracing::error!(%error, "schedule cache could not be opened");
            return;
        }
    };
    tracing::info!(created = !cache_existed, "schedule cache ready");
    let pending = if demo_mode {
        backend::demo(cache, settings.clone(), paths.settings_toml, demo_changes)
    } else {
        backend::real(
            cache,
            settings.clone(),
            paths.settings_toml,
            cache_path,
            paths.signed_out_marker,
        )
    };
    let (pending, connection, initial) = match pending {
        Ok(backend) => backend,
        Err(error) => {
            tracing::error!(%error, "backend could not be initialized");
            return;
        }
    };
    let startup_session = pending.startup_session();
    let startup_microsoft = pending.startup_microsoft();

    // Android owns the activity lifecycle: there is no tray, no window-less start and nothing to
    // keep running after the last page closes.
    #[cfg(not(target_os = "android"))]
    let app = {
        // Closing the window to the tray also drops the GPU device, surface and renderer caches.
        let mut app = rune::App::new(spec())
            .keep_running()
            .release_gpu_when_closed()
            .on_quit(on_quit);
        if std::env::args_os().any(|argument| argument == "--hidden") {
            app = app.windowless();
        }
        // Software rendering keeps the window on Rune's CPU painter instead of handing over to
        // the GPU. `RUNE_CPU_FIRST` still overrides it for one run.
        if settings.software_renderer {
            tracing::info!("software rendering selected in settings");
            app = app.cpu_first(rune::CpuFirst::Only);
        }
        app
    };
    #[cfg(target_os = "android")]
    let app = rune::App::new(spec()).on_quit(on_quit);
    // Arabic, Urdu and Persian: prefer fonts that shape the script (Noto on Linux, the
    // system's own elsewhere) over a last-resort font that would draw unjoined letters.
    let app = app
        .script_fallback(
            *b"Arab",
            "Noto Sans Arabic, Noto Naskh Arabic, Segoe UI, Geeza Pro",
        )
        .on_focus(lock::on_focus);
    let handle = app.handle();
    #[cfg(not(target_os = "android"))]
    let tray = match TrayController::new(handle.clone()) {
        Ok(tray) => Some(tray),
        Err(error) => {
            tracing::warn!(%error, "system tray is unavailable");
            None
        }
    };
    #[cfg(target_os = "android")]
    let tray = None;
    let app = app.init(move || {
        App::with_backend(
            initial,
            settings,
            connection,
            tray,
            NotificationDispatcher::default(),
            demo_mode,
            startup_session,
            startup_microsoft,
        )
    });
    let wake = handle.clone();
    if let Err(error) = pending.spawn(move || wake.wake()) {
        tracing::error!(%error, "background thread could not be started");
    }
    tracing::info!(demo_mode, demo_changes, "Lectica started");
    app.run();
}

fn on_quit(app: &mut App, _: &mut rune::Tx) {
    app.shutdown_backend();
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new("lectica=info,studica_core=info,mitid_auth=info,rune=warn,rune_notify=warn")
    });
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        // On Android stdout goes to logcat (Rune forwards it), which shows escape codes raw.
        .with_ansi(!cfg!(target_os = "android"))
        .with_target(true)
        .try_init();
}
