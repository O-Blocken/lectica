mod common;

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use common::{datetime, lesson, snapshot};
use jiff::Span;
use jiff::civil::{Date, DateTime, Time};
use rand::SeedableRng;
use rand::rngs::StdRng;
use studica_core::cache::{
    CHANGELOG_MIN_ROWS, CHANGELOG_RETENTION_DAYS, LOOKUP_MAX_AGE_DAYS, LOOKUP_RETENTION_DAYS,
    SNAPSHOT_RETENTION_FUTURE_DAYS, SNAPSHOT_RETENTION_PAST_DAYS,
};
use studica_core::{
    Cache, CalendarEvent, CalendarEventId, CoreError, EvaluationForm, Exam, ExamActivity,
    ExamActivityKind, ExamId, ExamType, LessonStatus, Poller, Priority, PruneReport, ScheduleEvent,
    ScheduleSnapshot, ScheduleSource, SourceError, TimeRange, lookup_is_fresh,
};
use tokio::sync::mpsc;

static NEXT_DB: AtomicU64 = AtomicU64::new(0);

struct TestDb {
    path: PathBuf,
}

impl TestDb {
    fn new() -> Self {
        Self::with_suffix("")
    }

    fn with_suffix(suffix: &str) -> Self {
        let sequence = NEXT_DB.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lectica-core-test-{}-{sequence}{suffix}.db",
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
        // WAL mode leaves two sidecar files behind when a test drops its last connection early.
        for suffix in ["-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", self.path.display()));
        }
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
fn holds_snapshot_matches_only_the_content_last_saved_for_the_window() {
    let cache = Cache::open_in_memory().unwrap();
    let original = snapshot(
        "2026-12-07",
        "2026-12-13",
        vec![lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00")],
    );
    assert!(
        !cache.holds_snapshot(&original).unwrap(),
        "nothing saved yet"
    );

    cache.save_snapshot(&original).unwrap();
    assert!(cache.holds_snapshot(&original).unwrap());

    let mut moved = original.clone();
    moved.lessons[0].rooms = vec!["B204".to_owned()];
    assert!(!cache.holds_snapshot(&moved).unwrap(), "changed content");
    let mut homework = original.clone();
    homework.lessons[0].has_homework = true;
    assert!(!cache.holds_snapshot(&homework).unwrap(), "homework marker");
    let mut wider = original.clone();
    wider.to = common::date("2026-12-14");
    assert!(!cache.holds_snapshot(&wider).unwrap(), "another window");
}

#[test]
fn any_write_that_can_change_cached_lessons_invalidates_the_digest() {
    let from = "2026-12-07";
    let to = "2026-12-13";
    let scheduled = snapshot(
        from,
        to,
        vec![lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00")],
    );

    // Another window saved afterwards may remove a same-ID lesson from this one.
    let cache = Cache::open_in_memory().unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    cache
        .save_snapshot(&snapshot(
            "2026-12-14",
            "2026-12-20",
            vec![lesson("ma-1", "2026-12-14T08:15:00", "2026-12-14T09:45:00")],
        ))
        .unwrap();
    assert!(
        !cache.holds_snapshot(&scheduled).unwrap(),
        "rescheduled elsewhere"
    );

    // Retention may delete rows.
    let cache = Cache::open_in_memory().unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    cache.prune(datetime("2026-12-09T12:00:00")).unwrap();
    assert!(!cache.holds_snapshot(&scheduled).unwrap(), "after prune");

    // Clearing the Microsoft work resets homework markers on cached lessons.
    let cache = Cache::open_in_memory().unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    cache.clear_work().unwrap();
    assert!(
        !cache.holds_snapshot(&scheduled).unwrap(),
        "after clear_work"
    );

    // A purge empties everything.
    let cache = Cache::open_in_memory().unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    cache.purge().unwrap();
    assert!(!cache.holds_snapshot(&scheduled).unwrap(), "after purge");
}

#[test]
fn a_digest_row_from_an_older_build_is_ignored_and_swept_by_the_next_write() {
    let db = TestDb::new();
    let scheduled = snapshot(
        "2026-12-07",
        "2026-12-13",
        vec![lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00")],
    );
    let cache = Cache::open(db.path()).unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    assert!(cache.holds_snapshot(&scheduled).unwrap());

    // Rewrite the versioned row under the bare key an older build wrote, keeping its value.
    let versioned = "snapshot_digest:v1:2026-12-07:2026-12-13";
    {
        let connection = rusqlite::Connection::open(db.path()).unwrap();
        let value: String = connection
            .query_row(
                "SELECT value FROM sync_metadata WHERE key = ?1",
                [versioned],
                |row| row.get(0),
            )
            .unwrap();
        connection
            .execute("DELETE FROM sync_metadata WHERE key = ?1", [versioned])
            .unwrap();
        connection
            .execute(
                "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)",
                rusqlite::params!["snapshot_digest:2026-12-07:2026-12-13", value],
            )
            .unwrap();
    }

    assert!(
        !cache.holds_snapshot(&scheduled).unwrap(),
        "an unversioned digest is not trusted"
    );

    // The next write that drops digests cleans the old row out with the current ones.
    cache.clear_work().unwrap();
    let connection = rusqlite::Connection::open(db.path()).unwrap();
    let left: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sync_metadata WHERE key GLOB 'snapshot_digest*'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn metadata_sweeps_match_the_prefix_literally_instead_of_through_like_wildcards() {
    let db = TestDb::new();
    let cache = Cache::open(db.path()).unwrap();
    cache
        .save_snapshot(&snapshot(
            "2026-12-07",
            "2026-12-13",
            vec![lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00")],
        ))
        .unwrap();
    {
        // `_` is LIKE's single-character wildcard, so `LIKE 'snapshot_digest:%'` and
        // `LIKE 'snapshot_window:%'` would match these keys too and sweep rows that are not ours.
        let connection = rusqlite::Connection::open(db.path()).unwrap();
        for key in [
            "snapshotXdigest:v1:2026-12-07:2026-12-13",
            "snapshotXwindow:2020-01-01:2020-01-02",
        ] {
            connection
                .execute(
                    "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)",
                    rusqlite::params![key, "foreign"],
                )
                .unwrap();
        }
    }

    // A save drops every digest; pruning drops saved-window markers outside retention.
    cache
        .save_snapshot(&snapshot("2026-12-14", "2026-12-20", vec![]))
        .unwrap();
    cache.prune(datetime("2026-12-15T06:00:00")).unwrap();

    let connection = rusqlite::Connection::open(db.path()).unwrap();
    let kept: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sync_metadata WHERE value = 'foreign'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 2, "keys that only resemble ours are not swept");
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
fn purge_removes_schedule_history_lookups_and_sync_metadata() {
    let cache = Cache::open_in_memory().unwrap();
    let day = common::date("2026-12-07");
    let stored = lesson(
        "private-lesson",
        "2026-12-07T08:15:00",
        "2026-12-07T09:45:00",
    );
    cache
        .save_snapshot(&ScheduleSnapshot {
            from: day,
            to: day,
            lessons: vec![stored.clone()],
            calendar_events: Vec::new(),
            exams: Vec::new(),
        })
        .unwrap();
    cache
        .append_events(
            &[ScheduleEvent::LessonCancelled { lesson: stored }],
            datetime("2026-12-07T06:00:00"),
        )
        .unwrap();
    cache
        .set_last_successful_sync(datetime("2026-12-07T06:00:00"))
        .unwrap();
    cache
        .run_daily_maintenance(datetime("2026-12-07T06:00:00"))
        .unwrap();
    cache
        .store_employees(
            &[("employee".to_owned(), "ABC".to_owned())],
            datetime("2026-12-07T06:00:00"),
        )
        .unwrap();
    cache
        .store_rooms(
            &[("room".to_owned(), "214".to_owned())],
            datetime("2026-12-07T06:00:00"),
        )
        .unwrap();
    cache
        .store_school_hours(
            &[("hour".to_owned(), time(8, 15), time(9, 45))],
            datetime("2026-12-07T06:00:00"),
        )
        .unwrap();

    cache.purge().unwrap();

    assert!(cache.load_snapshot(day, day).unwrap().lessons.is_empty());
    assert!(!cache.has_snapshot(day, day).unwrap());
    assert!(cache.recent_events(10).unwrap().is_empty());
    assert_eq!(cache.last_successful_sync().unwrap(), None);
    assert_eq!(cache.last_prune().unwrap(), None);
    assert_eq!(cache.rooms_fetched_at().unwrap(), None);
    assert!(
        cache
            .load_employees(&[], datetime("2026-12-07T06:00:00"))
            .unwrap()
            .is_empty()
    );
    assert!(
        cache
            .load_rooms(&[], datetime("2026-12-07T06:00:00"))
            .unwrap()
            .is_empty()
    );
    assert!(
        cache
            .load_school_hours(&[], datetime("2026-12-07T06:00:00"))
            .unwrap()
            .is_empty()
    );
}

#[cfg(unix)]
#[test]
fn file_cache_is_current_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let database = TestDb::new();
    let _cache = Cache::open(database.path()).unwrap();
    assert_eq!(
        fs::metadata(database.path()).unwrap().permissions().mode() & 0o777,
        0o600
    );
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

fn shift_date(date: Date, days: i64) -> Date {
    date.saturating_add(Span::new().days(days))
}

fn shift_datetime(value: DateTime, days: i64) -> DateTime {
    value.saturating_add(Span::new().days(days))
}

fn midnight(date: Date) -> DateTime {
    date.at(0, 0, 0, 0)
}

#[expect(
    clippy::unwrap_used,
    reason = "the helper only builds fixed valid clock times"
)]
fn time(hour: i8, minute: i8) -> Time {
    Time::new(hour, minute, 0, 0).unwrap()
}

fn note_event(id: &str, note: &str) -> ScheduleEvent {
    ScheduleEvent::NoteUpdated {
        lesson: lesson(id, "2027-01-04T08:15:00", "2027-01-04T09:45:00"),
        from: None,
        to: Some(note.to_owned()),
    }
}

fn cancelled_event(id: &str) -> ScheduleEvent {
    let mut cancelled = lesson(id, "2027-01-04T08:15:00", "2027-01-04T09:45:00");
    cancelled.status = LessonStatus::Cancelled;
    ScheduleEvent::LessonCancelled { lesson: cancelled }
}

/// One single-day snapshot so every lesson also writes (and later loses) a window marker.
fn day_snapshot(day: Date, id: &str) -> ScheduleSnapshot {
    snapshot(
        &day.to_string(),
        &day.to_string(),
        vec![lesson(
            id,
            &format!("{day}T08:15:00"),
            &format!("{day}T09:45:00"),
        )],
    )
}

#[test]
fn prune_keeps_the_lesson_window_edges_and_removes_everything_outside_them() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2027-01-04T12:00:00");
    let today = now.date();
    let kept = [
        shift_date(today, -SNAPSHOT_RETENTION_PAST_DAYS),
        today,
        shift_date(today, SNAPSHOT_RETENTION_FUTURE_DAYS),
    ];
    let dropped = [
        shift_date(today, -SNAPSHOT_RETENTION_PAST_DAYS - 1),
        shift_date(today, SNAPSHOT_RETENTION_FUTURE_DAYS + 1),
    ];
    for day in kept.iter().chain(dropped.iter()) {
        cache
            .save_snapshot(&day_snapshot(*day, &format!("lesson-{day}")))
            .unwrap();
    }

    let report = cache.prune(now).unwrap();
    assert_eq!(
        report.lessons,
        dropped.len(),
        "only the two out-of-window days go"
    );
    assert_eq!(report.snapshot_windows, dropped.len());
    assert_eq!(report.events, 0);
    assert_eq!(report.lookups, 0);

    let loaded = cache.load_snapshot(dropped[0], kept[2]).unwrap();
    let ids = loaded
        .lessons
        .iter()
        .map(|lesson| lesson.id.0.as_str())
        .collect::<Vec<_>>();
    for day in &kept {
        let id = format!("lesson-{day}");
        assert!(
            ids.contains(&id.as_str()),
            "day {day} is inside the window and must survive"
        );
    }
    for day in &dropped {
        let id = format!("lesson-{day}");
        assert!(
            !ids.contains(&id.as_str()),
            "day {day} is outside the window and must be gone"
        );
    }

    // A pruned window is a fresh baseline again; a kept one still reports itself as saved.
    assert!(!cache.has_snapshot(dropped[0], dropped[0]).unwrap());
    assert!(cache.has_snapshot(kept[0], kept[0]).unwrap());

    // Idempotent: the same `now` removes nothing the second time.
    assert_eq!(cache.prune(now).unwrap(), PruneReport::default());
}

#[test]
fn prune_keeps_the_change_log_age_edge_and_the_newest_rows() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2027-01-04T12:00:00");
    let cutoff = shift_date(now.date(), -CHANGELOG_RETENTION_DAYS);
    let older = shift_date(cutoff, -1);

    // Written first, so this row is the oldest by id *and* exactly on the age edge.
    cache
        .append_events(&[note_event("edge", "edge")], midnight(cutoff))
        .unwrap();
    let edge_id = cache.recent_events(1).unwrap()[0].id;

    let extra = usize::try_from(CHANGELOG_MIN_ROWS).unwrap() + 11;
    let batch = (0..extra)
        .map(|index| note_event(&format!("old-{index}"), "old"))
        .collect::<Vec<_>>();
    cache.append_events(&batch, midnight(older)).unwrap();

    let report = cache.prune(now).unwrap();
    assert_eq!(report.events, 11, "the cap keeps 500 of the 511 older rows");
    let remaining = cache.recent_events(1_000).unwrap();
    assert_eq!(
        remaining.len(),
        usize::try_from(CHANGELOG_MIN_ROWS).unwrap() + 1
    );
    assert!(
        remaining.iter().any(|entry| entry.id == edge_id),
        "the row detected exactly on the cutoff must survive"
    );

    assert_eq!(cache.prune(now).unwrap().events, 0);
}

#[test]
fn prune_keeps_unseen_high_priority_changes_inside_the_window() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2027-01-04T12:00:00");
    let cutoff = shift_date(now.date(), -CHANGELOG_RETENTION_DAYS);
    let inside = shift_date(cutoff, 3);

    // Both written before the out-of-window rows, so they are older by id and would lose against
    // the newest-rows cap; only the age window protects them.
    cache
        .append_events(&[cancelled_event("inside")], midnight(inside))
        .unwrap();
    let high_id = cache.recent_events(1).unwrap()[0].id;
    cache
        .append_events(&[note_event("inside-low", "note")], midnight(inside))
        .unwrap();
    let low_id = cache.recent_events(1).unwrap()[0].id;

    let older = shift_date(cutoff, -5);
    let batch = (0..CHANGELOG_MIN_ROWS + 50)
        .map(|index| note_event(&format!("old-{index}"), "old"))
        .collect::<Vec<_>>();
    cache.append_events(&batch, midnight(older)).unwrap();

    let report = cache.prune(now).unwrap();
    assert_eq!(report.events, 50);

    let remaining = cache.recent_events(1_000).unwrap();
    let high = remaining
        .iter()
        .find(|entry| entry.id == high_id)
        .expect("an unseen high-priority change inside the window must survive");
    assert_eq!(high.event.priority(), Priority::High);
    assert!(!high.seen);
    assert_eq!(high.detected_at, midnight(inside));
    assert!(
        remaining.iter().any(|entry| entry.id == low_id),
        "low-priority rows inside the window survive too"
    );
}

