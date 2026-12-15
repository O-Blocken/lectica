# Studica API research notes

> **Status: schedule/auth mapped from sanitized captures, not from public documentation.** Only
> sanitized copies of the school-portal and full-MitID captures were inspected. Shape probes
> printed key names, types, formats, enum-like values and joins, never lesson text or names.
> Tests use loopback mocks and anonymised fixtures, never live Studica.

`crates/studica-api` implements OAuth/token exchange, bearer requests and the typed calls below.
`crates/studica-core::StudicaSource` turns a student's `SessionPlan` into lessons. Assignments,
homework, absence and grades live on the separate Studica Teams surface, mapped below.

## Capture and sanitize

Raw HARs contain passwords, tokens and personal data. Keep them outside the repository and never
open them in an editor or paste them into chat. Firefox/LibreWolf: enable **Persist Logs** in the
Network gear menu; Chrome/Edge: enable **Preserve log**. Disable cache before login and do not
pause on debugger statements during MitID approval.

Capture (1) the full Studica -> KMD -> Unilogin -> NemLog-in -> MitID -> Studica login, following
[`MITID_PROTOCOL.md`](MITID_PROTOCOL.md), and (2) schedule browsing plus assignments and absence.
The current captures omit assignments and absence, so another capture is needed for those pages.

Run from the repository root, with `HAR` set to an outside-repo directory:

```bash
python -I scripts/har_tool.py sanitize \
  --pii '<your surname>' --pii '<your first name>' \
  --pii '<school-domain-label>' --pii '<school-IdP-name>' \
  HAR/login.har HAR/har-sanitized/login.har
python -I scripts/har_tool.py sanitize \
  --pii '<your surname>' --pii '<your first name>' \
  --pii '<school-domain-label>' --pii '<school-IdP-name>' \
  HAR/browse.har HAR/har-sanitized/browse.har
python -I scripts/har_tool.py verify \
  --pii '<your surname>' --pii '<your first name>' \
  --pii '<school-domain-label>' --pii '<school-IdP-name>' \
  HAR/har-sanitized/login.har
python -I scripts/har_tool.py verify \
  --pii '<your surname>' --pii '<your first name>' \
  --pii '<school-domain-label>' --pii '<school-IdP-name>' \
  HAR/har-sanitized/browse.har
python -I scripts/har_tool.py inventory HAR/har-sanitized/login.har
python -I scripts/har_tool.py inventory HAR/har-sanitized/browse.har
```

`sanitize` redacts cookie names and values, URL credentials, secret form fields, uploads,
emails and CPR-like values. It strips page titles, comments, connection metadata and browser
extensions from the HAR itself. JSON bodies retain container shape and record the original
scalar type at redacted leaves. For example, `inventory` shows `"<redacted object{value}>"`
when a secret field held an object with a string field named `value`.

Run `verify` with the same `--pii` terms before opening sanitized output, running `inventory`
or extracting fixtures. A nonzero exit means the tool found a possible leak or could not verify
the file. The report gives counts and key paths. Use it to update the sanitization and rerun
both commands on the private copies. Verification is heuristic. Keep raw HARs private and use
only verified, sanitized HARs as fixture inputs.

## OAuth2 and session mapping

The captured application is a public OAuth2 authorization-code + PKCE client at KMD AD FS.

