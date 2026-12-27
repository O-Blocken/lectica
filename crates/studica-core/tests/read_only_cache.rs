//! `Cache::open_read_only`: what a second process beside the running app may do.

use jiff::civil::datetime;
use studica_core::{Cache, CoreError};

#[test]
fn reads_what_the_app_wrote_and_cannot_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.db");
    let first = datetime(2026, 12, 7, 8, 0, 0, 0);
    let second = datetime(2026, 12, 7, 9, 0, 0, 0);

    let app = Cache::open(&path).unwrap();
    app.set_last_successful_sync(first).unwrap();
    let reader = Cache::open_read_only(&path).unwrap();
    assert_eq!(reader.last_successful_sync().unwrap(), Some(first));
    assert!(reader.set_last_successful_sync(second).is_err());
    assert!(reader.purge().is_err());

    // The app keeps writing beside the reader, and the reader follows.
    app.set_last_successful_sync(second).unwrap();
    assert_eq!(reader.last_successful_sync().unwrap(), Some(second));

    // It also works while the app is closed, when SQLite has removed the write-ahead log.
    drop(reader);
    drop(app);
    assert!(!dir.path().join("cache.db-wal").exists());
    let reader = Cache::open_read_only(&path).unwrap();
    assert_eq!(reader.last_successful_sync().unwrap(), Some(second));
}

#[test]
fn never_creates_or_migrates_a_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.db");
    assert!(Cache::open_read_only(&path).is_err());
    assert!(!path.exists());

    drop(Cache::open(&path).unwrap());
    let set_version = |version: i32| {
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(&format!("PRAGMA user_version = {version}"))
            .unwrap();
    };
    set_version(1);
    assert!(matches!(
        Cache::open_read_only(&path),
        Err(CoreError::OutdatedSchemaVersion { found: 1, .. })
    ));
    set_version(9_999);
    assert!(matches!(
        Cache::open_read_only(&path),
        Err(CoreError::UnsupportedSchemaVersion { found: 9_999, .. })
    ));
}
