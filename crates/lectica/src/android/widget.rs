//! The home-screen widget's Rust side. The Kotlin provider (`LecticaWidget`) asks for the
//! widget's content through `LecticaNative.widgetSnapshot` and only lays out what comes back:
//! [`snapshot_json`] reads the local cache, builds the translated [`crate::widget::Model`] and
//! returns it as JSON together with the instant of the next refresh. No token or session secret
//! is involved; the text is what the app shows on screen.
//!
//! The other direction: [`on_backend_event`] tells the provider (`LecticaPlatform.updateWidgets`)
//! to redraw whenever the app's data or session state changes, whether the sync ran in the UI's
//! backend or in the background job. It also keeps the "session expired" marker file the
//! snapshot reads, since the cache itself does not record an expiry.

use std::fs;
use std::path::Path;

use jiff::civil::DateTime;
use jni::objects::JValue;
use jni::{jni_sig, jni_str};
use serde_json::{Value, json};
use studica_core::Cache;

use crate::backend::{self, AppPaths, BackendEvent};
use crate::widget::{self, Account};
use crate::{i18n, settings};

/// The marker the backend leaves while the saved session is expired (an empty file in the app's
/// private files directory).
const EXPIRED_MARKER: &str = "session-expired";

/// How many change-log rows are matched against today's lessons.
const CHANGE_LOG_ROWS: usize = 200;

/// The widget's content as JSON: the fields of [`crate::widget::Model`] plus `next_update_ms`
/// (epoch milliseconds, absent when nothing is due). Never fails: unreadable storage yields the
/// "open the app" prompt.
pub fn snapshot_json() -> String {
    crate::init_logging();
    let paths = AppPaths::discover();
    let demo = backend::demo_requested();
    let settings = paths
        .as_ref()
        .map(|paths| settings::load(&paths.settings_toml))
        .unwrap_or_default();
    let tr = i18n::translator();
    tr.set_locale(i18n::locale_for(settings.language, &tr));
    let now = backend::local_now().ok();
    let (account, lessons, events) = match (&paths, now) {
        (Ok(paths), Some(now)) => read_cache(paths, demo, now),
        _ => (Account::NoData, Vec::new(), Vec::new()),
    };
    let now = now.unwrap_or_default();
    let model = widget::build(
        &tr,
        &widget::Input {
            account,
            lessons: &lessons,
            events: &events,
            now,
        },
    );
    let mut value = serde_json::to_value(&model).unwrap_or_else(|_| json!({}));
    if let (Some(next), Value::Object(map)) = (model.next_update, &mut value)
        && let Some(ms) = epoch_ms(next)
    {
        map.insert("next_update_ms".to_owned(), json!(ms));
    }
    value.to_string()
}

fn read_cache(
    paths: &AppPaths,
    demo: bool,
    now: DateTime,
) -> (
    Account,
    Vec<studica_core::model::Lesson>,
    Vec<studica_core::model::ScheduleEvent>,
) {
    let none = |account| (account, Vec::new(), Vec::new());
    let cache_path = paths.cache_path(demo);
    if !demo && paths.signed_out_marker.exists() {
        return none(Account::SignedOut);
    }
    if !backend::cache_file_existed(cache_path) {
        return none(Account::SignedOut);
    }
    if !demo && expired_marker(&paths.signed_out_marker).exists() {
        return none(Account::Expired);
    }
    let cache = match Cache::open(cache_path) {
        Ok(cache) => cache,
        Err(error) => {
            tracing::warn!(%error, "widget: cache could not be opened");
            return none(Account::NoData);
        }
    };
    let day = now.date();
    let loaded = (|| {
        let synced = cache.last_successful_sync()?.is_some();
        let snapshot = cache.load_snapshot(day, day)?;
        let events = cache.recent_events(CHANGE_LOG_ROWS)?;
        Ok::<_, studica_core::cache::CoreError>((synced, snapshot.lessons, events))
    })();
    match loaded {
        Ok((true, lessons, events)) => (
            Account::Ready,
            lessons,
            events.into_iter().map(|entry| entry.event).collect(),
        ),
        Ok((false, ..)) => none(Account::NoData),
        Err(error) => {
            tracing::warn!(%error, "widget: cache could not be read");
            none(Account::NoData)
        }
    }
}

/// The expiry marker sits next to the signed-out marker, in the app's files directory.
fn expired_marker(signed_out_marker: &Path) -> std::path::PathBuf {
    signed_out_marker.with_file_name(EXPIRED_MARKER)
}

fn epoch_ms(moment: DateTime) -> Option<i64> {
    let zoned = moment.in_tz("Europe/Copenhagen").ok()?;
    Some(zoned.timestamp().as_millisecond())
}

/// Keeps the expiry marker in step with the backend and asks the widget to redraw. Called from
/// the backend's event channel, on whichever thread emits.
pub(crate) fn on_backend_event(event: &BackendEvent) {
    let marker = AppPaths::discover()
        .ok()
        .map(|paths| expired_marker(&paths.signed_out_marker));
    match event {
        BackendEvent::SessionExpired => {
            if let Some(marker) = &marker
                && let Err(error) = fs::write(marker, b"")
            {
                tracing::warn!(kind = ?error.kind(), "widget: expiry marker could not be written");
            }
        }
        BackendEvent::Snapshot(_) | BackendEvent::SignedOut => {
            if let Some(marker) = &marker {
                let _ = fs::remove_file(marker);
            }
        }
        BackendEvent::SettingsApplied(_) => {}
        _ => return,
    }
    request_update();
}

/// Asks the Kotlin side to redraw every widget on the home screen.
pub(crate) fn request_update() {
    let _ = super::with_platform(|env, context, platform| {
        env.call_static_method(
            platform,
            jni_str!("updateWidgets"),
            jni_sig!("(Landroid/content/Context;)V"),
            &[JValue::Object(context)],
        )
        .map(|_| ())
    });
}