#[test]
fn a_file_cache_is_stored_in_wal_mode() {
    let database = TestDb::new();
    let _cache = Cache::open(database.path()).unwrap();
    // The journal mode is a property of the file, so a second connection sees what `Cache::open`
    // configured. WAL lets the background poller write while the UI or the lookup cache reads.
    let connection = rusqlite::Connection::open(database.path()).unwrap();
    let journal: String = connection
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
}

#[test]
fn daily_maintenance_runs_at_most_once_per_calendar_day() {
    let cache = Cache::open_in_memory().unwrap();
    let morning = datetime("2027-01-04T06:00:00");
    assert_eq!(cache.last_prune().unwrap(), None);
    assert!(cache.prune_due(morning).unwrap());

    let first = cache
        .run_daily_maintenance(morning)
        .unwrap()
        .expect("the first run of the day happens");
    assert!(first.is_empty());
    assert_eq!(cache.last_prune().unwrap(), Some(morning));

    let evening = datetime("2027-01-04T23:59:00");
    assert!(!cache.prune_due(evening).unwrap());
    assert_eq!(cache.run_daily_maintenance(evening).unwrap(), None);
    assert_eq!(cache.last_prune().unwrap(), Some(morning));

    let next_day = datetime("2027-01-05T00:01:00");
    assert!(cache.prune_due(next_day).unwrap());
    assert!(cache.run_daily_maintenance(next_day).unwrap().is_some());
    assert_eq!(cache.last_prune().unwrap(), Some(next_day));
}

