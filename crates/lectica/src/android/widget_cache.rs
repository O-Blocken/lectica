//! Local inputs for the Android widget, without JNI so they can be tested on desktop.

use std::path::{Path, PathBuf};

use jiff::civil::DateTime;
use studica_core::Cache;
use studica_core::model::{Lesson, ScheduleEvent};

use crate::backend::{self, AppPaths};
use crate::widget::Account;

const CHANGE_LOG_ROWS: usize = 200;

/// The expiry marker sits next to the signed-out marker in the app's files directory.
pub(crate) fn expired_marker(signed_out_marker: &Path) -> PathBuf {
    signed_out_marker.with_file_name("session-expired")
}

pub(crate) fn read_cache(
    paths: &AppPaths,
    demo: bool,
    now: DateTime,
    biometric_lock: bool,
) -> (Account, Vec<Lesson>, Vec<ScheduleEvent>) {
    let none = |account| (account, Vec::new(), Vec::new());
    if biometric_lock {
        return none(Account::Locked);
    }
    if !demo && paths.signed_out_marker.exists() {
        return none(Account::SignedOut);
    }
    if !demo && expired_marker(&paths.signed_out_marker).exists() {
        return none(Account::Expired);
    }
    let cache_path = paths.cache_path(demo);
    if !backend::cache_file_existed(cache_path) {
        return none(Account::NoData);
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
