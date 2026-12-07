//! SQLite-backed schedule snapshots, change history and sync metadata.

use std::path::Path;

use jiff::civil::{Date, DateTime};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::{ScheduleEvent, ScheduleSnapshot};

const MIGRATIONS: &[(i32, &str)] = &[(1, include_str!("../migrations/0001_init.sql"))];
const LAST_SUCCESSFUL_SYNC_KEY: &str = "last_successful_sync";
const SNAPSHOT_WINDOW_KEY_PREFIX: &str = "snapshot_window:";

/// Errors produced by local persistence or civil-time conversion.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("civil date/time error: {0}")]
    Time(#[from] jiff::Error),
    #[error("invalid snapshot window: {from} is after {to}")]
    InvalidWindow { from: Date, to: Date },
    #[error("database schema version {found} is newer than supported version {supported}")]
    UnsupportedSchemaVersion { found: i32, supported: i32 },
    #[error("change-log limit does not fit SQLite's integer type")]
    InvalidLimit,
}

/// A typed change-log row stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeLogEntry {
    pub id: i64,
    pub detected_at: DateTime,
    pub event: ScheduleEvent,
    pub seen: bool,
}

/// Local Lectica state. It contains schedule data only; credentials never belong here.
pub struct Cache {
    connection: Connection,
}

impl Cache {
    /// Open or create a file-backed cache and apply all pending migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        Self::from_connection(Connection::open(path)?)
    }

    /// Open an isolated in-memory cache and apply all migrations.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut connection: Connection) -> Result<Self, CoreError> {
        migrate(&mut connection)?;
        Ok(Self { connection })
    }

    /// Replace all cached lessons in the snapshot's inclusive window.
    ///
    /// Lessons outside that window are ignored, and lessons in other cached windows are retained.
    pub fn save_snapshot(&self, snapshot: &ScheduleSnapshot) -> Result<(), CoreError> {
        validate_window(snapshot.from, snapshot.to)?;
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM lessons WHERE lesson_date BETWEEN ?1 AND ?2",
            params![snapshot.from.to_string(), snapshot.to.to_string()],
        )?;

        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO lessons (lesson_id, lesson_date, payload) VALUES (?1, ?2, ?3)",
            )?;
            for lesson in &snapshot.lessons {
                let date = lesson.time.date();
                if date < snapshot.from || date > snapshot.to {
                    continue;
                }
                statement.execute(params![
                    lesson.id.0,
                    date.to_string(),
                    serde_json::to_string(lesson)?,
                ])?;
            }
        }
        transaction.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![snapshot_window_key(snapshot.from, snapshot.to), "saved"],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Return whether this window was saved previously, including an empty snapshot.
    ///
    /// The lesson query also recognises non-empty snapshots written before window markers were
    /// introduced, so upgrading an existing cache does not create a new baseline.
    pub fn has_snapshot(&self, from: Date, to: Date) -> Result<bool, CoreError> {
        validate_window(from, to)?;
        let marked = self
            .connection
            .query_row(
                "SELECT value FROM sync_metadata WHERE key = ?1",
                params![snapshot_window_key(from, to)],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .is_some();
        if marked {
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
    pub fn load_snapshot(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, CoreError> {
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
        Ok(ScheduleSnapshot { from, to, lessons })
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

        let transaction = self.connection.unchecked_transaction()?;
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO change_events (detected_at, event_json) VALUES (?1, ?2)",
            )?;
            let detected_at = detected_at.to_string();
            for event in events {
                statement.execute(params![detected_at, serde_json::to_string(event)?])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Return newest change-log entries first, with insertion id breaking timestamp ties.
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
            entries.push(ChangeLogEntry {
                id,
                detected_at: detected_at.parse()?,
                event: serde_json::from_str(&event_json)?,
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
        let value = self
            .connection
            .query_row(
                "SELECT value FROM sync_metadata WHERE key = ?1",
                params![LAST_SUCCESSFUL_SYNC_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        value
            .map(|value| value.parse().map_err(CoreError::from))
            .transpose()
    }

    /// Record or replace the last fully successful schedule sync.
    pub fn set_last_successful_sync(&self, detected_at: DateTime) -> Result<(), CoreError> {
        self.connection.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![LAST_SUCCESSFUL_SYNC_KEY, detected_at.to_string()],
        )?;
        Ok(())
    }
}

fn snapshot_window_key(from: Date, to: Date) -> String {
    format!("{SNAPSHOT_WINDOW_KEY_PREFIX}{from}:{to}")
}

fn validate_window(from: Date, to: Date) -> Result<(), CoreError> {
    if from > to {
        Err(CoreError::InvalidWindow { from, to })
    } else {
        Ok(())
    }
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
        let transaction = connection.transaction()?;
        // The embedded migration also sets user_version so the schema remains understandable when
        // inspected manually. Repeating the constant here covers future migrations that omit it.
        transaction.execute_batch(sql)?;
        transaction.execute_batch(&format!("PRAGMA user_version = {version}"))?;
        transaction.commit()?;
    }
    Ok(())
}