| Item | Evidence / client behaviour |
| --- | --- |
| Authorize endpoint | `GET https://identity.kmd.dk/adfs/oauth2/authorize/` |
| Token endpoint | `POST https://identity.kmd.dk/adfs/oauth2/token/` |
| Public client ID | `ed38c47c-562e-4887-bd79-945ba90b22d5` (application ID, not a user/school ID) |
| Redirect URI / callback | `https://app.studica.dk/` then `https://app.studica.dk/?code&state` |
| Response type / scope | `code`; `openid allatclaims urn:KMD-Studica-api.prod/user_impersonation` |
| Resource | `urn:KMD-Studica-api.prod` |
| MitID route | `domain_hint=unilogin-idp-prod`; no `login_hint` on this route |
| Authorize parameters | `nonce`, `redirect_uri`, `scope`, `code_challenge`, `code_challenge_method`, `state`, `domain_hint`, `client_id`, `response_type` |
| Code-exchange form | `client_id`, `code`, `code_verifier`, `grant_type=authorization_code`, `redirect_uri` |
| Refresh form | Standard `grant_type=refresh_token`, `refresh_token`, `client_id`; no refresh request was captured |
| Token response | `access_token`, `expires_in=3600`, `id_token`, `refresh_token`, `refresh_token_expires_in`, `resource`, `scope`, `token_type` |
| Refresh-token lifetime | **Unknown.** The sanitizer redacted `refresh_token_expires_in`; the client parses a numeric string or number, otherwise stores no refresh expiry |
| PKCE | The client generates a 48-byte verifier and S256 SHA-256 challenge. The captured method value was redacted, so S256 is a client requirement, not a readable captured value |

The caller retains `AuthorizeRequest::state()` and `nonce()` and validates callback state.
`TokenSet::session()` creates the `Session` bearer used by `StudicaClient`. Refresh retains the old
refresh token if the provider omits a replacement. Refresh `invalid_grant` maps to
`AuthError::RefreshTokenExpired`, telling the app to run MitID again. Provider descriptions,
tokens and verifier/state/nonce values are absent from errors and `Debug` output. Raw token-response
`Debug` output redacts both token fields as well.

Lectica does not parse or rely on the returned ID token, so there is no nonce verification to
perform: API `AuthorizationClaims` plus `StudentProfileForStudent` establish application identity,
and PKCE + constant-time callback-state validation protect the code exchange. If an ID token is ever
consumed, its `nonce`, `iss`, `aud` and `exp` claims must be validated before any identity decision.
The nonce remains in the authorize request to preserve the observed OIDC wire shape.

### API request headers

| Header | Capture / implementation |
| --- | --- |
| `Authorization` | `Bearer <access_token>` on captured API calls |
| `X-Selected-SchoolCode` | Configured by `ClientConfig::with_school_code`; absent from pre-selection calls such as `AvailableSchools` |
| `X-Correlation-Id` | Present per API call; the client generates a fresh UUID v4 per request |
| Cookies | None sent to captured `app.studica.dk` API endpoints |
| CSRF on mutations | Not established; all implemented Studica operations are reads, including POST lookups |

## Endpoint table

All paths are on `app.studica.dk`. Unlisted behaviour is not invented.

| Method | Path | Purpose | Key parameters / body | Response shape | Typed call |
| --- | --- | --- | --- | --- | --- |
| GET | `/api-permission-management/DomainHint` | Pre-login domain lookup | `emailDomain` | `{hint, kmdIdentityDomainHint}` | Not implemented (school-portal route) |
| GET | `/api-permission-management/AvailableSchools` | List schools | None | `[{schoolCode, schoolName}]` | `available_schools` |
| GET | `/api-permission-management/AuthorizationClaims` | User roles/entity IDs | None | `{permissions, roles, schoolCode, subjectId, userRoles:[{entityId, roleName}]}` | `authorization_claims` |
| GET | `/api-students/StudentProfileForStudent` | Student profile | `studentId: UUID` | Profile; client keeps `id`, `schoolCode` | `student_profile_for_student` |
| GET | `/api-programmes/SessionPlan` | Sessions for entity/window | `startDate`, `endDate` (`YYYY-MM-DD`), `entityId: UUID`, `entityType=Student` (`Room` also captured) | `{sessions, subjectCourses, educationalProgrammes}` | `session_plan` |
| POST | `/api-school-administration/EmployeeNames` | Resolve teachers | `{employeeIds: [UUID]}` | `[{id, givenName, initials, surname}]` | `employee_names` |
| POST | `/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes` | Resolve timetable slots | `{schoolHourEntryIds: [UUID]}` | `[{schoolHourEntryId, startTime, endTime, module}]` | `school_hour_entry_times` |
| GET | `/api-school-administration/RoomDesignations` | Resolve rooms | None | `[{id, designation, departmentIds}]` | `room_designations` |
| GET | `/api-umo/SubjectsDetails` | Subject metadata | Repeated `subjectIds: UUID` | Subject detail array | Captured only; not needed for lesson names |
| GET/POST | `/api-programmes/GroupSummaries` | Group metadata | `groupEntityType`, repeated/array `groupIds` | `{matchedGroups, unmatchedParentGroups}` | Captured only; not needed for lesson names |
| GET | `/api-school-administration/CalendarEventsPlan` | Calendar events | `startDate`, `endDate`, `entityId`, `entityType` | `[{calendarEventId, entityId, startDate, endDate, title}]` | Captured only |
| GET | `/api-students/StudentJournalsForStudent` | Student journals | `studentId` | `[{journalId, studentJournalTypeId, createdAt, createdBy, studentRemark}]` | Captured only |
| POST | `/api-school-administration/StudentJournalTypesAndCategoriesNames` | Journal lookup names | `{studentJournalTypeIds, studentJournalTypeCategoryIds}` | `{studentJournalTypeNames, studentJournalTypeCategoryNames}` | Captured only |
| GET | `/api-xprs-basis/PublishedExamsForStudent` | Student exams | `studentId`, `fromDate`, `toDate` | Exams with activities, subject/course and room IDs | Captured only |
| GET | `/api-xprs-basis/PublishedExamsForRoom` | Room exams | `roomId`, `fromDate`, `toDate` | Exam array (empty in capture) | Captured only |

