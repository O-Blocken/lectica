PRAGMA user_version = 2;

-- Change-log rows gain an explicit priority so retention can protect unseen high-priority changes
-- without parsing JSON in SQL. 0 = low, 1 = high, matching `Priority` in `src/model.rs`.
ALTER TABLE change_events ADD COLUMN priority INTEGER NOT NULL DEFAULT 0
    CHECK (priority IN (0, 1));

-- Backfill existing rows from the stored event. The variant name is the only key of the serialized
-- `ScheduleEvent`, and `json_type` returns NULL when it is absent, so low-priority rows stay 0.
UPDATE change_events SET priority = 1
WHERE json_type(event_json, '$.LessonCancelled') IS NOT NULL
   OR json_type(event_json, '$.RoomChanged') IS NOT NULL
   OR json_type(event_json, '$.TimeShifted') IS NOT NULL
   OR json_type(event_json, '$.LessonAdded') IS NOT NULL;

-- Persisted display lookups. Ids are Studica's opaque strings, stored unchanged; the payload is
-- personal-ish (teacher initials, room designations) and is never logged. `fetched_at` drives the
-- freshness check and the retention prune.
CREATE TABLE IF NOT EXISTS lookup_employees (
    id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    fetched_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS lookup_employees_fetched_at_idx
    ON lookup_employees (fetched_at);

CREATE TABLE IF NOT EXISTS lookup_rooms (
    id TEXT PRIMARY KEY,
    designation TEXT NOT NULL,
    fetched_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS lookup_rooms_fetched_at_idx
    ON lookup_rooms (fetched_at);

CREATE TABLE IF NOT EXISTS lookup_school_hours (
    id TEXT PRIMARY KEY,
    start_time TEXT NOT NULL,
    end_time TEXT NOT NULL,
    fetched_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS lookup_school_hours_fetched_at_idx
    ON lookup_school_hours (fetched_at);
