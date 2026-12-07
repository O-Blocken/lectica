# Fixtures

Offline JSON fixtures for `studica-api` tests. Every file here is a **single anonymised API
response body** (bare JSON, no HAR wrapper) extracted from a live capture.

## Rules

1. **Anonymised data only — no exceptions.** Nothing in this directory may contain real
   student names, emails, CPR numbers, session tokens, cookies or any other secret or personal
   value. If in doubt, re-run the anonymiser or leave the fixture out.
2. **Produced with `scripts/har_tool.py`, not by hand.** Capture a HAR outside the repository
   (see `docs/research/STUDICA_API.md` for the capture procedure), sanitise it, then extract:

   ```bash
   python -I scripts/har_tool.py sanitize --pii '<your surname>' --pii '<school-domain-label>' raw.har sanitized.har
   python -I scripts/har_tool.py fixture sanitized.har --match '/api-programmes/SessionPlan$' --max-records 4 fixtures/session-plan.json --allow-repo
   ```

   The `fixture` subcommand refuses to write inside a git working tree without `--allow-repo`;
   pass that flag **only** for this final, already-anonymised extraction step.
3. **What the anonymiser guarantees** (so tests can rely on it):
   - free text (`description`, notes, comments and similar fields) -> same-length neutral
     `Lorem ipsum`; `title`, `customTitle` and subject-course names -> a fixed fake subject list;
   - person names -> fake Danish names (stable across runs); initials -> same-length `ABC`-style
     fakes; emails -> fake local parts on `example.invalid`; phone digits -> zeroes;
   - CPR-like numbers and secret-looking keys/values (tokens, codes, states, JWT-shaped or long
     base64/hex strings) -> neutral placeholders or `"REDACTED"`;
   - ids (numeric, UUID, string) -> hashed consistently: the same input id maps to the same
     output id across values and files;
   - dates/datetimes -> shifted by a fixed offset (21 days back), keeping format and local time;
   - room codes (`A1.12`, `2.003`, `B-12`) -> kept as-is; other designations -> neutral fakes;
   - school identifiers -> `<school-code>` and `School Example`.

   Schedule `sessionId` is the exception to stable source-ID mapping: the sanitized captures had
   already redacted it, so the tool creates a unique neutral placeholder at each record position.
   Its cross-response identity cannot be recovered. `--index`, `--all-matching`, `--max-records`
   and `--related-to` select and trim responses while retaining cross-fixture joins.
4. **Naming:** `<resource>-<scenario>.json`, lowercase kebab-case, e.g.
   `schedule-current-week.json`, `assignments-open.json`, `absence-summary.json`. Keep one
   response body per file so tests can load exactly the shape they need.
   Current files: `session-plan.json`, `session-plan-custom-title.json`, `student-profile.json`,
   `authorization-claims.json`, `available-schools.json`, `employee-names.json`,
   `room-designations.json`, `school-hour-entry-times.json`, `calendar-events-plan.json`
   (`CalendarEventsPlan`), `published-exams-for-student.json` (`PublishedExamsForStudent`) and
   `published-exams-for-room.json` (`PublishedExamsForRoom`). The exam-room fixture is a bare
   empty array: the capture never saw that endpoint return a record. The exam fixtures' room id
   lists are empty in the capture too, so tests that exercise room resolution build their join
   from `room-designations.json` ids in synthetic payloads.
5. **Stay honest to the schema.** Never edit fixture fields by hand to "improve" a test; the
   fixtures document what Studica actually returned. If the schema changes, capture again and
   re-extract — schema drift is a signal, not noise (`#[serde(default)]` in the models absorbs
   the small stuff).
6. **Before committing**, re-check the file for personal data and machine-specific paths
   (user home directories, workspace layouts), and for any of the values you saw in the raw
   capture.

## Teams fixtures (`teams-*.json`)

Response bodies of the Studica Teams surface (`studicamsteamapi.azurewebsites.net`), extracted
from the sanitized Teams capture with `scripts/har_tool.py fixture` (anonymised as above;
request classes carry the web app's literal single-quoted class ids on the wire only):

| File | Endpoint |
| --- | --- |
| `teams-student-assignments.json` | `POST /api/StudentAssignments` |
| `teams-calendars.json` | `POST /api/CalandersFunction` (homework window) |
| `teams-topics.json` | `POST /api/Topic` (`topicAssignmentsAndHomeworks` shape) |
| `teams-topics-list.json` | `POST /api/Topic` (bare array shape) |
| `teams-student-operation.json` | `POST /api/StudentOperation` (class bootstrap) |
| `teams-class-function.json` | `POST /api/ClassFunction` |
| `teams-statistics.json` | `POST /api/StudentStatisticalAnalytics` (grades + absence) |

The DTOs for these live under `crates/studica-api/src/models/teams/`; the schema notes are in
`docs/research/STUDICA_API.md`.