### Identifier relationships

Both captures agree on these joins (compared as booleans, without copying identifiers):

- `StudentProfileForStudent?studentId` equals the returned profile `id`.
- Student `SessionPlan?entityId` equals that profile `id` and one `userRoles[].entityId`.
- `AuthorizationClaims.subjectId` is **not** the student profile/schedule entity ID; do not use it
  as the student's `SessionPlan.entityId`.
- Profile `schoolCode` equals claims `schoolCode`.
- `roomIds` join `RoomDesignations.id`; `teacherIds` join `EmployeeNames.id`;
  `schoolHourEntryId` joins the school-hour lookup's `schoolHourEntryId`.
- `subjectCourseIds` join embedded `subjectCourses.id`; their `externalSubjectIds` join
  `SubjectsDetails.id` when optional subject metadata is needed.

## Session mapping decisions and evidence

### Lectica session bootstrap

The desktop app uses the mapped calls in this order: refresh the OAuth access token, call
`AvailableSchools` when no school is cached (one result is selected automatically; several require a
user choice), then call `AuthorizationClaims` and verify a student entity through
`StudentProfileForStudent`. Unique, nonblank `userRoles[].entityId` values are the only candidates;
`subjectId` is never used. A candidate is accepted only when the returned profile `id` equals it and
any returned profile `schoolCode` agrees with the selected school. Other 4xx responses allow the next
candidate to be tried; `401`/`403` remain session errors. The verified profile ID and school code are
cached as non-secret settings and cleared on sign-out.

The sanitized capture contains one unique role entity ID, so behavior for multiple distinct candidates
is not capture-verified. The defensive candidate loop above is the documented best path until a live
account establishes it; no alternate endpoint or role-name heuristic is invented.

### Time

Two disjoint encodings occur:

- Sessions without `schoolHourEntryId` carry `date: YYYY-MM-DD`, `startTime: HH:MM` and
  `endTime: HH:MM`.
- Sessions with `schoolHourEntryId` omit inline times. Its lookup returns `startTime`/`endTime` in
  the same `HH:MM` shape.

`studica-core` combines `date` with inline or looked-up local times as Europe/Copenhagen wall-clock
`jiff::civil::DateTime`. No UTC conversion applies: these are local values, not timestamps. Audit
fields such as `createdAt` are fractional-second `Z` timestamps, but they are not lesson times and
are not modelled. If both forms appear in a future response, inline wins. A missing/unresolvable
interval maps to `SourceError::Other`.

### Subject, cancellation and notes

Every captured session has a nonblank `title`; `customTitle` occurs on some regular lessons.
Regular sessions link embedded subject-course records, so `SubjectsDetails` and `GroupSummaries`
are not required to name the captured lessons. Lectica's display precedence is nonblank
`customTitle`, then nonblank `title`, then linked `subjectCourses.name`/`designation`. This is a
Lectica decision from observed fields, not a claim about Studica's own rendering.