#[test]
fn lookups_survive_a_reopen_and_expire_on_the_ttl_edge() {
    let database = TestDb::new();
    let now = datetime("2027-01-04T06:00:00");
    let employee = ("employee-1".to_owned(), "ABC".to_owned());
    let room = ("room-1".to_owned(), "214".to_owned());
    let hour = ("hour-1".to_owned(), time(8, 15), time(9, 45));
    {
        let cache = Cache::open(database.path()).unwrap();
        cache
            .store_employees(std::slice::from_ref(&employee), now)
            .unwrap();
        cache.store_rooms(std::slice::from_ref(&room), now).unwrap();
        cache
            .store_school_hours(std::slice::from_ref(&hour), now)
            .unwrap();
        assert_eq!(cache.rooms_fetched_at().unwrap(), Some(now));
    }

    let cache = Cache::open(database.path()).unwrap();
    assert_eq!(
        cache.load_employees(&[], now).unwrap().get("employee-1"),
        Some(&"ABC".to_owned())
    );
    assert_eq!(
        cache
            .load_rooms(&["room-1".to_owned()], now)
            .unwrap()
            .get("room-1"),
        Some(&"214".to_owned())
    );
    assert_eq!(
        cache.load_school_hours(&[], now).unwrap().get("hour-1"),
        Some(&(time(8, 15), time(9, 45)))
    );
    assert!(
        cache
            .load_rooms(&["room-2".to_owned()], now)
            .unwrap()
            .is_empty(),
        "the ids filter only returns what was asked for"
    );
    assert_eq!(cache.rooms_fetched_at().unwrap(), Some(now));

    // Exactly the TTL old is still fresh; one day more is not.
    let edge = shift_datetime(now, LOOKUP_MAX_AGE_DAYS);
    assert!(lookup_is_fresh(now, edge));
    assert!(!cache.load_employees(&[], edge).unwrap().is_empty());
    let stale = shift_datetime(now, LOOKUP_MAX_AGE_DAYS + 1);
    assert!(!lookup_is_fresh(now, stale));
    assert!(cache.load_employees(&[], stale).unwrap().is_empty());
    assert!(cache.load_rooms(&[], stale).unwrap().is_empty());
    assert!(cache.load_school_hours(&[], stale).unwrap().is_empty());
}

