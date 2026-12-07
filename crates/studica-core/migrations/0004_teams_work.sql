PRAGMA user_version = 4;

-- Assignments and homework from the Studica Teams surface. The payload is the domain struct as
-- JSON (see `src/model.rs`); the columns are the fields the UI sorts/filters by. Values are
-- personal-ish (titles, class names) and are never logged. Every sync replaces the tables
-- wholesale, so there is no retention policy here beyond `Cache::purge` on sign-out.
CREATE TABLE IF NOT EXISTS assignments (
    assignment_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    assignment_id TEXT NOT NULL UNIQUE,
    due_date TEXT NOT NULL,
    payload TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS assignments_due_date_idx
    ON assignments (due_date);

CREATE TABLE IF NOT EXISTS homeworks (
    homework_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    homework_id TEXT NOT NULL UNIQUE,
    lesson_id TEXT,
    due_date TEXT,
    payload TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS homeworks_lesson_id_idx
    ON homeworks (lesson_id);
