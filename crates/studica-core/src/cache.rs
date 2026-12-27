//! SQLite-backed schedule snapshots, change history, display lookups and sync metadata.
//!
//! Everything stored here is bounded. [`Cache::prune`] drops lesson snapshots and change-log rows
//! outside the retention windows documented on the constants below, and
//! [`Cache::run_daily_maintenance`] applies it at most once per calendar day. The poller calls that
//! after every successful sync, so an app that stays in the tray for months neither grows its
//! database nor its change log without limit.
//!
//! The cache holds schedule data only: no credentials, tokens or CPR numbers. Teacher initials, room
//! designations and school-hour times are personal-ish, so their values are never logged, printed or
//! put into an error message.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

use jiff::Span;
use jiff::civil::{Date, DateTime, Time};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
    params_from_iter,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::{
    AbsenceSummary, Assignment, CalendarEvent, Exam, Grade, Homework, Lesson, Priority,
    ScheduleEvent, ScheduleSnapshot, WorkUpdate,
};
use crate::studica_source::exam_horizon_end;

const MIGRATIONS: &[(i32, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_bounded_storage.sql")),
    (3, include_str!("../migrations/0003_calendar_exams.sql")),
    (4, include_str!("../migrations/0004_teams_work.sql")),
    (5, include_str!("../migrations/0005_absence_grades.sql")),
    (
        6,
        include_str!("../migrations/0006_unique_schedule_items.sql"),
    ),
    (7, include_str!("../migrations/0007_announced_alerts.sql")),
];
const LAST_SUCCESSFUL_SYNC_KEY: &str = "last_successful_sync";
const LAST_PRUNE_KEY: &str = "last_prune";
const ROOMS_FETCHED_AT_KEY: &str = "lookup_rooms_fetched_at";
const GRADES_SEEDED_KEY: &str = "grades_seeded";
/// Deadline and weekly "already announced" rows older than this are dropped by [`Cache::prune`].
pub const ANNOUNCED_RETENTION_DAYS: i64 = 60;
const SNAPSHOT_WINDOW_KEY_PREFIX: &str = "snapshot_window:";
/// Metadata key prefix for the content digest of the last snapshot saved for a window. Any write
/// that can change cached lessons drops every digest, so a present digest proves the stored rows
/// still equal the snapshot it was computed from.
///
/// The `v1:` tag versions the key layout: a later change of the digest recipe or of the key
/// format bumps it, [`Cache::holds_snapshot`] then reads only the current prefix, and the rows an
/// older build wrote are swept by the next write that drops digests — so an upgrade can never
/// trust a digest computed from a snapshot that no longer matches the current model.
const SNAPSHOT_DIGEST_KEY_PREFIX: &str = "snapshot_digest:v1:";
/// The version-independent part of a digest key, swept as `…*` so every version is dropped.
const SNAPSHOT_DIGEST_FAMILY: &str = "snapshot_digest:";

/// How far back lesson snapshots are kept, in days.
///
/// The poller only ever stores the windows it fetched (this week plus next) and the UI shows the
/// current week or the change log, so the past window only has to outlive a long weekend or a
/// holiday break between two polls.
pub const SNAPSHOT_RETENTION_PAST_DAYS: i64 = 28;

/// How far ahead lesson snapshots are kept, in days.
///
/// Studica publishes about two weeks of timetable at a time, but a school may publish a project
/// week earlier. Exam retention follows its own fetch horizon.
pub const SNAPSHOT_RETENTION_FUTURE_DAYS: i64 = 56;

/// Change-log entries detected longer ago than this are removed, roughly one school term of history.
pub const CHANGELOG_RETENTION_DAYS: i64 = 90;

/// The newest change-log entries are always kept, whatever their age.
///
/// Retention is the union of the age window and this cap, i.e. whichever keeps more rows: a cache
/// that sat unused for a season still shows the last changes instead of an empty history, and the
/// change log still cannot grow past what 90 days produce.
pub const CHANGELOG_MIN_ROWS: i64 = 500;

/// Teacher, room and school-hour lookups are refetched once they are older than this, in days.
///
/// Studica has no endpoint that reports *what* changed, so the only safe refresh is a refetch. A
/// week is short enough to pick up a renamed room or a moved timetable slot and long enough that a
/// restart, or a week of restarts, never refetches anything.
pub const LOOKUP_MAX_AGE_DAYS: i64 = 7;

/// Lookup rows not refreshed for this long are deleted by [`Cache::prune`], in days.
///
/// They are far past [`LOOKUP_MAX_AGE_DAYS`], so no reader can return them again; this only
/// reclaims ids for teachers, rooms and slots that left the schedule.
pub const LOOKUP_RETENTION_DAYS: i64 = 90;

/// Pages (`PRAGMA page_size` units) [`Cache::compact`] may hand back to the filesystem per day.
///
/// The default page size is 4 KiB, so 256 pages is about 1 MiB a day: enough to shrink a database
/// that just lost a term of snapshots, small enough that the background thread is never blocked for
/// long. A full `VACUUM` is deliberately never run automatically; it rewrites the whole file.
const INCREMENTAL_VACUUM_PAGES: u32 = 256;

/// How long a second connection (the lookup cache) may wait for the background writer.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Errors produced by local persistence or civil-time conversion.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("civil date/time error: {0}")]
    Time(#[from] jiff::Error),
    #[error("local cache I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid snapshot window: {from} is after {to}")]
    InvalidWindow { from: Date, to: Date },
    #[error("database schema version {found} is newer than supported version {supported}")]
    UnsupportedSchemaVersion { found: i32, supported: i32 },
    #[error("database schema version {found} is older than {supported}; open the app to update it")]
    OutdatedSchemaVersion { found: i32, supported: i32 },
    #[error("change-log limit does not fit SQLite's integer type")]
    InvalidLimit,
    #[error("the cache was cleared, but a database reader prevented journal cleanup")]
    CleanupCheckpointBusy,
}

/// A typed change-log row stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeLogEntry {
    pub id: i64,
    pub detected_at: DateTime,
    pub event: ScheduleEvent,
    pub seen: bool,
}