`isCancelled` maps to `LessonStatus::Cancelled`; nonblank `description` maps to `Lesson.note`.
`absenceRegistered` is per-session data, not an absence overview. No homework/assignment field
occurs in any captured `SessionPlan`, so `Lesson.has_homework` is always `false`; that does **not**
prove the student has no homework.

### Errors and caching

`ApiError::Unauthorized` -> `SourceError::Unauthorized`; `RateLimited` -> `RateLimited`; network
and HTTP 5xx -> `Transient`; `SchemaChanged` and other HTTP statuses -> `Other`. Teacher, room and
school-hour lookups are cached across polls and only missing IDs are requested again. Unresolved
teacher/room display values are omitted rather than exposing IDs. Studica and OAuth JSON responses
are streamed into an 8 MiB buffer; exceeding it is a typed error, never an unbounded allocation.

The real source opens a second SQLite connection for those persisted lookups (WAL permits the
poller's writer and the lookup reader). Sign-out drops that source and purges lessons, change-log
entries, lookups and sync metadata before an empty snapshot replaces the UI's in-memory schedule.
Demo mode uses `cache-demo.db`, never the real `cache.db`, so demo fixtures cannot become a real
baseline. On Unix the data directory is mode 0700 and the database 0600. On Windows the files stay
under the per-user `%LOCALAPPDATA%` ACL; POSIX modes and extra ACL manipulation are neither needed
nor meaningful there.

## Fixtures and anonymisation

| Fixture | Contents |
| --- | --- |
| `session-plan.json` | Three student sessions: one inline-time, two school-hour, one cancellation |
| `session-plan-custom-title.json` | One school-hour session with `customTitle` |
| `employee-names.json` | The two teachers referenced by the main plan |
| `room-designations.json` | The room referenced by the main plan |
| `school-hour-entry-times.json` | The two referenced timetable slots |
| `authorization-claims.json` | One claims object with generic school placeholder |
| `available-schools.json` | One generic school |
| `student-profile.json` | One profile with pseudonymised personal fields |

The fixture command guarantees:

- free text (`description`, notes, comments and similar) -> same-length neutral `Lorem ipsum`;
- `title`, `customTitle` and subject-course names -> a fixed fake subject list;
- person names/initials -> stable fakes; emails -> `example.invalid`; phone digits -> zeroes;
- ordinary IDs -> deterministic hashes across commands/fixtures, preserving joins;
- dates -> a fixed 21-day shift; local times -> unchanged; room-shaped codes -> unchanged;
- school identifiers -> `<school-code>` and `School Example`;
- `--index` selects a repeated response, `--all-matching` combines array responses,
  `--max-records` trims records while retaining SessionPlan joins, and `--related-to` keeps only
  lookup rows referenced by another anonymised fixture.

**Limitation:** the sanitizer had already redacted schedule `sessionId` values. The fixture tool
creates unique neutral IDs for those positions; their cross-response identity cannot be recovered.
Other IDs retain deterministic joins. `sessionEntityType` and `sessionNorm`, also redacted by the
secret heuristic, become neutral `Session`/`Normal`.

These are the extraction commands used, with capture-specific terms replaced by placeholders. Set
`CAPTURE_DIR` to the outside-repo sanitized-HAR directory:

```bash
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/1-studica-login.har" --match '/api-programmes/SessionPlan$' --index 1 --max-records 3 fixtures/session-plan.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/1-studica-login.har" --match '/api-programmes/SessionPlan$' --index 2 --max-records 1 fixtures/session-plan-custom-title.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/1-studica-login.har" --match '/api-school-administration/EmployeeNames$' --all-matching --related-to fixtures/session-plan.json --max-records 8 fixtures/employee-names.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/1-studica-login.har" --match '/api-school-administration/RoomDesignations$' --related-to fixtures/session-plan.json --max-records 8 fixtures/room-designations.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/1-studica-login.har" --match '/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes$' --related-to fixtures/session-plan.json --max-records 8 fixtures/school-hour-entry-times.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/3-nemlogin-full.har" --match '/api-permission-management/AuthorizationClaims$' fixtures/authorization-claims.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/3-nemlogin-full.har" --match '/api-permission-management/AvailableSchools$' --max-records 1 fixtures/available-schools.json --allow-repo
python -I scripts/har_tool.py fixture --pii '<your surname>' --pii '<your first name>' --pii '<school-domain-label>' --pii '<school-IdP-name>' "$CAPTURE_DIR/3-nemlogin-full.har" --match '/api-students/StudentProfileForStudent$' --index 0 fixtures/student-profile.json --allow-repo
```

`--allow-repo` is only for final anonymised JSON, never HARs. Run the Python tests and leak checker
after extraction.

## Still unmapped / open questions

- Assignments, homework, topics, absence and grades: mapped from the Teams surface capture — see
  "Studica Teams surface" below.
- The school-portal side (`app.studica.dk`) has no absence overview: `absenceRegistered` alone is
  insufficient, and the per-session values are not summed anywhere in Lectica.
- Refresh-token lifetime and how often MitID is forced: value redacted; needs later observation.
- Live stale-session behaviour (401 versus login redirect): handled defensively, not observed.
- School-specific login variations beyond the captured MitID route: deferred by the v1.0 roadmap.
- `SubjectsDetails`, `GroupSummaries`, exams, journals and calendar events are inventoried but have
  no Lectica behaviour yet; add typed models only when a feature needs them.

## Studica Teams surface (Microsoft Teams app)

The assignments/homework data lives on a second surface, the Microsoft Teams Studica app, not on
`app.studica.dk`. It is captured in a separate sanitized HAR (`5-teams-studica-only.har`) and
mapped under `crates/studica-api/src/{models/teams,teams}/`. What is established from the capture
and a live owner probe (2026-12):

- **Auth:** Entra ID device-code flow (public client `1fec8e78-bce4-4aaf-ab1b-5451cc387264`,
  tenant `organizations`, scope `api://studicamsteamapp.azurewebsites.net/911c4b6d-…/.default
  openid profile offline_access`). Token polling handles `authorization_pending`, `slow_down`
  (+5 s), `expired_token`, `access_denied`/`authorization_declined`, and maps AADSTS families
  (53xxx Conditional Access, 50199) to a `Blocked` category without keeping the error text.
  Refresh via `grant_type=refresh_token`; `invalid_grant` means re-authentication.
- **Function key:** the public `x-functions-key` ships inside `main.<hash>.bundle.js`
  (unquoted `<script defer=defer src=…>` in `index.html`); it is the first of the two long string
  constants in the webpack module ending `…=Z("CopyTopic")`. Fetch it at runtime and re-fetch on
  401/403; never hard-code or commit it.
- **API:** `POST https://studicamsteamapi.azurewebsites.net/api/<Name>` with headers
  `Authorization: Bearer <token>`, `x-functions-key`, `schoolcode` (same school code the MitID
  side selected), `content-type: application/json`, `Origin: https://studicamsteamapp…`.
  Mapped endpoints: `StudentOperation` (class bootstrap; `entityId` is the fixed marker
  `Studily.Schedule`), `StudentAssignments` and `Topic` (multipart `params` + `file=null`; the
  `classIds` entries carry the web app's literal single quotes), `CalandersFunction`
  (homework per class; request echoes the class objects), `ClassFunction`,
  `StudentStatisticalAnalytics` (`classIds` is a comma-separated string of single-quoted ids),
  `GetNotifications`, `UpdateReadNotifications`, `FileViewer`, `LiteratureFunction`.
- **Timestamps** are UTC instants (`2026-08-27T10:00:00Z`, sometimes long fractional seconds);
  Lectica converts them to Danish wall-clock values. Assignment status is derived from the
  student's own hand-in group (grade present -> Graded, hand-in after due -> Late, hand-in ->
  HandedIn, else NotHandedIn); the numeric `assignmentStatus`/`groupHandinStatus` enums are not
  interpreted yet.
- **Statistics (`StudentStatisticalAnalytics`):** grades and absence for the student's classes.
  The request body is `ActionType` `"Get"`, `currentUserId`, `classIds` (one comma-separated
  string of single-quoted class ids, like `StudentAssignments`), `classStartDate` and
  `classEndDate`. The response carries top-level totals (`avgGrades`,
  `totalAbsensePercentage` (number or null), `totalAbsenseRegistrations`, `totalPartialAbsense`,
  `sumImmersionTime`), `studentStatsticalModels[]` (per class: `className`, `subject`,
  `avgGrades`, `handin`, `absences[]` with `absenceInPercent` (string), `absenceInHours`
  (string, `HH:MM`), `absenceRegistrations`, `partialAbsenceRegistrations`, `studentId`) and
  `studentGradeDetails[]` (per subject: `subjectName`, `subjectLevel`, `subjectCourseId`,
  `gradeDetails[]` + `gradesHistory[]` each with `grade` (string label), `date` (`YYYY-MM-DD`),
  `evaluationType` (number), `examType` (code string), `markTypeDescription`, `comment`).
  Values are personal data (grades, comments, absence); they are stored in the local cache and
  never logged. Mapping decisions and assumptions (all not live-verified):
  - The request range is the school-year bounds from `StudentOperation`'s `totalTerm[].startDate`
    / `endDate` (naive local date-times), sent as `YYYY-MM-DDTHH:MM:SSZ` day bounds like the
    other request bodies. What the web app actually sends here is not capture-verified.
  - `absenceInPercent` is treated as a percentage on a 0–100 scale (decimal comma or point,
    optional `%`); non-finite, unparsable and out-of-range values map to `None`. The anonymised
    fixture pseudonymised the string, so the scale is unverified. `absenceInHours` is an `HH:MM` duration, parsed to
    fractional hours. Unparsable values map to `None`, never guessed. The response has no total
    absence duration, so Lectica shows none instead of summing overlapping per-class values.
  - The grades payload has no class name and its `subjectCourseId` does **not** join
    `StudentStatsticalModels.studicaSubjectCourseId` (verified in the anonymised fixture, whose
    hashes preserve joins), so a grade's class label falls back to `subjectName`.
  - `examType` codes map to grade kinds using the public Danish grade-type code vocabulary
    (Studie+ / EASY code tables): `EKS` (eksamenskarakter) -> exam, `STA` (final
    standpunktskarakter = årskarakter) -> annual, `GST` (non-final gymnasial standpoint) and
    `TER` (terminskarakter) -> term, `ÅRS` (årskarakter) -> annual. Everything else (observed:
    `IPR`) stays "other" and the raw code is kept on the domain grade. `evaluationType` (0/1/2)
    and `markTypeDescription` are not interpreted.

- **Attachments:** assignments, hand-ins, homework and topics carry `attachments[]` with `id`,
  `fileName`, `url`, `createdAt`, `resourceType`, `size` (a fraction, unit unconfirmed) and
  flags (`isFileCopy`, `isAttachToCurriculum`, `isSecondaryMaterial`, `quickXorHash`). Folders
  are described by `{id, driveId, driveName, driveType}` objects (`topicDirectory`,
  `assignmentDirectory`), which suggests SharePoint/OneDrive drive items. Lectica keeps the id
  and file name of homework and assignment attachments and opens `url` in the browser only when
  it is an `https://` address; the address is held in memory, never cached or logged. The
  anonymised fixtures replace every `url`, so whether it opens directly in a browser signed in
  to the school account (rather than needing a Graph token or the web app's `FileViewer` call)
  is an assumption, not live-verified.

Not live-verified yet: the attachment `url` shape (see above), tolerance of reduced request bodies (empty `ClassIds`, fewer class-object
fields than the web app echoes), including the Lectica CalandersFunction request's omission of
`students` and `teachers`; this privacy-minimal shape is an implementation choice, not a confirmed
live contract. Also unverified are the exact meaning of the numeric hand-in
status enums, the exact `classStartDate`/`classEndDate` semantics and format the statistics
endpoint expects, and the scale of `absenceInPercent`. Fixtures: `fixtures/teams-*.json`
(see `fixtures/README.md`).
