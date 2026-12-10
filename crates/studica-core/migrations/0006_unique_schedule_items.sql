PRAGMA user_version = 6;

-- Requires 0003's calendar/exam tables and runs after it in the ordered chain.
-- Older caches could retain an item's old row when it moved outside the fetched window.
-- For these pre-0006 rows only, the highest primary key is the most recently inserted copy.
-- Later upserts preserve the original key, so primary-key order is not a recency signal.
DELETE FROM calendar_events
WHERE calendar_pk NOT IN (SELECT MAX(calendar_pk) FROM calendar_events GROUP BY event_id);
DELETE FROM exams
WHERE exam_pk NOT IN (SELECT MAX(exam_pk) FROM exams GROUP BY exam_id);

CREATE UNIQUE INDEX IF NOT EXISTS calendar_events_id_idx ON calendar_events (event_id);
CREATE UNIQUE INDEX IF NOT EXISTS exams_id_idx ON exams (exam_id);
