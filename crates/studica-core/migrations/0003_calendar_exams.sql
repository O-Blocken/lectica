PRAGMA user_version = 3;

-- School calendar events (assemblies, project days, exam periods) for the fetched windows.
-- The payload is the serialised `CalendarEvent` from `src/model.rs`; the span columns index the
-- inclusive whole-day range so a window query finds events that merely overlap it. This
-- migration only creates new tables, so it applies whether or not 0002 has been applied.
CREATE TABLE IF NOT EXISTS calendar_events (
    calendar_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL,
    start_date TEXT NOT NULL,
    end_date TEXT NOT NULL,
    payload TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS calendar_events_span_idx
    ON calendar_events (start_date, end_date);

-- Published exams for the fetched windows. `first_start`/`last_end` span every scheduled
-- activity (ISO dates), so a window query finds an exam whose schedule overlaps it. The
-- payload is the serialised `Exam` from `src/model.rs`, with room designations already
-- resolved. The same self-containment note as above applies.
CREATE TABLE IF NOT EXISTS exams (
    exam_pk INTEGER PRIMARY KEY AUTOINCREMENT,
    exam_id TEXT NOT NULL,
    first_start TEXT NOT NULL,
    last_end TEXT NOT NULL,
    payload TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS exams_span_idx
    ON exams (first_start, last_end);