/// What one [`Cache::prune`] call removed, per table.
///
/// Returned so the poller can log a maintenance summary without reading values back out of SQLite.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// Lesson rows outside the past and future retention windows.
    pub lessons: usize,
    /// Change-log rows past both the age window and the newest-rows cap.
    pub events: usize,
    /// Saved-window markers whose whole window left the lesson retention window.
    pub snapshot_windows: usize,
    /// Lookup rows that had not been refreshed within [`LOOKUP_RETENTION_DAYS`].
    pub lookups: usize,
    /// Calendar-event rows whose whole span left the retention window.
    pub calendar_events: usize,
    /// Exam rows whose whole span left the retention window.
    pub exams: usize,
}

impl PruneReport {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Local Lectica state. It contains schedule data only; credentials never belong here.
pub struct Cache {
    connection: Connection,
}

impl Cache {
    /// Open or create a file-backed cache and apply all pending migrations.
    /// On Unix the database is restricted to the current user; the app also
    /// restricts its data directory before opening the cache. Windows uses the
    /// inherited per-user `%LOCALAPPDATA%` ACL rather than POSIX modes.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let path = path.as_ref();
        let connection = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Self::from_connection(connection)
    }

    /// Open an existing cache for reading only, for a second process beside the running app.
    ///
    /// Never creates the file, migrates it or changes its journal mode, and every write through
    /// the returned cache fails. A schema this build does not know exactly is an error: only the
    /// app may migrate. Keep the connection short-lived, because an open reader can hold up the
    /// journal cleanup of [`Cache::purge`].
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        let found: i32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let supported = MIGRATIONS.last().map_or(0, |migration| migration.0);
        if found > supported {
            return Err(CoreError::UnsupportedSchemaVersion { found, supported });
        }
        if found < supported {
            return Err(CoreError::OutdatedSchemaVersion { found, supported });
        }
        Ok(Self { connection })
    }

    /// Open an isolated in-memory cache and apply all migrations.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut connection: Connection) -> Result<Self, CoreError> {
        configure(&mut connection)?;
        migrate(&mut connection)?;
        Ok(Self { connection })
    }

    /// Replace all cached lessons, calendar events and exams in the snapshot's inclusive window.
    ///
    /// Lessons outside that window are ignored. Other cached windows are retained, except for an
    /// older row with the same stable ID as a lesson in this snapshot: a rescheduled lesson must
    /// not remain visible at its old time. Duplicate IDs inside the new window are preserved for
    /// deterministic diffing.
    /// Calendar events and exams are replaced per overlapping span and updated by stable ID,
    /// including exams returned beyond the lesson window.
    pub fn save_snapshot(&self, snapshot: &ScheduleSnapshot) -> Result<(), CoreError> {
        validate_window(snapshot.from, snapshot.to)?;
        let transaction = write_transaction(&self.connection)?;
        drop_snapshot_digests(&transaction)?;
        transaction.execute(
            "DELETE FROM lessons WHERE lesson_date BETWEEN ?1 AND ?2",
            params![snapshot.from.to_string(), snapshot.to.to_string()],
        )?;

        {
            let mut remove_stale = transaction.prepare_cached(
                "DELETE FROM lessons
                 WHERE lesson_id = ?1 AND lesson_date NOT BETWEEN ?2 AND ?3",
            )?;
            let mut statement = transaction.prepare_cached(
                "INSERT INTO lessons (lesson_id, lesson_date, payload) VALUES (?1, ?2, ?3)",
            )?;
            for lesson in &snapshot.lessons {
                let date = lesson.time.date();
                if date < snapshot.from || date > snapshot.to {
                    continue;
                }
                remove_stale.execute(params![
                    lesson.id.0,
                    snapshot.from.to_string(),
                    snapshot.to.to_string(),
                ])?;
                statement.execute(params![
                    lesson.id.0,
                    date.to_string(),
                    serde_json::to_string(lesson)?,
                ])?;
            }
        }
        // Calendar events and exams span whole days, so the window replaces every row that
        // *overlaps* it: a fetch returns everything touching its window, and the row for an
        // event shared with an adjacent window is rewritten by that window's save as well.
        // An item rescheduled from outside the window still replaces its previous row by ID.
        {
            transaction.execute(
                "DELETE FROM calendar_events WHERE start_date <= ?2 AND end_date >= ?1",
                params![snapshot.from.to_string(), snapshot.to.to_string()],
            )?;
            let mut statement = transaction.prepare_cached(
                "INSERT INTO calendar_events (event_id, start_date, end_date, payload)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(event_id) DO UPDATE SET
                    start_date = excluded.start_date, end_date = excluded.end_date,
                    payload = excluded.payload",
            )?;
            for event in &snapshot.calendar_events {
                statement.execute(params![
                    event.id.0,
                    event.start_date.to_string(),
                    event.end_date.to_string(),
                    serde_json::to_string(event)?,
                ])?;
            }
        }
        {
            transaction.execute(
                "DELETE FROM exams WHERE first_start <= ?2 AND last_end >= ?1",
                params![snapshot.from.to_string(), snapshot.to.to_string()],
            )?;
            let mut statement = transaction.prepare_cached(
                "INSERT INTO exams (exam_id, first_start, last_end, payload)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(exam_id) DO UPDATE SET
                    first_start = excluded.first_start, last_end = excluded.last_end,
                    payload = excluded.payload",
            )?;
            for exam in &snapshot.exams {
                let Some((first_start, last_end)) = exam.span() else {
                    // Without activities an exam has no place on any timeline and cannot be
                    // matched by a window query; the fetch already dropped those.
                    continue;
                };
                statement.execute(params![
                    exam.id.0,
                    first_start.to_string(),
                    last_end.to_string(),
                    serde_json::to_string(exam)?,
                ])?;
            }
        }
        transaction.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![snapshot_window_key(snapshot.from, snapshot.to), "saved"],
        )?;
        transaction.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![
                snapshot_digest_key(snapshot.from, snapshot.to),
                snapshot_digest(snapshot)
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Whether the cache already holds exactly this snapshot for its window.
    ///
    /// True only when the last write that touched cached lessons was a [`Self::save_snapshot`]
    /// of an identical snapshot (same window, lessons, calendar events and exams, including
    /// homework markers). A background poll that fetched unchanged data uses it to skip the diff
    /// and the rewrite: one hash pass and one indexed read instead of loading, diffing and
    /// re-serialising every lesson.
    ///
    /// A 64-bit digest collision is not self-correcting: an unchanged fetch hashes to the same
    /// digest on every poll, so once a changed snapshot collides with the stored one the shortcut
    /// skips its save, the stale digest stays, and the same collision repeats on the next poll
    /// too. Only a write that invalidates the digest — another window's [`Self::save_snapshot`],
    /// the daily [`Self::prune`], [`Self::clear_work`] or [`Self::purge`] — ends it. The digest is
    /// an optimisation, not a security boundary.
    pub fn holds_snapshot(&self, snapshot: &ScheduleSnapshot) -> Result<bool, CoreError> {
        validate_window(snapshot.from, snapshot.to)?;
        let stored = self.metadata_value(&snapshot_digest_key(snapshot.from, snapshot.to))?;
        Ok(stored.is_some_and(|stored| stored == snapshot_digest(snapshot)))
    }

    /// Return whether this window was saved previously, including an empty snapshot.
    ///
    /// The lesson query also recognises non-empty snapshots written before window markers were
    /// introduced, so upgrading an existing cache does not create a new baseline.
    pub fn has_snapshot(&self, from: Date, to: Date) -> Result<bool, CoreError> {
        validate_window(from, to)?;
        if self
            .metadata_value(&snapshot_window_key(from, to))?
            .is_some()
        {
            return Ok(true);
        }
        self.connection
            .query_row(
                "SELECT EXISTS(
                     SELECT 1 FROM lessons WHERE lesson_date BETWEEN ?1 AND ?2
                 )",
                params![from.to_string(), to.to_string()],
                |row| row.get(0),
            )
            .map_err(CoreError::from)
    }

    /// Load a typed snapshot for an inclusive date window.
    ///
    /// Calendar events and exams are included when their span overlaps the window.
    pub fn load_snapshot(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, CoreError> {
        self.load_snapshot_with_exam_end(from, to, to)
    }

    /// Load the scheduled snapshot with all upcoming exams for the main app views.
    pub fn load_scheduled_snapshot(
        &self,
        from: Date,
        to: Date,
        today: Date,
    ) -> Result<ScheduleSnapshot, CoreError> {
        self.load_snapshot_with_exam_end(from, to, to.max(exam_horizon_end(today)))
    }

    fn load_snapshot_with_exam_end(
        &self,
        from: Date,
        to: Date,
        exam_to: Date,
    ) -> Result<ScheduleSnapshot, CoreError> {
        validate_window(from, to)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT payload FROM lessons
             WHERE lesson_date BETWEEN ?1 AND ?2
             ORDER BY lesson_date, lesson_pk",
        )?;
        let rows = statement.query_map(params![from.to_string(), to.to_string()], |row| {
            row.get::<_, String>(0)
        })?;

        let mut lessons = Vec::new();
        for row in rows {
            lessons.push(serde_json::from_str(&row?)?);
        }
        Ok(ScheduleSnapshot {
            from,
            to,
            lessons,
            calendar_events: self.load_calendar_events(from, to)?,
            exams: self.load_exams(from, exam_to)?,
        })
    }

    /// Load the cached calendar events whose whole-day span overlaps the inclusive window.
    pub fn load_calendar_events(
        &self,
        from: Date,
        to: Date,
    ) -> Result<Vec<CalendarEvent>, CoreError> {
        validate_window(from, to)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT payload FROM calendar_events
             WHERE start_date <= ?2 AND end_date >= ?1
             ORDER BY start_date, calendar_pk",
        )?;
        let rows = statement.query_map(params![from.to_string(), to.to_string()], |row| {
            row.get::<_, String>(0)
        })?;
        let mut events = Vec::new();
        for row in rows {
            events.push(serde_json::from_str(&row?)?);
        }
        Ok(events)
    }

    /// Load the cached exams whose scheduled activities overlap the inclusive window.
    pub fn load_exams(&self, from: Date, to: Date) -> Result<Vec<Exam>, CoreError> {
        validate_window(from, to)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT payload FROM exams
             WHERE first_start <= ?2 AND last_end >= ?1
             ORDER BY first_start, exam_pk",
        )?;
        let rows = statement.query_map(params![from.to_string(), to.to_string()], |row| {
            row.get::<_, String>(0)
        })?;
        let mut exams = Vec::new();
        for row in rows {
            exams.push(serde_json::from_str(&row?)?);
        }
        Ok(exams)
    }

    /// Return the maximal contiguous date ranges inside `[from, to]` that a previous fetch
    /// already covered.
    ///
    /// Coverage comes from the saved `snapshot_window:*` markers (which include windows saved
    /// empty) and, for caches written before those markers, from dates that hold lesson rows.
    /// The poller diffs only within these ranges, so days of a new window that were never
    /// fetched are treated as unknown instead of as an empty snapshot: a rolling window cannot
    /// report its unfetched half as newly added lessons, and a fetched-but-empty week still
    /// detects later additions.
    pub fn covered_ranges(&self, from: Date, to: Date) -> Result<Vec<(Date, Date)>, CoreError> {
        validate_window(from, to)?;
        let mut spans: Vec<(Date, Date)> = Vec::new();
        // GLOB, not LIKE: `_` is LIKE's single-character wildcard and the prefix contains one,
        // so `LIKE 'snapshot_window:%'` would also match keys that are not ours.
        let pattern = snapshot_window_glob();
        {
            let mut statement = self
                .connection
                .prepare_cached("SELECT key FROM sync_metadata WHERE key GLOB ?1")?;
            let rows = statement.query_map(params![pattern], |row| row.get::<_, String>(0))?;
            for row in rows {
                if let Some(span) = parse_snapshot_window_key(&row?)
                    && let Some(clamped) = clamp_span(span, from, to)
                {
                    spans.push(clamped);
                }
            }
        }
        {
            let mut statement = self.connection.prepare_cached(
                "SELECT DISTINCT lesson_date FROM lessons
                 WHERE lesson_date BETWEEN ?1 AND ?2",
            )?;
            let rows = statement.query_map(params![from.to_string(), to.to_string()], |row| {
                row.get::<_, String>(0)
            })?;
            for row in rows {
                let date: Date = row?.parse()?;
                spans.push((date, date));
            }
        }
        spans.sort_unstable();
        let mut merged: Vec<(Date, Date)> = Vec::new();
        for (start, end) in spans {
            match merged.last_mut() {
                Some(last)
                    if start <= last.1
                        || last.1.tomorrow().is_ok_and(|next_day| start <= next_day) =>
                {
                    last.1 = last.1.max(end);
                }
                _ => merged.push((start, end)),
            }
        }
        Ok(merged)
    }

    /// Append typed events to the durable change log in one transaction.
    pub fn append_events(
        &self,
        events: &[ScheduleEvent],
        detected_at: DateTime,
    ) -> Result<(), CoreError> {
        if events.is_empty() {
            return Ok(());
        }

        let transaction = write_transaction(&self.connection)?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO change_events (detected_at, event_json, priority) VALUES (?1, ?2, ?3)",
            )?;
            let detected_at = detected_at.to_string();
            for event in events {
                statement.execute(params![
                    detected_at,
                    serde_json::to_string(event)?,
                    priority_code(event),
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Return newest change-log entries first, with insertion id breaking timestamp ties. Note
    /// updates recorded with raw HTML come back as plain text, and those that only changed
    /// markup are left out, so fewer than `limit` entries can come back.
    pub fn recent_events(&self, limit: usize) -> Result<Vec<ChangeLogEntry>, CoreError> {
        let limit = i64::try_from(limit).map_err(|_| CoreError::InvalidLimit)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT id, detected_at, event_json, seen
             FROM change_events
             ORDER BY id DESC
             LIMIT ?1",
        )?;
        let rows = statement.query_map(params![limit], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;

        let mut entries = Vec::new();
        for row in rows {
            let (id, detected_at, event_json, seen) = row?;
            // Older note updates hold raw HTML; read them as the diff would report them now.
            let Some(event) =
                crate::diff::readable_history_event(serde_json::from_str(&event_json)?)
            else {
                continue;
            };
            entries.push(ChangeLogEntry {
                id,
                detected_at: detected_at.parse()?,
                event,
                seen: seen != 0,
            });
        }
        Ok(entries)
    }

    /// Mark the specified change-log rows as seen. Unknown ids are ignored.
    pub fn mark_seen(&self, ids: &[i64]) -> Result<(), CoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        let placeholders = vec!["?"; ids.len()].join(", ");
        let statement = format!("UPDATE change_events SET seen = 1 WHERE id IN ({placeholders})");
        self.connection
            .execute(&statement, params_from_iter(ids.iter()))?;
        Ok(())
    }

    /// Return the last fully successful schedule sync, if one has completed.
    pub fn last_successful_sync(&self) -> Result<Option<DateTime>, CoreError> {
        self.metadata_time(LAST_SUCCESSFUL_SYNC_KEY)
    }

    /// Record or replace the last fully successful schedule sync.
    pub fn set_last_successful_sync(&self, detected_at: DateTime) -> Result<(), CoreError> {
        self.set_metadata_time(LAST_SUCCESSFUL_SYNC_KEY, detected_at)
    }

    /// Remove every schedule, change-log, lookup, assignment, homework, absence, grade and
    /// sync-metadata row for sign-out. `secure_delete` overwrites freed SQLite content where the
    /// filesystem supports it, and truncating the WAL keeps a second copy from lingering there.
    /// This is a local best-effort data purge, not a guarantee about wear-leveling on the
    /// physical drive.
    pub fn purge(&self) -> Result<(), CoreError> {
        self.connection.execute_batch("PRAGMA secure_delete = ON")?;
        let transaction = write_transaction(&self.connection)?;
        for table in [
            "lessons",
            "change_events",
            "lookup_employees",
            "lookup_rooms",
            "lookup_school_hours",
            "calendar_events",
            "exams",
            "assignments",
            "homeworks",
            "absence_summary",
            "grades",
            "announced",
            "sync_metadata",
        ] {
            transaction.execute(&format!("DELETE FROM {table}"), [])?;
        }
        transaction.execute("DELETE FROM sqlite_sequence", [])?;
        transaction.commit()?;
        self.finish_sign_out_cleanup()
    }

    /// Delete every Teams-derived row — assignments, homework, the absence summary and grades —
    /// and reset the homework marker on every cached lesson, in one immediate transaction.
    ///
    /// This is the Microsoft sign-out counterpart to [`Self::purge`]: the schedule stays, but
    /// nothing the Teams session produced may survive the disconnect. The lesson markers are
    /// part of that: the poller derives them from the homework table this empties, so a
    /// disconnected account's markers can neither persist nor come back. Values are
    /// personal-ish and never logged.
    pub fn clear_work(&self) -> Result<(), CoreError> {
        self.connection.execute_batch("PRAGMA secure_delete = ON")?;
        let transaction = write_transaction(&self.connection)?;
        drop_snapshot_digests(&transaction)?;
        for table in ["assignments", "homeworks", "absence_summary", "grades"] {
            transaction.execute(&format!("DELETE FROM {table}"), [])?;
        }
        // Grade and deadline notices belong to the disconnected account: reconnecting seeds the
        // grades silently again instead of announcing the whole history.
        transaction.execute(
            "DELETE FROM announced WHERE kind IN ('grade', 'deadline')",
            [],
        )?;
        transaction.execute(
            "DELETE FROM sync_metadata WHERE key = ?1",
            params![GRADES_SEEDED_KEY],
        )?;
        let mut cleared = Vec::new();
        {
            let mut statement =
                transaction.prepare_cached("SELECT lesson_pk, payload FROM lessons")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (lesson_pk, payload) = row?;
                let mut lesson: Lesson = serde_json::from_str(&payload)?;
                lesson.has_homework = false;
                cleared.push((lesson_pk, serde_json::to_string(&lesson)?));
            }
        }
        {
            let mut statement = transaction
                .prepare_cached("UPDATE lessons SET payload = ?2 WHERE lesson_pk = ?1")?;
            for (lesson_pk, payload) in &cleared {
                statement.execute(params![lesson_pk, payload])?;
            }
        }
        transaction.commit()?;
        self.finish_sign_out_cleanup()
    }

    fn finish_sign_out_cleanup(&self) -> Result<(), CoreError> {
        self.connection.execute_batch("PRAGMA incremental_vacuum")?;
        let busy = self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            })?;
        if busy != 0 {
            return Err(CoreError::CleanupCheckpointBusy);
        }
        Ok(())
    }

    /// Remove rows outside the retention windows and return what was removed.
    ///
    /// Pure with respect to the injected `now` and idempotent: a second call with the same `now`
    /// removes nothing. It does not record itself, so a caller that wants the once-a-day policy
    /// should use [`Self::run_daily_maintenance`].
    ///
    /// Retention rules, inclusive on both edges:
    ///
    /// - lessons are kept for `lesson_date` in
    ///   `[now - SNAPSHOT_RETENTION_PAST_DAYS, now + SNAPSHOT_RETENTION_FUTURE_DAYS]`;
    /// - change-log rows are kept when detected on or after `now - CHANGELOG_RETENTION_DAYS` or
    ///   when they are among the newest `CHANGELOG_MIN_ROWS` rows, whichever keeps more;
    /// - no unseen high-priority change inside the age window is deleted;
    /// - saved-window markers are dropped once their whole window is outside the lesson window, so
    ///   `has_snapshot` reports a fresh baseline for a window whose lessons are gone;
    /// - calendar events are dropped once their whole span is outside the lesson window;
    /// - exams share the past lesson cutoff and are kept up to the end of the exam fetch horizon;
    /// - lookups unused for `LOOKUP_RETENTION_DAYS` are dropped.
    pub fn prune(&self, now: DateTime) -> Result<PruneReport, CoreError> {
        let today = now.date();
        let first_lesson = today.saturating_sub(days(SNAPSHOT_RETENTION_PAST_DAYS));
        let last_lesson = today.saturating_add(days(SNAPSHOT_RETENTION_FUTURE_DAYS));
        let changelog_cutoff = today.saturating_sub(days(CHANGELOG_RETENTION_DAYS));
        let lookup_cutoff = today.saturating_sub(days(LOOKUP_RETENTION_DAYS));

        let transaction = write_transaction(&self.connection)?;
        drop_snapshot_digests(&transaction)?;
        let lessons = transaction.execute(
            "DELETE FROM lessons WHERE lesson_date < ?1 OR lesson_date > ?2",
            params![first_lesson.to_string(), last_lesson.to_string()],
        )?;
        let calendar_events = transaction.execute(
            "DELETE FROM calendar_events WHERE end_date < ?1 OR start_date > ?2",
            params![first_lesson.to_string(), last_lesson.to_string()],
        )?;
        let exams = transaction.execute(
            "DELETE FROM exams WHERE last_end < ?1 OR first_start > ?2",
            params![
                first_lesson.to_string(),
                exam_horizon_end(today).to_string()
            ],
        )?;
        // `snapshot_window:` is 16 characters, so the first date sits at offset 17 and the second
        // at offset 28. ISO dates compare correctly as text, which is why the schema stores them
        // that way. A marker is only dropped once its whole window is outside the kept range: a
        // window that straddles the edge keeps it, so `has_snapshot` still matches the lessons it
        // partly retains.
        let snapshot_windows = transaction.execute(
            "DELETE FROM sync_metadata
             WHERE key GLOB ?1
               AND (substr(key, 28, 10) < ?2 OR substr(key, 17, 10) > ?3)",
            params![
                snapshot_window_glob(),
                first_lesson.to_string(),
                last_lesson.to_string()
            ],
        )?;
        // `detected_at` holds ISO-8601 date-times, so a date-only cutoff sorts before everything
        // on that date. The high-priority clause is implied by the age term today; it is spelled out
        // so a later change to the age policy cannot silently drop a change the user has not seen.
        let events = transaction.execute(
            "DELETE FROM change_events
             WHERE detected_at < ?1
               AND id NOT IN (SELECT id FROM change_events ORDER BY id DESC LIMIT ?2)
               AND NOT (seen = 0 AND priority = ?3 AND detected_at >= ?1)",
            params![
                changelog_cutoff.to_string(),
                CHANGELOG_MIN_ROWS,
                priority_high(),
            ],
        )?;
        transaction.execute(
            "DELETE FROM announced WHERE kind IN ('deadline', 'weekly') AND announced_at < ?1",
            params![
                today
                    .saturating_sub(days(ANNOUNCED_RETENTION_DAYS))
                    .to_string()
            ],
        )?;
        let mut lookups = 0;
        for table in ["lookup_employees", "lookup_rooms", "lookup_school_hours"] {
            lookups += transaction.execute(
                &format!("DELETE FROM {table} WHERE fetched_at < ?1"),
                params![lookup_cutoff.to_string()],
            )?;
        }
        transaction.commit()?;

        Ok(PruneReport {
            lessons,
            events,
            snapshot_windows,
            lookups,
            calendar_events,
            exams,
        })
    }

    /// Whether the once-a-day maintenance has not run yet today.
    pub fn prune_due(&self, now: DateTime) -> Result<bool, CoreError> {
        Ok(match self.last_prune()? {
            None => true,
            Some(last) => last.date() < now.date(),
        })
    }

    /// Return when retention last ran, if it ever has.
    pub fn last_prune(&self) -> Result<Option<DateTime>, CoreError> {
        self.metadata_time(LAST_PRUNE_KEY)
    }

    /// Run retention and a bounded compaction, at most once per calendar day.
    ///
    /// This is what the poller calls after a successful sync. It returns `None` when the last run
    /// was earlier the same day and the counts of the day's run otherwise. The attempt is recorded
    /// before the work, so a failed prune is retried the next day rather than on every poll, and a
    /// compaction failure is logged and ignored because reclaiming file space must never fail a
    /// sync.
    pub fn run_daily_maintenance(&self, now: DateTime) -> Result<Option<PruneReport>, CoreError> {
        if !self.prune_due(now)? {
            return Ok(None);
        }
        self.set_metadata_time(LAST_PRUNE_KEY, now)?;
        let report = self.prune(now)?;
        if let Err(error) = self.compact() {
            tracing::warn!(%error, "cache compaction failed");
        }
        Ok(Some(report))
    }

    /// Hand a bounded number of freed pages back to the filesystem and trim the WAL.
    ///
    /// `wal_checkpoint(PASSIVE)` never blocks a writer or reader: it copies what it can and returns.
    /// `incremental_vacuum` only does anything on a database created with `auto_vacuum=INCREMENTAL`
    /// (see `configure`). On an older file it is a no-op and freed pages are reused by the next
    /// insert, which keeps the file at its high-water mark instead of letting it grow. A full
    /// `VACUUM` rewrites the whole file, so it is never run automatically.
    pub fn compact(&self) -> Result<(), CoreError> {
        self.connection
            .execute_batch("PRAGMA wal_checkpoint(PASSIVE)")?;
        self.connection.execute_batch(&format!(
            "PRAGMA incremental_vacuum({INCREMENTAL_VACUUM_PAGES})"
        ))?;
        Ok(())
    }

    /// Return the untouched cached display names of employees that are still fresh.
    ///
    /// `ids` restricts the result; an empty slice returns every fresh entry. Entries older than
    /// [`LOOKUP_MAX_AGE_DAYS`] are omitted so the caller refetches them, and a row whose timestamp
    /// cannot be parsed counts as stale instead of failing the whole lookup.
    pub fn load_employees(
        &self,
        ids: &[String],
        now: DateTime,
    ) -> Result<HashMap<String, String>, CoreError> {
        let cutoff = lookup_cutoff(now).to_string();
        let mut statement = self.connection.prepare_cached(
            "SELECT id, display_name, fetched_at FROM lookup_employees WHERE fetched_at >= ?1",
        )?;
        let rows = statement.query_map(params![cutoff], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut entries = HashMap::new();
        for row in rows {
            let (id, display_name, fetched_at) = row?;
            if wanted(ids, &id) && fresh(&fetched_at, now) {
                entries.insert(id, display_name);
            }
        }
        Ok(entries)
    }

    /// Insert or refresh employee display names.
    pub fn store_employees(
        &self,
        entries: &[(String, String)],
        fetched_at: DateTime,
    ) -> Result<(), CoreError> {
        store_rows(
            &self.connection,
            entries,
            fetched_at,
            "INSERT INTO lookup_employees (id, display_name, fetched_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                 display_name = excluded.display_name,
                 fetched_at = excluded.fetched_at",
        )
    }

    /// Return the untouched cached room designations that are still fresh.
    ///
    /// Same `ids` and freshness rules as [`Self::load_employees`].
    pub fn load_rooms(
        &self,
        ids: &[String],
        now: DateTime,
    ) -> Result<HashMap<String, String>, CoreError> {
        let cutoff = lookup_cutoff(now).to_string();
        let mut statement = self.connection.prepare_cached(
            "SELECT id, designation, fetched_at FROM lookup_rooms WHERE fetched_at >= ?1",
        )?;
        let rows = statement.query_map(params![cutoff], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut entries = HashMap::new();
        for row in rows {
            let (id, designation, fetched_at) = row?;
            if wanted(ids, &id) && fresh(&fetched_at, now) {
                entries.insert(id, designation);
            }
        }
        Ok(entries)
    }

    /// Insert or refresh room designations and record when the whole room table was fetched.
    ///
    /// The room endpoint returns the full table, so one fetch time is stored for all rows and
    /// [`Self::rooms_fetched_at`] tells a restart whether it may trust the table as a whole.
    pub fn store_rooms(
        &self,
        entries: &[(String, String)],
        fetched_at: DateTime,
    ) -> Result<(), CoreError> {
        let transaction = write_transaction(&self.connection)?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO lookup_rooms (id, designation, fetched_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET
                     designation = excluded.designation,
                     fetched_at = excluded.fetched_at",
            )?;
            let stamp = fetched_at.to_string();
            for (id, designation) in entries {
                statement.execute(params![id, designation, stamp])?;
            }
        }
        transaction.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![ROOMS_FETCHED_AT_KEY, fetched_at.to_string()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Return when the complete room table was last fetched, if it ever was.
    pub fn rooms_fetched_at(&self) -> Result<Option<DateTime>, CoreError> {
        self.metadata_time(ROOMS_FETCHED_AT_KEY)
    }

    /// Return the cached school-hour start/end times that are still fresh.
    ///
    /// Same `ids` and freshness rules as [`Self::load_employees`].
    pub fn load_school_hours(
        &self,
        ids: &[String],
        now: DateTime,
    ) -> Result<HashMap<String, (Time, Time)>, CoreError> {
        let cutoff = lookup_cutoff(now).to_string();
        let mut statement = self.connection.prepare_cached(
            "SELECT id, start_time, end_time, fetched_at FROM lookup_school_hours
             WHERE fetched_at >= ?1",
        )?;
        let rows = statement.query_map(params![cutoff], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let mut entries = HashMap::new();
        for row in rows {
            let (id, start, end, fetched_at) = row?;
            if !wanted(ids, &id) || !fresh(&fetched_at, now) {
                continue;
            }
            let (Ok(start), Ok(end)) = (start.parse::<Time>(), end.parse::<Time>()) else {
                // Anything this cache wrote is parseable; treat a corrupt row as stale so the
                // caller refetches instead of failing the whole fetch.
                continue;
            };
            entries.insert(id, (start, end));
        }
        Ok(entries)
    }

    /// Insert or refresh school-hour start/end times.
    pub fn store_school_hours(
        &self,
        entries: &[(String, Time, Time)],
        fetched_at: DateTime,
    ) -> Result<(), CoreError> {
        if entries.is_empty() {
            return Ok(());
        }
        let transaction = write_transaction(&self.connection)?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO lookup_school_hours (id, start_time, end_time, fetched_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                     start_time = excluded.start_time,
                     end_time = excluded.end_time,
                     fetched_at = excluded.fetched_at",
            )?;
            let stamp = fetched_at.to_string();
            for (id, start, end) in entries {
                statement.execute(params![id, start.to_string(), end.to_string(), stamp])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Replace all cached assignments and homework with one work sync, and — when that sync
    /// fetched statistics — replace the cached absence summary and grades as well.
    ///
    /// The tables are snapshots of the last successful Teams sync: every save replaces the
    /// fetched tables in one transaction (assignments and homework are fetched as complete
    /// lists). A sync whose statistics call failed carries `statistics: None` and leaves the
    /// cached absence and grades untouched, mirroring how homework flags survive work
    /// failures. Values are personal-ish and never logged.
    pub fn save_work(&self, work: &WorkUpdate) -> Result<(), CoreError> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute("DELETE FROM assignments", [])?;
        transaction.execute("DELETE FROM homeworks", [])?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO assignments (assignment_id, due_date, payload) VALUES (?1, ?2, ?3)",
            )?;
            for assignment in &work.assignments {
                statement.execute(params![
                    assignment.id.0,
                    assignment.due.to_string(),
                    serde_json::to_string(assignment)?,
                ])?;
            }
        }
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO homeworks (homework_id, lesson_id, due_date, payload)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for homework in &work.homework {
                statement.execute(params![
                    homework.id.0,
                    homework.lesson_id.as_ref().map(|id| id.0.clone()),
                    homework.due.map(|due| due.to_string()),
                    serde_json::to_string(homework)?,
                ])?;
            }
        }
        if let Some(statistics) = &work.statistics {
            transaction.execute("DELETE FROM absence_summary", [])?;
            transaction.execute("DELETE FROM grades", [])?;
            transaction.execute(
                "INSERT INTO absence_summary (absence_pk, payload) VALUES (1, ?1)",
                params![serde_json::to_string(&statistics.absence)?],
            )?;
            let mut statement = transaction.prepare_cached(
                "INSERT INTO grades (subject, given_date, payload) VALUES (?1, ?2, ?3)",
            )?;
            for grade in &statistics.grades {
                statement.execute(params![
                    grade.subject,
                    grade.given_at.map(|given| given.to_string()),
                    serde_json::to_string(grade)?,
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Load the cached assignments, ordered by deadline then id.
    pub fn load_assignments(&self) -> Result<Vec<Assignment>, CoreError> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT payload FROM assignments ORDER BY due_date, assignment_id")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut assignments = Vec::new();
        for row in rows {
            assignments.push(serde_json::from_str(&row?)?);
        }
        Ok(assignments)
    }

    /// Load the cached homework, ordered by due moment then id.
    pub fn load_homeworks(&self) -> Result<Vec<Homework>, CoreError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT payload FROM homeworks
             ORDER BY (due_date IS NULL), due_date, homework_id",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut homework = Vec::new();
        for row in rows {
            homework.push(serde_json::from_str(&row?)?);
        }
        Ok(homework)
    }

    /// Load the cached absence summary, if a statistics sync ever saved one.
    pub fn load_absence(&self) -> Result<Option<AbsenceSummary>, CoreError> {
        let payload = self
            .connection
            .query_row("SELECT payload FROM absence_summary LIMIT 1", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        Ok(payload
            .map(|value| serde_json::from_str(&value))
            .transpose()?)
    }

    /// Load the cached grades in the order the API returned them (per subject: current grades
    /// first, then history).
    pub fn load_grades(&self) -> Result<Vec<Grade>, CoreError> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT payload FROM grades ORDER BY grade_pk")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut grades = Vec::new();
        for row in rows {
            grades.push(serde_json::from_str(&row?)?);
        }
        Ok(grades)
    }

    /// The keys already announced for one alert kind (`alerts::KIND_*`).
    pub fn load_announced(&self, kind: &str) -> Result<BTreeSet<String>, CoreError> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT item_key FROM announced WHERE kind = ?1")?;
        let rows = statement.query_map(params![kind], |row| row.get::<_, String>(0))?;
        let mut keys = BTreeSet::new();
        for row in rows {
            keys.insert(row?);
        }
        Ok(keys)
    }

    /// Record keys as announced (idempotent), in one transaction.
    pub fn mark_announced(
        &self,
        kind: &str,
        keys: &[String],
        at: DateTime,
    ) -> Result<(), CoreError> {
        if keys.is_empty() {
            return Ok(());
        }
        let transaction = write_transaction(&self.connection)?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT OR IGNORE INTO announced (kind, item_key, announced_at)
                 VALUES (?1, ?2, ?3)",
            )?;
            for key in keys {
                statement.execute(params![kind, key, at.to_string()])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Whether the grades baseline was taken (so later new grades are announced, not seeded).
    pub fn grades_seeded(&self) -> Result<bool, CoreError> {
        Ok(self.metadata_value(GRADES_SEEDED_KEY)?.is_some())
    }

    /// Record that the grades baseline was taken.
    pub fn set_grades_seeded(&self, at: DateTime) -> Result<(), CoreError> {
        self.set_metadata_time(GRADES_SEEDED_KEY, at)
    }

    fn metadata_value(&self, key: &str) -> Result<Option<String>, CoreError> {
        Ok(self
            .connection
            .query_row(
                "SELECT value FROM sync_metadata WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?)
    }

    fn metadata_time(&self, key: &str) -> Result<Option<DateTime>, CoreError> {
        self.metadata_value(key)?
            .map(|value| value.parse().map_err(CoreError::from))
            .transpose()
    }

    fn set_metadata_time(&self, key: &str, value: DateTime) -> Result<(), CoreError> {
        self.connection.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value.to_string()],
        )?;
        Ok(())
    }
}

/// Whether a lookup stored at `fetched_at` is still within [`LOOKUP_MAX_AGE_DAYS`] of `now`.
///
/// The rule is day-granular, which matches the SQL cutoff the `load_*` methods use: a value fetched
/// exactly `LOOKUP_MAX_AGE_DAYS` ago is still fresh, one day older is not.
pub fn lookup_is_fresh(fetched_at: DateTime, now: DateTime) -> bool {
    fetched_at.date() >= lookup_cutoff(now)
}

fn lookup_cutoff(now: DateTime) -> Date {
    now.date().saturating_sub(days(LOOKUP_MAX_AGE_DAYS))
}

fn days(count: i64) -> Span {
    Span::new().days(count)
}

fn wanted(ids: &[String], id: &str) -> bool {
    ids.is_empty() || ids.iter().any(|candidate| candidate == id)
}

fn fresh(fetched_at: &str, now: DateTime) -> bool {
    fetched_at
        .parse::<DateTime>()
        .is_ok_and(|fetched_at| lookup_is_fresh(fetched_at, now))
}

fn store_rows(
    connection: &Connection,
    entries: &[(String, String)],
    fetched_at: DateTime,
    sql: &str,
) -> Result<(), CoreError> {
    if entries.is_empty() {
        return Ok(());
    }
    let transaction = write_transaction(connection)?;
    {
        let mut statement = transaction.prepare_cached(sql)?;
        let stamp = fetched_at.to_string();
        for (id, value) in entries {
            statement.execute(params![id, value, stamp])?;
        }
    }
    transaction.commit()?;
    Ok(())
}

fn priority_code(event: &ScheduleEvent) -> i64 {
    match event.priority() {
        Priority::High => priority_high(),
        Priority::Low => 0,
    }
}

fn priority_high() -> i64 {
    1
}

fn snapshot_digest_key(from: Date, to: Date) -> String {
    format!("{SNAPSHOT_DIGEST_KEY_PREFIX}{from}:{to}")
}

fn snapshot_digest(snapshot: &ScheduleSnapshot) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    snapshot.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn drop_snapshot_digests(connection: &Connection) -> Result<(), CoreError> {
    // Every version is swept, so a digest written by an older build cannot outlive the first
    // write that could have invalidated it. GLOB because `_` is a LIKE wildcard.
    connection.execute(
        "DELETE FROM sync_metadata WHERE key GLOB ?1",
        params![format!("{SNAPSHOT_DIGEST_FAMILY}*")],
    )?;
    Ok(())
}

fn snapshot_window_glob() -> String {
    format!("{SNAPSHOT_WINDOW_KEY_PREFIX}*")
}

fn snapshot_window_key(from: Date, to: Date) -> String {
    format!("{SNAPSHOT_WINDOW_KEY_PREFIX}{from}:{to}")
}

fn parse_snapshot_window_key(key: &str) -> Option<(Date, Date)> {
    let (from, to) = key
        .strip_prefix(SNAPSHOT_WINDOW_KEY_PREFIX)?
        .split_once(':')?;
    Some((from.parse().ok()?, to.parse().ok()?))
}

fn clamp_span(span: (Date, Date), from: Date, to: Date) -> Option<(Date, Date)> {
    let start = span.0.max(from);
    let end = span.1.min(to);
    (start <= end).then_some((start, end))
}

/// Every write takes the lock up front: a `DEFERRED` transaction that reads first and then
/// upgrades to a write fails immediately with `SQLITE_BUSY` under WAL concurrency instead of
/// waiting out the busy timeout.
fn write_transaction(connection: &Connection) -> Result<rusqlite::Transaction<'_>, CoreError> {
    Ok(Transaction::new_unchecked(
        connection,
        TransactionBehavior::Immediate,
    )?)
}

fn validate_window(from: Date, to: Date) -> Result<(), CoreError> {
    if from > to {
        Err(CoreError::InvalidWindow { from, to })
    } else {
        Ok(())
    }
}

/// Apply the durability and concurrency settings the cache runs with.
///
/// `journal_mode=WAL` lets the background poller write while other readers (the persisted lookup
/// cache holds its own connection) read, `synchronous=NORMAL` is the standard WAL pairing (a power
/// loss can lose the last transaction but never corrupt the database, and a schedule snapshot is
/// refetched anyway) and the busy timeout absorbs the brief contention between those connections.
///
/// `auto_vacuum=INCREMENTAL` has to be set before the first table exists, so it only takes effect on
/// a database this version creates; SQLite needs a full `VACUUM` to switch an existing file and that
/// rewrite is not worth doing at startup. On an older file [`Cache::compact`] is a safe no-op and
/// freed pages are reused, so the file stops growing at its high-water mark.
fn configure(connection: &mut Connection) -> Result<(), CoreError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch("PRAGMA auto_vacuum = INCREMENTAL")?;
    // The journal mode belongs to the file, not to a transaction, so this runs before any migration
    // opens one. On an in-memory database it reports "memory" and stays as it is. When several
    // connections open the same not-yet-WAL file at once the one-time conversion can lose the race
    // and return SQLITE_BUSY without invoking the busy handler; the loser picks the mode up from
    // the file header once the winner has converted, so a busy answer is retried briefly and then
    // ignored instead of failing startup.
    let mut attempts = 3;
    loop {
        let result = connection.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        });
        match result {
            Ok(_) => break,
            Err(error) if attempts > 1 => {
                attempts -= 1;
                tracing::debug!(%error, "journal mode conversion lost a startup race; retrying");
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                tracing::debug!(%error, "journal mode conversion lost a startup race; continuing");
                break;
            }
        }
    }
    connection.execute_batch("PRAGMA synchronous = NORMAL")?;
    Ok(())
}

fn migrate(connection: &mut Connection) -> Result<(), CoreError> {
    let current: i32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let supported = MIGRATIONS.last().map_or(0, |migration| migration.0);
    if current > supported {
        return Err(CoreError::UnsupportedSchemaVersion {
            found: current,
            supported,
        });
    }

    for (version, sql) in MIGRATIONS {
        if *version <= current {
            continue;
        }
        // The write lock is taken before the version is re-read, so two connections racing to
        // migrate the same file serialise here and the loser sees the winner's version instead
        // of failing on a duplicate column.
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: i32 = transaction.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if *version <= current {
            transaction.commit()?;
            continue;
        }
        // The embedded migration also sets user_version so the schema remains understandable when
        // inspected manually. Repeating the constant here covers future migrations that omit it.
        transaction.execute_batch(sql)?;
        transaction.execute_batch(&format!("PRAGMA user_version = {version}"))?;
        transaction.commit()?;
    }
    Ok(())
}
