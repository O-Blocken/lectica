mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use common::{datetime, lesson, snapshot};
use studica_core::{Cache, LessonStatus, ScheduleEvent};

static NEXT_DB: AtomicU64 = AtomicU64::new(0);

struct TestDb {
    path: PathBuf,
}

impl TestDb {
    fn new() -> Self {
        let sequence = NEXT_DB.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lectica-core-test-{}-{sequence}.db",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[test]
fn snapshot_roundtrip_preserves_the_typed_model() {
    let cache = Cache::open_in_memory().unwrap();
    let original = snapshot(
        "2026-12-07",
        "2026-12-08",
        vec![
            lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00"),
            lesson("ma-2", "2026-12-08T10:05:00", "2026-12-08T11:35:00"),
        ],
    );

    cache.save_snapshot(&original).unwrap();
    let loaded = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2026-12-08"))
        .unwrap();

    assert_eq!(loaded, original);
}

#[test]
fn snapshot_presence_tracks_saved_windows_even_when_empty() {
    let cache = Cache::open_in_memory().unwrap();
    let from = common::date("2026-12-07");
    let to = common::date("2026-12-20");
    assert!(!cache.has_snapshot(from, to).unwrap());

    cache
        .save_snapshot(&snapshot("2026-12-07", "2026-12-20", vec![]))
        .unwrap();

    assert!(cache.has_snapshot(from, to).unwrap());
    assert!(
        !cache
            .has_snapshot(from, common::date("2026-12-27"))
            .unwrap()
    );
}

#[test]
fn saving_replaces_only_the_saved_date_window() {
    let cache = Cache::open_in_memory().unwrap();
    let monday = lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00");
    let old_tuesday = lesson("ma-2", "2026-12-08T08:15:00", "2026-12-08T09:45:00");
    cache
        .save_snapshot(&snapshot(
            "2026-12-07",
            "2026-12-08",
            vec![monday.clone(), old_tuesday],
        ))
        .unwrap();

    let new_tuesday = lesson("ma-3", "2026-12-08T10:05:00", "2026-12-08T11:35:00");
    cache
        .save_snapshot(&snapshot(
            "2026-12-08",
            "2026-12-08",
            vec![new_tuesday.clone()],
        ))
        .unwrap();
    let loaded = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2026-12-08"))
        .unwrap();

    assert_eq!(loaded.lessons, vec![monday, new_tuesday]);
}

#[test]
fn migrations_are_idempotent_when_reopening_a_database() {
    let database = TestDb::new();
    let original = snapshot(
        "2026-12-07",
        "2026-12-07",
        vec![lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00")],
    );
    {
        let cache = Cache::open(database.path()).unwrap();
        cache.save_snapshot(&original).unwrap();
    }
    {
        let cache = Cache::open(database.path()).unwrap();
        let loaded = cache
            .load_snapshot(common::date("2026-12-07"), common::date("2026-12-07"))
            .unwrap();
        assert_eq!(loaded, original);
    }
    let cache = Cache::open(database.path()).unwrap();
    assert_eq!(
        cache
            .load_snapshot(common::date("2026-12-07"), common::date("2026-12-07"))
            .unwrap(),
        original
    );
}

#[test]
fn change_log_roundtrip_supports_limits_and_seen_flags() {
    let cache = Cache::open_in_memory().unwrap();
    let mut cancelled = lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00");
    cancelled.status = LessonStatus::Cancelled;
    let first = ScheduleEvent::LessonCancelled {
        lesson: cancelled.clone(),
    };
    let second = ScheduleEvent::NoteUpdated {
        lesson: cancelled,
        from: None,
        to: Some("Read page 10".to_owned()),
    };
    cache
        .append_events(
            std::slice::from_ref(&first),
            datetime("2026-12-07T06:00:00"),
        )
        .unwrap();
    cache
        .append_events(
            std::slice::from_ref(&second),
            datetime("2026-12-07T06:01:00"),
        )
        .unwrap();

    let entries = cache.recent_events(10).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].event, second);
    assert_eq!(entries[1].event, first);
    assert_eq!(entries[0].detected_at, datetime("2026-12-07T06:01:00"));
    assert!(entries.iter().all(|entry| !entry.seen));
    assert!(entries[0].id > entries[1].id);

    cache.mark_seen(&[entries[0].id]).unwrap();
    let entries = cache.recent_events(10).unwrap();
    assert!(entries[0].seen);
    assert!(!entries[1].seen);
    assert_eq!(cache.recent_events(1).unwrap().len(), 1);

    cache
        .append_events(&[], datetime("2026-12-07T06:02:00"))
        .unwrap();
    assert_eq!(cache.recent_events(10).unwrap().len(), 2);
}

#[test]
fn last_successful_sync_can_be_set_read_and_updated() {
    let cache = Cache::open_in_memory().unwrap();
    assert_eq!(cache.last_successful_sync().unwrap(), None);

    let first = datetime("2026-12-07T06:00:00");
    cache.set_last_successful_sync(first).unwrap();
    assert_eq!(cache.last_successful_sync().unwrap(), Some(first));

    let second = datetime("2026-12-07T06:05:00");
    cache.set_last_successful_sync(second).unwrap();
    assert_eq!(cache.last_successful_sync().unwrap(), Some(second));
}

#[test]
fn lessons_outside_the_snapshot_window_are_not_persisted() {
    let cache = Cache::open_in_memory().unwrap();
    let inside = lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00");
    let outside = lesson("ma-2", "2026-12-08T08:15:00", "2026-12-08T09:45:00");
    cache
        .save_snapshot(&snapshot(
            "2026-12-07",
            "2026-12-07",
            vec![inside.clone(), outside],
        ))
        .unwrap();

    let loaded = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2026-12-08"))
        .unwrap();
    assert_eq!(loaded.lessons, vec![inside]);
}