#[test]
fn prune_drops_lookups_that_have_not_been_refreshed_for_a_quarter() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2027-01-04T06:00:00");
    let stale_at = shift_datetime(now, -LOOKUP_RETENTION_DAYS - 1);
    cache
        .store_employees(&[("kept".to_owned(), "ABC".to_owned())], now)
        .unwrap();
    cache
        .store_school_hours(&[("kept-hour".to_owned(), time(8, 15), time(9, 45))], now)
        .unwrap();
    cache
        .store_employees(&[("old".to_owned(), "XYZ".to_owned())], stale_at)
        .unwrap();
    cache
        .store_school_hours(
            &[("old-hour".to_owned(), time(10, 0), time(11, 0))],
            stale_at,
        )
        .unwrap();

    let report = cache.prune(now).unwrap();
    assert_eq!(report.lookups, 2, "the two quarter-old lookups go");
    assert!(!report.is_empty());
    assert_eq!(cache.prune(now).unwrap().lookups, 0);
    assert!(
        cache.load_employees(&[], now).unwrap().contains_key("kept"),
        "refreshed lookups stay"
    );
}

#[test]
fn employee_and_school_hour_lookups_honour_the_ids_filter() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2027-01-04T06:00:00");
    cache
        .store_employees(
            &[
                ("a".to_owned(), "AAA".to_owned()),
                ("b".to_owned(), "BBB".to_owned()),
            ],
            now,
        )
        .unwrap();
    cache
        .store_school_hours(
            &[
                ("h1".to_owned(), time(8, 15), time(9, 45)),
                ("h2".to_owned(), time(10, 0), time(11, 30)),
            ],
            now,
        )
        .unwrap();
    let employees = cache.load_employees(&["a".to_owned()], now).unwrap();
    assert_eq!(employees.keys().collect::<Vec<_>>(), vec!["a"]);
    let hours = cache.load_school_hours(&["h2".to_owned()], now).unwrap();
    assert_eq!(hours.keys().collect::<Vec<_>>(), vec!["h2"]);
}

#[test]
fn a_lookup_row_with_an_unparseable_timestamp_counts_as_stale() {
    let database = TestDb::new();
    let now = datetime("2027-01-04T06:00:00");
    let cache = Cache::open(database.path()).unwrap();
    cache
        .store_employees(&[("good".to_owned(), "ABC".to_owned())], now)
        .unwrap();
    // Text sorts after any ISO date, so only the parse check can reject it.
    rusqlite::Connection::open(database.path())
        .unwrap()
        .execute(
            "INSERT INTO lookup_employees (id, display_name, fetched_at) VALUES (?1, ?2, ?3)",
            rusqlite::params!["corrupt", "XYZ", "not-a-date"],
        )
        .unwrap();
    let employees = cache.load_employees(&[], now).unwrap();
    assert_eq!(employees.keys().collect::<Vec<_>>(), vec!["good"]);
}

#[test]
fn an_inverted_window_is_rejected() {
    let cache = Cache::open_in_memory().unwrap();
    let inverted = snapshot("2026-12-13", "2026-12-07", vec![]);
    assert!(matches!(
        cache.save_snapshot(&inverted),
        Err(CoreError::InvalidWindow { .. })
    ));
    assert!(matches!(
        cache.load_snapshot(inverted.from, inverted.to),
        Err(CoreError::InvalidWindow { .. })
    ));
}

#[test]
fn appended_events_persist_their_priority() {
    let database = TestDb::new();
    let cache = Cache::open(database.path()).unwrap();
    let now = datetime("2027-01-04T06:00:00");
    cache
        .append_events(&[cancelled_event("high"), note_event("low", "note")], now)
        .unwrap();
    let connection = rusqlite::Connection::open(database.path()).unwrap();
    let mut statement = connection
        .prepare("SELECT priority FROM change_events ORDER BY id")
        .unwrap();
    let priorities: Vec<i64> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(priorities, vec![1, 0]);
}

