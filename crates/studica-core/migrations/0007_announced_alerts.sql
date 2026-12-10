PRAGMA user_version = 7;

-- What the app already told the person, so a deadline reminder, a new-grade notice or a weekly
-- preview is never shown twice. `kind` is `deadline`, `grade` or `weekly`; `item_key` identifies
-- the item and stage (see `src/alerts.rs`). Grade keys hold the subject and grade label, which is
-- personal data like the `grades` table itself: never logged, and removed by `Cache::purge` on
-- sign-out and by `Cache::clear_work` on Microsoft sign-out. Deadline and weekly rows are pruned
-- by retention; grade rows are kept for as long as the grades are, since dropping one would make
-- it look new.
CREATE TABLE IF NOT EXISTS announced (
    kind TEXT NOT NULL,
    item_key TEXT NOT NULL,
    announced_at TEXT NOT NULL,
    PRIMARY KEY (kind, item_key)
) WITHOUT ROWID;
