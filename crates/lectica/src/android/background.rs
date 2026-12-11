//! The periodic background sync. Android runs `dk.lectica.app.LecticaSyncJob` (a `JobService`)
//! about every 30 minutes on an unmetered-or-any network; it calls [`background_sync`] on a
//! worker thread, possibly in a process with no UI at all.
//!
//! It is one pass of the same backend the UI uses: refresh the saved session from the Keystore,
//! fetch and diff the scheduled window into the SQLite cache, and post the coalesced change
//! notifications. JobScheduler's period (15 minutes at least, with its own flex) replaces the
//! desktop poller's adaptive interval and jitter while the app is not on screen; with the UI up,
//! the in-process poller runs exactly as on desktop and this job steps aside.

use crate::backend::{self, AppPaths};
use crate::i18n;
use crate::platform::notify::NotificationDispatcher;
use crate::settings;
use studica_core::Cache;

/// Return codes understood by `LecticaSyncJob`.
pub const DONE: i32 = 0;
/// Nothing to sync until the person signs in again: the job unschedules itself; the next app
/// start or sign-in schedules it again.
pub const STOP: i32 = 2;

/// One background sync pass; returns [`DONE`] or [`STOP`]. Failures (offline, a server error,
/// a cache error) return [`DONE`]: the next period simply tries again.
pub fn background_sync() -> i32 {
    crate::init_logging();
    if super::foreground_running() {
        tracing::debug!("background sync skipped: the app's own poller is running");
        return DONE;
    }
    let Ok(paths) = AppPaths::discover() else {
        tracing::warn!("background sync: storage directory unavailable");
        return DONE;
    };
    let settings = settings::load(&paths.settings_toml);
    let cache_path = paths.cache_path(false).to_path_buf();
    if !backend::cache_file_existed(&cache_path) {
        // Never signed in on this device: no session to refresh, nothing to diff against.
        return STOP;
    }
    let cache = match Cache::open(&cache_path) {
        Ok(cache) => cache,
        Err(error) => {
            tracing::warn!(%error, "background sync: cache could not be opened");
            return DONE;
        }
    };
    let pending = backend::real(
        cache,
        settings.clone(),
        paths.settings_toml.clone(),
        cache_path,
        paths.signed_out_marker.clone(),
    );
    let (pending, connection, _initial) = match pending {
        Ok(backend) => backend,
        Err(error) => {
            tracing::warn!(%error, "background sync: backend could not be initialized");
            return DONE;
        }
    };
    let outcome = match pending.sync_once(connection) {
        Ok(outcome) => outcome,
        Err(error) => {
            tracing::warn!(%error, "background sync: runtime could not start");
            return DONE;
        }
    };
    let tr = i18n::translator();
    tr.set_locale(i18n::locale_for(settings.language, &tr));
    let mut dispatcher = NotificationDispatcher::default();
    dispatcher.schedule(&tr, &outcome.notifications, settings.notifications_paused);
    dispatcher.alerts(
        &tr,
        &outcome.alerts,
        settings.notifications_paused,
        settings.notify_grade_values,
    );
    tracing::info!(
        notifications = outcome.notifications.len(),
        alerts = outcome.alerts.len(),
        expired = outcome.session_expired,
        inactive = outcome.inactive,
        "background sync finished"
    );
    if outcome.session_expired {
        // One expiry notification, then the job stops until the person signs in again.
        dispatcher.session_expired(&tr);
    }
    if outcome.should_stop_job() {
        STOP
    } else {
        DONE
    }
}