#[test]
fn compact_returns_freed_pages_to_the_filesystem() {
    let database = TestDb::new();
    let cache = Cache::open(database.path()).unwrap();
    let now = datetime("2027-01-04T06:00:00");
    let stale_at = shift_datetime(now, -LOOKUP_RETENTION_DAYS - 1);
    let rows: Vec<(String, String)> = (0..2_000)
        .map(|index| (format!("employee-{index}"), "x".repeat(500)))
        .collect();
    cache.store_employees(&rows, stale_at).unwrap();
    assert_eq!(cache.prune(now).unwrap().lookups, rows.len());

    let freelist = || -> i64 {
        rusqlite::Connection::open(database.path())
            .unwrap()
            .query_row("PRAGMA freelist_count", [], |row| row.get(0))
            .unwrap()
    };
    let before = freelist();
    assert!(before > 0, "the prune left free pages behind");
    cache.compact().unwrap();
    assert!(freelist() < before);
}

#[test]
fn a_version_one_database_upgrades_in_place_without_losing_data() {
    let database = TestDb::new();
    let now = datetime("2027-01-04T06:00:00");
    let stored = lesson("ma-1", "2027-01-04T08:15:00", "2027-01-04T09:45:00");
    let event = ScheduleEvent::LessonCancelled {
        lesson: stored.clone(),
    };
    {
        let connection = rusqlite::Connection::open(database.path()).unwrap();
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        connection
            .execute(
                "INSERT INTO lessons (lesson_id, lesson_date, payload) VALUES (?1, ?2, ?3)",
                rusqlite::params![
                    "ma-1",
                    "2027-01-04",
                    serde_json::to_string(&stored).unwrap()
                ],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO change_events (detected_at, event_json) VALUES (?1, ?2)",
                rusqlite::params![now.to_string(), serde_json::to_string(&event).unwrap()],
            )
            .unwrap();
    }

    let cache = Cache::open(database.path()).unwrap();
    let day = common::date("2027-01-04");
    assert_eq!(cache.load_snapshot(day, day).unwrap().lessons, vec![stored]);
    assert_eq!(cache.recent_events(10).unwrap().len(), 1);
    // A snapshot written before window markers existed still counts as a baseline.
    assert!(cache.has_snapshot(day, day).unwrap());

    let connection = rusqlite::Connection::open(database.path()).unwrap();
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 7, "the migrations bump the tracked schema version");
    let (priority, seen): (i64, i64) = connection
        .query_row("SELECT priority, seen FROM change_events", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(
        (priority, seen),
        (1, 0),
        "an existing cancellation is backfilled as high priority and stays unseen"
    );
    for table in [
        "lookup_employees",
        "lookup_rooms",
        "lookup_school_hours",
        "calendar_events",
        "exams",
        "assignments",
        "homeworks",
        "absence_summary",
        "grades",
    ] {
        let count: i64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "{table} exists and is empty after the upgrade");
    }
}

/// A source that returns an empty snapshot for whatever window it is given.
struct EmptySource;

impl ScheduleSource for EmptySource {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        let snapshot = ScheduleSnapshot {
            from,
            to,
            lessons: Vec::new(),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };
        async move { Ok(snapshot) }
    }
}

#[tokio::test]
async fn the_poller_runs_retention_at_most_once_per_calendar_day() {
    let (messages, _receiver) = mpsc::channel(4);
    let mut poller = Poller::new(EmptySource, Cache::open_in_memory().unwrap(), messages);
    let mut rng = StdRng::seed_from_u64(23);

    let morning = datetime("2027-01-04T06:00:00");
    poller.sync(morning, &mut rng).await.unwrap();
    assert_eq!(poller.cache().last_prune().unwrap(), Some(morning));

    let evening = datetime("2027-01-04T18:00:00");
    poller.sync(evening, &mut rng).await.unwrap();
    assert_eq!(
        poller.cache().last_prune().unwrap(),
        Some(morning),
        "a second successful sync on the same day does not prune again"
    );

    let tomorrow = datetime("2027-01-05T00:05:00");
    poller.sync(tomorrow, &mut rng).await.unwrap();
    assert_eq!(poller.cache().last_prune().unwrap(), Some(tomorrow));
}

#[test]
fn covered_ranges_merges_window_markers_and_legacy_lesson_dates() {
    let cache = Cache::open_in_memory().unwrap();
    // Two saved windows with unfetched days between them; empty weeks still count as covered.
    cache
        .save_snapshot(&snapshot("2026-03-02", "2026-03-15", vec![]))
        .unwrap();
    cache
        .save_snapshot(&snapshot("2026-03-20", "2026-03-22", vec![]))
        .unwrap();

    let from = common::date("2026-03-09");
    let to = common::date("2026-03-22");
    assert_eq!(
        cache.covered_ranges(from, to).unwrap(),
        vec![
            (common::date("2026-03-09"), common::date("2026-03-15")),
            (common::date("2026-03-20"), common::date("2026-03-22")),
        ],
        "windows clamp to the query and stay separate across gaps"
    );
    assert!(
        cache
            .covered_ranges(common::date("2026-03-16"), common::date("2026-03-19"))
            .unwrap()
            .is_empty(),
        "days nobody fetched are not covered"
    );

    // A cache written before window markers has only lesson rows to show for its coverage.
    let db = TestDb::new();
    {
        let connection = rusqlite::Connection::open(db.path()).unwrap();
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        connection
            .execute_batch(include_str!("../migrations/0002_bounded_storage.sql"))
            .unwrap();
        connection.execute_batch("PRAGMA user_version = 2").unwrap();
        for (id, start, end) in [
            ("legacy-1", "2026-03-17T08:15:00", "2026-03-17T09:45:00"),
            ("legacy-2", "2026-03-18T08:15:00", "2026-03-18T09:45:00"),
        ] {
            let payload = serde_json::to_string(&lesson(id, start, end)).unwrap();
            connection
                .execute(
                    "INSERT INTO lessons (lesson_id, lesson_date, payload) VALUES (?1, ?2, ?3)",
                    rusqlite::params![id, &start[..10], payload],
                )
                .unwrap();
        }
    }
    let cache = Cache::open(db.path()).unwrap();
    assert_eq!(
        cache
            .covered_ranges(common::date("2026-03-09"), common::date("2026-03-22"))
            .unwrap(),
        vec![(common::date("2026-03-17"), common::date("2026-03-18"))],
        "adjacent legacy lesson dates merge into one covered range"
    );
}

