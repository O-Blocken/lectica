PRAGMA user_version = 5;

-- Absence and grades from the Studica Teams statistics call (StudentStatisticalAnalytics).
-- The payload is the domain struct as JSON (see `src/model.rs`). Values are personal data
-- (grades, teacher comments, absence rates) and are never logged. Every successful statistics
-- fetch replaces both tables wholesale, so there is no retention policy here beyond
-- `Cache::purge` on sign-out. A work sync whose statistics call failed leaves the tables as
-- they are, mirroring how homework flags survive work failures.
CREATE TABLE IF NOT EXISTS absence_summary (
    absence_pk INTEGER PRIMARY KEY CHECK (absence_pk = 1),
    payload TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS grades (
    grade_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL,
    given_date TEXT,
    payload TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS grades_subject_idx
    ON grades (subject);
