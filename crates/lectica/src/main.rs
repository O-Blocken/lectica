//! Lectica desktop app: Rune UI plus OS plumbing (tray, notifications, keyring, autostart).
//!
//! Run it with `cargo run -p lectica`, or render a named scene headless with
//! `cargo run -p lectica -- --snap out.png --scene week` (`--list-scenes` lists them).

mod app;
mod backend;
mod demo;
mod i18n;
mod microsoft;
mod platform;
mod real;
mod scenes;
mod settings;
mod timeline;
mod ui;

use app::App;
use backend::AppPaths;
use platform::notify::NotificationDispatcher;
use platform::tray::TrayController;
use rune::AppSpec;
use studica_core::Cache;
use tracing_subscriber::EnvFilter;

pub const APP_ID: &str = "dk.lectica.app";

fn main() {
    init_logging();
    // Rune parses its own flags here, before any OS or backend state is initialized.
    if rune::is_headless() {
        rune::run(spec());
        return;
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
        min_size: Some((900.0, 600.0)),
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        ..AppSpec::new("Lectica", (1100.0, 720.0), App::live_demo, ui::view)
    }
}

fn run_native() {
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

    // Closing the window to the tray also drops the GPU device, surface and renderer caches.
    let mut app = rune::App::new(spec())
        .keep_running()
        .release_gpu_when_closed()
        .on_quit(on_quit);
    if std::env::args_os().any(|argument| argument == "--hidden") {
        app = app.windowless();
    }
    let handle = app.handle();
    let tray = match TrayController::new(handle.clone()) {
        Ok(tray) => Some(tray),
        Err(error) => {
            tracing::warn!(%error, "system tray is unavailable");
            None
        }
    };
    app = app.init(move || {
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
        EnvFilter::new("lectica=info,studica_core=info,rune=warn,rune_notify=warn")
    });
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init();
}