#[test]
fn concurrent_open_migrates_an_old_database_exactly_once() {
    let db = TestDb::new();
    {
        let connection = rusqlite::Connection::open(db.path()).unwrap();
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
    }

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let path = db.path().to_path_buf();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                Cache::open(&path)
            })
        })
        .collect();
    for handle in handles {
        handle
            .join()
            .expect("migration thread finishes")
            .expect("every concurrent connection migrates without a duplicate-column failure");
    }
    let cache = Cache::open(db.path()).unwrap();
    cache
        .save_snapshot(&snapshot("2026-12-07", "2026-12-13", vec![]))
        .unwrap();
    assert!(
        cache
            .has_snapshot(common::date("2026-12-07"), common::date("2026-12-13"))
            .unwrap()
    );
}

fn calendar_event(id: &str, start: &str, end: &str) -> CalendarEvent {
    CalendarEvent {
        id: CalendarEventId(id.to_owned()),
        title: "Projektuge".to_owned(),
        start_date: common::date(start),
        end_date: common::date(end),
    }
}

fn exam_with_slots(id: &str, slots: &[(&str, &str)]) -> Exam {
    Exam {
        id: ExamId(id.to_owned()),
        subject: "Matematik A".to_owned(),
        exam_type: ExamType::Exam,
        evaluation_form: EvaluationForm::Written,
        examination_rooms: vec!["214".to_owned()],
        preparation_rooms: vec!["112".to_owned()],
        activities: slots
            .iter()
            .map(|(start, end)| ExamActivity {
                kind: ExamActivityKind::Exam,
                time: TimeRange::new(datetime(start), datetime(end)),
            })
            .collect(),
    }
}

