PRAGMA user_version = 6;

-- Older caches could retain an item's old row when it moved outside the fetched window.
-- The highest primary key is the most recently inserted copy.
DELETE FROM calendar_events
WHERE calendar_pk NOT IN (SELECT MAX(calendar_pk) FROM calendar_events GROUP BY event_id);
DELETE FROM exams
WHERE exam_pk NOT IN (SELECT MAX(exam_pk) FROM exams GROUP BY exam_id);

CREATE UNIQUE INDEX calendar_events_id_idx ON calendar_events (event_id);
CREATE UNIQUE INDEX exams_id_idx ON exams (exam_id);