#[test]
fn calendar_events_and_exams_roundtrip_and_replace_by_overlapping_window() {
    let cache = Cache::open_in_memory().unwrap();
    let mut wide = snapshot("2026-12-07", "2026-12-20", vec![]);
    wide.calendar_events = vec![
        calendar_event("cal-spans-in", "2026-12-01", "2026-12-10"),
        calendar_event("cal-inside", "2026-12-15", "2026-12-16"),
    ];
    wide.exams = vec![
        exam_with_slots(
            "exam-dec",
            &[
                ("2026-12-08T08:15:00", "2026-12-08T09:45:00"),
                ("2026-12-14T10:05:00", "2026-12-14T11:35:00"),
            ],
        ),
        exam_with_slots(
            "exam-jan",
            &[("2027-01-05T08:15:00", "2027-01-05T09:45:00")],
        ),
    ];
    cache.save_snapshot(&wide).unwrap();

    let loaded = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2026-12-20"))
        .unwrap();
    assert_eq!(loaded.calendar_events, wide.calendar_events);
    assert_eq!(
        loaded
            .exams
            .iter()
            .map(|exam| exam.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["exam-dec"],
        "only the exam scheduled inside the window is returned"
    );

    // An edge window still sees the rows that merely overlap it.
    let edge = cache
        .load_snapshot(common::date("2026-12-08"), common::date("2026-12-09"))
        .unwrap();
    assert_eq!(
        edge.calendar_events
            .iter()
            .map(|event| event.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["cal-spans-in"]
    );
    assert_eq!(
        edge.exams
            .iter()
            .map(|exam| exam.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["exam-dec"]
    );

    // Saving an overlapping window replaces exactly the rows that overlap it.
    let mut narrow = snapshot("2026-12-14", "2026-12-20", vec![]);
    narrow.calendar_events = vec![calendar_event("cal-inside", "2026-12-15", "2026-12-17")];
    narrow.exams = vec![exam_with_slots(
        "exam-dec",
        &[("2026-12-14T10:05:00", "2026-12-14T11:35:00")],
    )];
    cache.save_snapshot(&narrow).unwrap();

    let after = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2026-12-20"))
        .unwrap();
    assert_eq!(
        after
            .calendar_events
            .iter()
            .map(|event| (event.id.0.as_str(), event.end_date))
            .collect::<Vec<_>>(),
        vec![
            ("cal-spans-in", common::date("2026-12-10")),
            ("cal-inside", common::date("2026-12-17")),
        ]
    );
    assert_eq!(
        after.exams.len(),
        1,
        "the exam was replaced, not duplicated"
    );
    assert_eq!(after.exams[0].id.0, "exam-dec");
    assert_eq!(after.exams[0].activities.len(), 1);

    // The exam outside the narrow window survived its save.
    let january = cache
        .load_snapshot(common::date("2027-01-04"), common::date("2027-01-10"))
        .unwrap();
    assert_eq!(january.exams.len(), 1);
    assert_eq!(january.exams[0].id.0, "exam-jan");
}

#[test]
fn rescheduled_lessons_leave_no_stale_twin_and_keep_same_window_duplicates() {
    let cache = Cache::open_in_memory().unwrap();
    let stays = lesson("stays", "2026-12-08T08:15:00", "2026-12-08T09:45:00");
    let moving = lesson("moving", "2026-12-09T08:15:00", "2026-12-09T09:45:00");
    cache
        .save_snapshot(&snapshot(
            "2026-12-07",
            "2026-12-13",
            vec![stays.clone(), moving],
        ))
        .unwrap();

    let moved = lesson("moving", "2026-12-15T10:05:00", "2026-12-15T11:35:00");
    let mut duplicate = moved.clone();
    duplicate.subject = "Duplicate API row".to_owned();
    cache
        .save_snapshot(&snapshot(
            "2026-12-14",
            "2026-12-20",
            vec![moved, duplicate],
        ))
        .unwrap();

    let old_window = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2026-12-13"))
        .unwrap();
    assert_eq!(old_window.lessons, vec![stays]);
    assert_eq!(
        cache
            .load_snapshot(common::date("2026-12-14"), common::date("2026-12-20"))
            .unwrap()
            .lessons
            .len(),
        2,
        "same-window duplicate IDs remain distinct deterministic-diff inputs"
    );
}

#[test]
fn rescheduled_calendar_events_and_exams_replace_rows_in_disjoint_windows() {
    let cache = Cache::open_in_memory().unwrap();
    let mut before = snapshot("2026-12-07", "2026-12-13", vec![]);
    let unchanged_event = calendar_event("cal-stays", "2026-12-08", "2026-12-08");
    let unchanged_exam = exam_with_slots(
        "exam-stays",
        &[("2026-12-08T08:15:00", "2026-12-08T09:45:00")],
    );
    before.calendar_events = vec![
        unchanged_event.clone(),
        calendar_event("cal-moves", "2026-12-09", "2026-12-10"),
    ];
    before.exams = vec![
        unchanged_exam.clone(),
        exam_with_slots(
            "exam-moves",
            &[("2026-12-09T08:15:00", "2026-12-09T09:45:00")],
        ),
    ];
    cache.save_snapshot(&before).unwrap();

    let mut after = snapshot("2026-12-14", "2026-12-20", vec![]);
    after.calendar_events = vec![calendar_event("cal-moves", "2026-12-15", "2026-12-16")];
    after.exams = vec![exam_with_slots(
        "exam-moves",
        &[("2026-12-15T08:15:00", "2026-12-15T09:45:00")],
    )];
    cache.save_snapshot(&after).unwrap();

    let old_window = cache.load_snapshot(before.from, before.to).unwrap();
    assert_eq!(old_window.calendar_events, vec![unchanged_event]);
    assert_eq!(old_window.exams, vec![unchanged_exam]);
    assert_eq!(cache.load_snapshot(after.from, after.to).unwrap(), after);
}

#[test]
fn repeated_saves_do_not_multiply_items_outside_the_snapshot_window() {
    let cache = Cache::open_in_memory().unwrap();
    let mut current = snapshot("2026-12-07", "2026-12-20", vec![]);
    current.calendar_events = vec![calendar_event("cal-jan", "2027-01-05", "2027-01-06")];
    current.exams = vec![exam_with_slots(
        "exam-jan",
        &[("2027-01-05T08:15:00", "2027-01-05T09:45:00")],
    )];
    cache.save_snapshot(&current).unwrap();
    cache.save_snapshot(&current).unwrap();

    let wide = cache
        .load_snapshot(common::date("2026-12-07"), common::date("2027-01-10"))
        .unwrap();
    assert_eq!(wide.calendar_events, current.calendar_events);
    assert_eq!(wide.exams, current.exams);
}

#[test]
fn scheduled_snapshot_keeps_distant_exams_after_browsing_and_maintenance() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2026-12-07T12:00:00");
    let mut scheduled = snapshot("2026-12-07", "2026-12-20", vec![]);
    let future_exam = exam_with_slots(
        "exam-spring",
        &[("2027-04-15T08:15:00", "2027-04-15T09:45:00")],
    );
    scheduled.exams = vec![future_exam.clone()];
    cache.save_snapshot(&scheduled).unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    let browsed = snapshot("2027-01-04", "2027-01-10", vec![]);
    cache.save_snapshot(&browsed).unwrap();
    cache.prune(now).unwrap();

    assert_eq!(
        cache
            .load_scheduled_snapshot(scheduled.from, scheduled.to, now.date())
            .unwrap(),
        scheduled
    );
    assert_eq!(
        cache.load_snapshot(browsed.from, browsed.to).unwrap(),
        browsed
    );
    let exam_day = common::date("2027-04-15");
    assert_eq!(
        cache.load_exams(exam_day, exam_day).unwrap(),
        vec![future_exam]
    );
    assert_eq!(
        cache.prune(datetime("2027-05-14T12:00:00")).unwrap().exams,
        1
    );
}

#[test]
fn migration_keeps_the_last_saved_calendar_event_and_exam_for_each_id() {
    let path = TestDb::new();
    let connection = rusqlite::Connection::open(path.path()).unwrap();
    for migration in [
        include_str!("../migrations/0001_init.sql"),
        include_str!("../migrations/0002_bounded_storage.sql"),
        include_str!("../migrations/0003_calendar_exams.sql"),
        include_str!("../migrations/0004_teams_work.sql"),
        include_str!("../migrations/0005_absence_grades.sql"),
    ] {
        connection.execute_batch(migration).unwrap();
    }

    // The latest save moved both items earlier. Keep the last inserted copy, regardless of date.
    let mut latest = snapshot("2026-12-07", "2026-12-20", vec![]);
    for day in ["2026-12-15", "2026-12-08"] {
        let event = calendar_event("cal-moves", day, day);
        let exam = exam_with_slots(
            "exam-moves",
            &[(&format!("{day}T08:15:00"), &format!("{day}T09:45:00"))],
        );
        connection
            .execute(
                "INSERT INTO calendar_events (event_id, start_date, end_date, payload)
                 VALUES (?1, ?2, ?2, ?3)",
                rusqlite::params![event.id.0, day, serde_json::to_string(&event).unwrap()],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO exams (exam_id, first_start, last_end, payload)
                 VALUES (?1, ?2, ?2, ?3)",
                rusqlite::params![exam.id.0, day, serde_json::to_string(&exam).unwrap()],
            )
            .unwrap();
        latest.calendar_events = vec![event];
        latest.exams = vec![exam];
    }
    drop(connection);

    let cache = Cache::open(path.path()).unwrap();
    assert_eq!(cache.load_snapshot(latest.from, latest.to).unwrap(), latest);
}

#[test]
fn an_activity_ending_at_midnight_belongs_to_the_day_it_was_scheduled_on() {
    let cache = Cache::open_in_memory().unwrap();
    let mut snap = snapshot("2026-12-20", "2026-12-21", vec![]);
    snap.exams = vec![exam_with_slots(
        "exam-night",
        &[("2026-12-20T20:00:00", "2026-12-21T00:00:00")],
    )];
    cache.save_snapshot(&snap).unwrap();

    let day = cache
        .load_snapshot(common::date("2026-12-20"), common::date("2026-12-20"))
        .unwrap();
    assert_eq!(day.exams.len(), 1);
    let next = cache
        .load_snapshot(common::date("2026-12-21"), common::date("2026-12-21"))
        .unwrap();
    assert!(
        next.exams.is_empty(),
        "the midnight end does not spill into the next day"
    );
}

#[test]
fn prune_removes_expired_calendar_events_and_exams() {
    let cache = Cache::open_in_memory().unwrap();
    let now = datetime("2027-01-04T12:00:00");
    let today = now.date();
    let first_kept = shift_date(today, -SNAPSHOT_RETENTION_PAST_DAYS);
    let last_kept = shift_date(today, SNAPSHOT_RETENTION_FUTURE_DAYS);

    let mut snap = snapshot("2026-01-01", "2028-01-01", vec![]);
    snap.calendar_events = vec![
        calendar_event("cal-old", "2026-10-01", "2026-10-02"),
        calendar_event("cal-edge", &first_kept.to_string(), &first_kept.to_string()),
        calendar_event("cal-future", &last_kept.to_string(), &last_kept.to_string()),
        calendar_event("cal-too-late", "2028-06-01", "2028-06-02"),
    ];
    snap.exams = vec![
        exam_with_slots(
            "exam-old",
            &[("2026-10-01T08:15:00", "2026-10-01T09:45:00")],
        ),
        exam_with_slots(
            "exam-kept",
            &[("2027-01-05T08:15:00", "2027-01-05T09:45:00")],
        ),
        exam_with_slots(
            "exam-too-late",
            &[("2028-06-01T08:15:00", "2028-06-01T09:45:00")],
        ),
    ];
    cache.save_snapshot(&snap).unwrap();

    let report = cache.prune(now).unwrap();
    assert_eq!(report.calendar_events, 2);
    assert_eq!(report.exams, 2);

    let events = cache
        .load_calendar_events(common::date("2026-01-01"), common::date("2028-01-01"))
        .unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["cal-edge", "cal-future"],
        "the window edges are kept"
    );
    let exams = cache
        .load_exams(common::date("2026-01-01"), common::date("2028-01-01"))
        .unwrap();
    assert_eq!(exams.len(), 1);
    assert_eq!(exams[0].id.0, "exam-kept");

    let second = cache.prune(now).unwrap();
    assert_eq!(second.calendar_events, 0);
    assert_eq!(second.exams, 0);
}

#[test]
fn purge_removes_calendar_events_and_exams() {
    let cache = Cache::open_in_memory().unwrap();
    let mut snap = snapshot("2026-12-07", "2026-12-08", vec![]);
    snap.calendar_events = vec![calendar_event("cal-1", "2026-12-07", "2026-12-08")];
    snap.exams = vec![exam_with_slots(
        "exam-1",
        &[("2026-12-07T08:15:00", "2026-12-07T09:45:00")],
    )];
    cache.save_snapshot(&snap).unwrap();
    assert_eq!(
        cache
            .load_calendar_events(common::date("2026-12-07"), common::date("2026-12-08"))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        cache
            .load_exams(common::date("2026-12-07"), common::date("2026-12-08"))
            .unwrap()
            .len(),
        1
    );

    cache.purge().unwrap();

    assert!(
        cache
            .load_calendar_events(common::date("2026-12-07"), common::date("2026-12-08"))
            .unwrap()
            .is_empty()
    );
    assert!(
        cache
            .load_exams(common::date("2026-12-07"), common::date("2026-12-08"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn migration_0003_applies_without_0002_objects() {
    // 0003 stays self-contained so it applies whether or not 0002 is part of the tree: a
    // database that only ever saw 0001 accepts it without any of 0002's objects existing.
    let connection = rusqlite::Connection::open_in_memory().unwrap();
    connection
        .execute_batch(include_str!("../migrations/0001_init.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../migrations/0003_calendar_exams.sql"))
        .unwrap();
    for table in ["calendar_events", "exams"] {
        let count: i64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "{table} exists and is empty");
    }
}

#[test]
fn change_log_reads_older_html_note_updates_as_plain_text() {
    let cache = Cache::open_in_memory().unwrap();
    let lesson = lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00");
    let note = |text: &str| Some(text.to_owned());
    // Recorded before notes were converted: one real edit, one that only appended an empty line.
    let edit = ScheduleEvent::NoteUpdated {
        lesson: lesson.clone(),
        from: note("<p>Read page 10</p>"),
        to: note("<p>Read page <b>12</b></p>"),
    };
    let markup_only = ScheduleEvent::NoteUpdated {
        lesson: lesson.clone(),
        from: note("<p>Snak om opgaver</p><p><br></p>"),
        to: note("<p>Snak om opgaver</p>"),
    };
    cache
        .append_events(&[edit, markup_only], datetime("2026-12-07T06:00:00"))
        .unwrap();

    let entries = cache.recent_events(10).unwrap();
    assert_eq!(
        entries.iter().map(|entry| &entry.event).collect::<Vec<_>>(),
        vec![&ScheduleEvent::NoteUpdated {
            lesson,
            from: note("Read page 10"),
            to: note("Read page 12"),
        }],
        "the real edit reads as plain text and the markup-only one is gone"
    );
}
