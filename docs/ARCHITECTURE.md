# Architecture

## Project structure

> Status: early implementation. The workspace builds and its offline tests pass. The Studica schedule API,
> KMD OAuth2 and the MitID-route login chain (Studica -> KMD identity -> Unilogin -> NemLog-in -> MitID) are
> mapped from sanitized captures and implemented. The desktop app wires the real login, token refresh and
> Studica schedule source, with replayed fixtures and loopback mocks covering the full chain. A live owner
> run completed MitID approval, SRP/verify, finalization, SAML return, state validation and the KMD OAuth
> token exchange; the post-exchange session bootstrap is still being verified. `LECTICA_DEMO=1` keeps the
> deterministic demo source and scripted login for demos and tests.
> Update the "Current contents" column as files land. Rows marked *Planned* are paths the specs name that do not exist yet.

| Path | Purpose | Current contents |
| --- | --- | --- |
| `README.md` | Project intro, in English and Danish, with links to the docs below | Includes Ubuntu build, desktop service, and AppImage runtime requirements and headless snapshot prerequisites |
| `AGENTS.md` | Rules for AI coding agents: crate boundaries, constraints, commands, conventions | Written |
| `CHANGELOG.md` | Release history | Keep a Changelog format; maintained with user-visible changes and contributor-relevant improvements |
| `LICENSE` | GPL-3.0, covering the app (`lectica`, `studica-core`) and, for now, `mitid-auth` | Standard GPL-3.0 text |
| `CODE_OF_CONDUCT.md` | Contributor Covenant Code of Conduct, version 2.1, with a Lectica enforcement contact | Written |
| `.gitignore` | Ignore rules: Rust build output, release artifacts in `dist/`, agent planning files, `*.har`, `*.db`, `.env`, Python bytecode | Written |
| `.github/CONTRIBUTING.md` | Contributor guide: ground rules, checks, conventions, architecture-doc rule, guidance for AI coding agents (point them at `AGENTS.md`) | Includes Ubuntu build, desktop runtime services (tray, notifications, Secret Service, XDG autostart), AppImage runtime, headless snapshot setup, optional `cargo deny` pre-PR check, and a pointer to the `fake-studica` guide |
| `.github/SECURITY.md` | Security policy: supported versions, private vulnerability reporting methods, in- and out-of-scope reports, response expectations | Written |
| `.github/ISSUE_TEMPLATE/` | GitHub issue forms for bug reports, feature requests, and Studica API change reports; configuration disables blank issues and links to private security reporting | `bug_report.yml`, `feature_request.yml`, `studica_api_change.yml`, `config.yml` |
| `.github/PULL_REQUEST_TEMPLATE.md` | Pull request checklist for required gates, architecture updates, commit convention, and data privacy | Written |
| `Cargo.toml` | Workspace root: members, shared `[workspace.dependencies]`, Rune pin and its `[patch.crates-io]` block, workspace lints | Six members: the four crates plus the `tools/fake-studica` dev server and the opt-in `tools/mitid-pp-probe` CLI; `default-members` excludes `lectica` and `mitid-pp-probe` so plain `cargo check`/`test` skip the Rune build and the probe; `exclude` keeps `crates/mitid-auth/fuzz` standalone |
| `Cargo.lock` | Locked dependency graph | Generated |
| `rust-toolchain.toml` | Toolchain pin | Rust 1.99.1, the toolchain the pinned Rune revision builds with |
| `clippy.toml` | Clippy config | Allows `unwrap`/`expect` in tests only; the workspace warns on them elsewhere |
| `deny.toml` | `cargo-deny` supply-chain policy | RustSec advisories (`unmaintained = "all"`, four pinned-Rune unmaintained ignores with review dates), GPL-3.0-compatible licences, duplicate-version warnings, crates.io + pinned Rune git sources only |
| `docs/ARCHITECTURE.md` | Source of truth for the repository's current state (this file) | Project structure, dependencies, per-crate contents |
| `docs/screenshots/linux-week.png`, `docs/screenshots/linux-detail.png` | Ubuntu verification screenshots | The `week` and `detail` demo scenes, rendered at scale 1 with Mesa software Vulkan |
| `docs/DEVELOPING.md` | Local development guide for `fake-studica`: CLI flags, control endpoints, wire-shape notes, end-to-end tests | Written |
| `docs/IDEA.md` | Product spec and the project's only roadmap: problem, vision, principles, v1.0 / v1.1+ features, open risks | Written |
| `docs/RELEASING.md` | Release checklist: gates, version bump, changelog, build, package, smoke test, tag, GitHub release with checksums | Windows and Linux AppImage build and smoke checks, including the Linux offline desktop integration |
| `docs/DEPENDENCIES.md` | Dependency and supply-chain audit report | Per-crate licence summary (incl. `studica-api` no-copyleft check), RustSec advisory triage, Rune pin verification, re-run commands, recommended `Cargo.toml`/`Cargo.lock` updates |
| `docs/USER_GUIDE.md` | End-user guide and privacy notice in English and Danish: features, installation, MitID login, local storage and retention, sign-out, notifications, autostart, troubleshooting and data-flow statement | Written; verified against the current app, OS paths, installer and cache retention rules |
| `docs/DESIGN.md` | UI and visual design spec: tokens, themes, dashboard widgets, share configs, views, tray, shortcuts; follows IDEA.md's release targets | Written (draft) |
| `docs/research/STUDICA_API.md` | Notes from reverse-engineering the Studica API | Capture procedure with verification and redacted type interpretation, auth model (KMD OAuth2 code + PKCE, bearer + school-code headers), mapped endpoints, Lectica's school/student bootstrap selection and its remaining ambiguity, unmapped areas (assignments, absence overview, refresh-token lifetime), fixture commands |
| `docs/research/MITID_PROTOCOL.md` | MitID protocol as implemented in `mitid-auth`: the 28-hop login chain, steps, sources and licences, what the capture verified, what still needs a live test | Written |
| `crates/mitid-auth/` | Pure-HTTP MitID login (SRP-6a, two-frame QR, code app) and the Studica login hop chain through KMD, Unilogin and NemLog-in. No UI | See below |
| `crates/studica-api/` | Async Studica client, KMD OAuth2 client and typed DTOs (MIT, `LICENSE` in the crate) | See below |
| `crates/studica-core/` | Schedule domain model, RFC 5545 calendar exporter, diff engine, notification coalescing, SQLite cache, poller, Studica schedule source | See below |
| `crates/lectica/` | Rune desktop app | Real and demo backends, UI, background runtime and OS plumbing; see below |
| `crates/lectica/src/config/` | Theme, dashboard and share-code parsing and clamping (v1.1+) | *Planned* |
| `tools/fake-studica/` | Local loopback fake of the full KMD OAuth2, SAML, Unilogin, NemLog-in, MitID (SRP-6a + QR/poll + AES-GCM) and Studica API surface (GPL-3.0-only, because it links `mitid-auth`). Development and test helper only: no crate depends on it, so it never ships in the app binary | See below |
| `assets/fonts/` | Bundled fonts | Empty (Rune's embedded Inter) |
| `assets/icons/` | App and tray icons | `lectica.svg` source, PNGs 16-512 px and multi-size `lectica.ico`; `tray-idle`/`tray-alert` SVGs and 16/20/24/32 px PNGs. Generated by `packaging/windows/make_icons.py`; the app still draws its tray icons in code |
| `packaging/windows/` | Windows packaging | `lectica.nsi` (per-user NSIS installer under `%LOCALAPPDATA%\Programs\Lectica`, Start-menu shortcut, uninstaller, no autostart), `package.py` (builds the installer and a portable zip), `make_icons.py`, a draft `build.rs` for the exe icon and version resource (not yet wired into `crates/lectica`), `README.md` |
| `packaging/linux/` | Linux AppImage packaging | `package.py` builds the locked release with `rune/tooling`, validates the AppDir with appstreamcli, and packages it with appimagetool. `dk.lectica.app.desktop` and `dk.lectica.app.metainfo.xml` provide launcher and AppStream metadata using the existing app icons. |
| `fixtures/` | Anonymised offline JSON fixtures for API tests | `README.md` (rules), `session-plan.json`, `calendar-events-plan.json`, `published-exams-for-student.json`, `published-exams-for-room.json`, `session-plan-custom-title.json`, `employee-names.json`, `room-designations.json`, `school-hour-entry-times.json`, `authorization-claims.json`, `available-schools.json`, `student-profile.json`; ids hashed consistently so they join |
| `scripts/har_tool.py` | Python 3.11+ stdlib HAR sanitizer, verifier, inventory and fixture extractor | Sanitization strips private HAR metadata, scrubs multipart uploads, URL credentials, cookie names and values, and preserves redacted JSON shape and leaf types. Name fields are pseudonymised in full. `verify` checks for residual secrets and personal data with counts and paths, requiring a decodable JSON header for JWT findings. `inventory` shows redacted types. `fixture` anonymises response bodies and supports record and join filters. Writes to a git working tree require `--allow-repo`.. Bodies are parsed as form pairs only when the whole body matches the URL-encoded pair shape or the Content-Type says so, keeping HTML and script bodies on the embedded-secret cleaners |
| `scripts/tests/` | `unittest` suite for `har_tool.py` | Synthetic file and in-memory captures cover private metadata, multipart redaction, type-preserving inventory, verification diagnostics and large bodies, name pseudonyms with explicit PII terms, SVG versus JWT detection, and fixture extraction. |
| `tools/mitid-pp-probe/` | Opt-in CLI that drives `mitid-auth`'s public `MitIdClient` API against MitID's pre-production environment (`pp.mitid.dk`) to catch core-client protocol drift | See below |

User configuration (`themes/*.toml`, `dashboard.toml`, both v1.1+) lives in the OS config directory, not in the repository: `%APPDATA%\lectica\` on Windows, `~/.config/lectica/` on Linux and macOS.

## Dependencies

All versions are declared once in the root `Cargo.toml` and inherited with `workspace = true`.

| Crate | Depends on |
| --- | --- |
| `mitid-auth` | `thiserror`, `serde`, `serde_json`, `reqwest` (rustls, cookies), `url`, `rand`, `tracing`, `sha2`, `hmac`, `aes-gcm`, `num-bigint`, `base64`, `hex`, `qrcode`, `html5gum` (HTML form parsing); dev: `tokio`, `proptest` |
| `studica-api` | `thiserror`, `serde`, `serde_json`, `reqwest`, `url`, `tracing`, `httpdate`, `zeroize`, `base64`, `rand`, `sha2` (PKCE), `jiff`, `uuid` (correlation ids); dev: `wiremock`, `tokio` |
| `studica-core` | `studica-api`, `thiserror`, `serde`, `serde_json`, `jiff`, `sha2`, `rusqlite` (bundled SQLite), `tokio`, `rand`, `tracing`; dev: `wiremock`, `proptest` |
| `lectica` | `studica-core`, `studica-api`, `mitid-auth`, `jiff`, `rune`, `rune-notify` and `rune-i18n` (git, pinned rev; nine `[patch.crates-io]` entries at the same rev), `serde`, `serde_json`, `thiserror`, `toml`, `url`, `directories`, `tokio`, `tracing`, `tracing-subscriber`, `rand`, `tempfile`; build: `rune-i18n` (`codegen`), `serde_json` (catalog key constants); dev: `wiremock`, `num-bigint` |
| `fake-studica` | `mitid-auth`, `axum`, `hyper`, `hyper-util`, `tower`, `tokio`, `rcgen`, `rustls`, `tokio-rustls`, `serde`, `serde_json`, `thiserror`, `jiff`, `url`, `uuid`, `rand`, `sha2`, `aes-gcm`, `num-bigint`, `base64`, `hex`, `tracing`, `tracing-subscriber`; dev: `reqwest`, `studica-api`, `studica-core` |
| `mitid-pp-probe` | `mitid-auth`, `base64`, `reqwest`, `serde`, `serde_json`, `thiserror`, `tokio`, `url`; dev: `wiremock`, `num-bigint`, `sha2`, `hex`, `aes-gcm` |

Tray, credentials, autostart and single-instance use Rune's built-in APIs and toasts use `rune-notify`, instead of `tray-icon`, `keyring`, `auto-launch` and `notify-rust`: they plug into Rune's event loop (Windows tray icons need the message pump Rune owns) and have in-memory backends for headless runs and tests.

On Linux, Rune uses XDG autostart for native builds. Tray visibility depends on the desktop's
StatusNotifierItem host, notifications on the desktop notification service or sandbox portal,
and credential storage on Secret Service. Headless scene capture bypasses the desktop
integrations and uses Vulkan; Mesa's software Vulkan driver is enough on Ubuntu. The
[contributing guide](../.github/CONTRIBUTING.md#setting-up) lists the build and runtime packages.

## `mitid-auth`

Implemented from public, MIT-licensed reverse-engineering references (listed in `docs/research/MITID_PROTOCOL.md`) and corrected against sanitized live captures of the MitID route; a live owner run reached a successful KMD OAuth token exchange.

| File | Contents |
| --- | --- |
| `src/api.rs` | Every MitID endpoint path and wire DTO; broker-supplied API origins restricted to HTTPS hosts on the `mitid.dk` domain boundary, alternate poll hosts allowed within that domain, same-origin custom endpoints for offline tests; DTOs tolerate explicit JSON `null`s; `redirect_is_bot_challenge` checks 3xx `Location` headers for the STIL bot check |
| `src/srp.rs` | MitID's 4096-bit SRP-6a variant (`SrpClient`), including its decimal/hex encodings and server-proof check |
| `src/crypto.rs` | App-response password derivation, flow-value HMAC, AES-256-GCM signature encryption |
| `src/qr.rs` | Two-frame QR payloads from the channel binding value, and `QrMatrix` bit matrices for the UI to draw |
| `src/flow.rs` | Caller-driven `MitIdClient::begin -> poll -> finish` state machine (`AppChallenge`, public `CodeAppChallenge::new` with redacted `Debug`, `PollOutcome`); a transient poll failure yields up to two short-delay retries with the same ticket and update count |
| `src/transport.rs` | `HttpTransport` trait and the cookie-keeping `ReqwestTransport`: manual redirects, form posts, response `Location`, 10 s connect / 30 s request timeouts (60 s long-poll override), typed stalls, streamed body caps (8 MiB JSON, 2 MiB HTML), configurable desktop-browser User-Agent |
| `src/studica.rs` | `StudicaLogin::{start, submit_username, poll, finish}`: drives the whole chain from a KMD authorize URL to `AuthorizationResponse { code, state }` (redacted `Debug`) without following the final redirect to Studica |
| `src/html.rs` | Auto-submit form extraction (action, method, hidden inputs) over `html5gum` |
| `src/broker.rs` | `BrokerParameters` (from NemLog-in's `Aux`), `UniloginBroker`, `AuthResult` |
| `src/error.rs` | `MitIdError`, including `BotChallenge` for STIL's `security-check.stil.dk`; schema and request-serialization errors carry a redacted `SchemaError` (class and position only) |
| `src/fuzzing.rs` | Feature-gated (`fuzzing`) entry points for the `cargo-fuzz` targets |
| `tests/` | Offline tests: SRP and crypto golden vectors, `proptest` SRP encoding round-trips (`srp_props.rs`), QR matrices, flow with a mocked transport (including alternate MitID hosts and same-ticket retries), broker parsing, origin/poll rejection, stalled-loopback timeout and body caps, desktop UA defaults/overrides, and `studica_login.rs` replaying a synthetic 29-request chain (`tests/fixtures/`) including cancel, bot-check and unexpected-page errors |
| `fuzz/` | Standalone `cargo-fuzz` crate (excluded from the workspace) with `html_forms`, `broker_aux`, and `mitid_dtos` targets and synthetic seed corpora |

## `studica-api`

Endpoints and field names live only under `src/models/`; see `docs/research/STUDICA_API.md`.

| File | Contents |
| --- | --- |
| `src/auth.rs` | KMD OAuth2: `OAuthConfig::studica`, `OAuthClient::{authorize_request, exchange_code, refresh}`, `PkceVerifier` (S256), `TokenSet` (redacted); `invalid_grant` on refresh -> `AuthError::RefreshTokenExpired`; connect/request timeouts and an 8 MiB token-response cap. ID tokens are not consumed, so nonce verification is documented as a prerequisite for any future ID-token use |
| `src/client.rs` | `ClientConfig` (with `with_school_code`), `StudicaClient::{new, send_json, send_json_with_body, set_session, session}` plus typed calls (`available_schools`, `authorization_claims`, `student_profile_for_student`, `session_plan`, `employee_names`, `school_hour_entry_times`, `room_designations`). Sends `X-Selected-SchoolCode` and a fresh `X-Correlation-Id` per request. Maps 401/403, auth redirects and HTML-instead-of-JSON to `Unauthorized`, 429 to `RateLimited` (both `Retry-After` forms), decode failures to `SchemaChanged`. Follows no redirects, retries nothing, streams JSON into an 8 MiB cap; `calendar_events_plan`, `published_exams_for_student`, `published_exams_for_room` |
| `src/session.rs` | `Session`: cookies and/or bearer token; redacted `Debug`, no `Display`, zeroized on drop. `SecretString` and `scrub_bytes` cover the app's owned refresh-token copies and serialization buffers |
| `src/error.rs` | `ApiError` (`Unauthorized`, `RateLimited`, `SchemaChanged` with a redacted `DecodeError`, `ResponseTooLarge`, `Http`, `Network`) |
| `src/models/` | `Endpoint` descriptor and `render_path`; DTOs in `auth`, `permission`, `student`, `schedule`, `administration`, with `temporal` date/time parsing and `null_default` for explicit JSON `null`s on optional fields; raw token `Debug` is redacted; `test_double` exists only under `cfg(test)`. `exams` holds the XPRS published-exam DTOs and `administration` the `CalendarEventsPlan` DTO; `temporal::deserialize_timestamp` parses UTC timestamps |
| `src/tests.rs`, `tests/` | `wiremock` tests for every status mapping, OAuth exchange/refresh, typed calls against `fixtures/`, schema-drift tolerance tests (`schema_drift.rs`) covering missing, `null`, and unknown fields for every model, and secrets staying out of `Debug` and error text |

## `studica-core`

| File | Contents |
| --- | --- |
| `src/model.rs` | Shared contract: `Lesson`, `LessonId`, `TimeRange`, `LessonStatus`, `ScheduleSnapshot`, `ScheduleEvent` (six variants), `Priority`. Times are Danish wall-clock `jiff::civil` values. The snapshot also carries parallel `calendar_events: Vec<CalendarEvent>` and `exams: Vec<Exam>` (`ExamActivity`, `ExamType`, `EvaluationForm`, `ExamActivityKind`; unknown wire values map to `Unknown`); `diff` ignores them |
| `src/calendar.rs` | Pure `to_ical` exporter with Europe/Copenhagen daylight-saving rules, hashed lesson UIDs, injected DTSTAMP, escaped and folded UTF-8 lines, and optional cancellation change events |
| `src/diff.rs` | `diff(prev, next) -> Vec<ScheduleEvent>`: pure, deterministic, compares only the overlap of the two snapshot windows; blank room/teacher values never count as changes |
| `src/notify.rs` | `coalesce(events, now) -> Vec<Notification>`: high-priority, still-relevant events grouped per day into one structured toast per day (`Content::Single` / `Content::Summary` with counts per kind and room-move details, `DayRelation` today/tomorrow/date). Language-free: the app renders the wording from its catalogs |
| `src/cache.rs` | `Cache` over SQLite (WAL, `busy_timeout`, incremental vacuum): snapshots by date window with presence markers (including empty snapshots), change log with seen flags and priority, last-sync time; daily retention (`prune` -> `PruneReport`: lessons 28 days back to 56 ahead, change log 90 days or newest 500, never unseen high-priority entries) and persisted employee/room/school-hour lookups with a 7-day TTL (values never logged); `purge` clears every user-data table on sign-out; file mode 0600 on Unix; `CoreError`. Calendar-event and exam tables with span-indexed window reads (`load_calendar_events`, `load_exams`), retention and purge; `covered_ranges` returns the previously fetched sub-ranges a poller may diff against. Every write transaction takes the IMMEDIATE lock up front and migrations re-check `user_version` inside it, so concurrent opens neither double-apply migrations nor fail on deferred write upgrades |
| `src/poller.rs` | `ScheduleSource` trait; baseline-aware `Poller` (a window's first snapshot emits no events/toasts), adaptive `base_interval` + jitter exposed as `PollOutcome::next_delay`, `pause(PauseReason)`/`resume`, exactly-once 401 pause, backoff, sync-now and wake triggers; runs `Cache::run_daily_maintenance` at most once a day after a successful sync. Each sync diffs only the days a previous fetch already covered, so the weekly window rollover neither floods additions nor suppresses changes in fetched-empty weeks |
| `src/studica_source.rs` | `StudicaSource::new(client, entity_id)` (in-memory lookups) or `with_cache(client, entity_id, cache)` (lookups persisted in SQLite): `ScheduleSource` over `SessionPlan`, resolving teachers, rooms and school-hour times into `Lesson`s; maps API errors to `SourceError`. Homework is not in the captured data, so `has_homework` is always false. Also syncs `CalendarEventsPlan` and `PublishedExamsForStudent` per window (exam rooms via the room lookups, subjects via the plan's subject courses, UTC activity times converted to Danish wall-clock time). Missing room ids are restored from the persisted cache on every poll and the room-table fetch is timestamped; in-memory lookups are dropped once older than the lookup TTL; malformed sessions are logged and skipped instead of failing the fetch |
| `migrations/0001_init.sql`, `0002_bounded_storage.sql`, `0003_calendar_exams.sql` | Initial schema; then change-log priority (backfilled) and lookup tables; then self-contained calendar-event and exam tables (`CREATE TABLE IF NOT EXISTS`, applies with or without 0002). Applied in order in an IMMEDIATE transaction, tracked with `PRAGMA user_version` |
| `tests/` | Offline tests for diff, notify, cache (retention edges, migration upgrade, lookup persistence, sign-out purge and Unix file modes), poller, `StudicaSource` (from `fixtures/`, incl. warm-cache restarts), and `proptest` property tests for `diff` and `coalesce` (`proptest_diff_notify.rs`) |

## `lectica`

| File | Contents |
| --- | --- |
| `src/main.rs` | Entry point: single instance, tray, toasts and backend start only for non-headless runs. Real mode is the default; `LECTICA_DEMO=1` selects demo mode and `LECTICA_DEMO_CHANGES=1` implies it. Real and demo use separate cache files with a debug log containing only the cache category |
| `src/app.rs` | App state, navigation, keyboard rules (`2`/`3`/`4`, Left/Right, `T`, `R`, Escape); `poll` drains backend events, applies startup session state, school selection and attempt-scoped login outcomes, and opens login on expiry/sign-out. `system_now` returns Danish wall-clock time; change entries carry a seen flag and the sidebar's unread dot clears when the Changes feed is viewed |
| `src/backend.rs` | One background thread and Tokio runtime owning `AppSource` (`Demo` or boxed `Real`), `Poller`, SQLite `Cache`, token store and shared settings. UI commands/events use channels plus a dedicated attempt-numbered login-cancellation channel. Runs the real login driver and silent session bootstrap; `DemoSource` serves the demo week (`LECTICA_DEMO_CHANGES=1` mutates it). Selects `cache.db` vs `cache-demo.db`, restricts the data directory on Unix, and purges disk + in-memory schedule state on sign-out. `read_snapshot` loads the whole fetch window; transient persistence failures reschedule polling; stale login cancels are drained before each login |
| `src/real.rs` | Real session controller and source: PKCE/`StudicaLogin` driver with constant-time state validation, ten-minute overall deadline, redacted hop diagnostics and detailed `LoginError` categories for protocol, token persistence, school discovery, claims, profile and schedule bootstrap. In-memory access tokens, zeroized refresh-token persistence and rotation, silent/near-expiry/401 refresh, school discovery and profile-verified student entity selection. `RealSource` delegates to core's `StudicaSource::with_cache` using a second SQLite connection; sign-out drops secrets and cached identity, and a non-secret marker blocks silent refresh after a failed credential deletion. `prepare` forces one refresh and retries an unauthorized bootstrap; the school choice stays unverified until the student profile confirms it; the login driver's cancel race ends at the token exchange, so a late cancel cannot strand a persisted session |
| `src/real/tests.rs` | Offline integration tests replaying `mitid-auth`'s synthetic chain and using loopback `wiremock` OAuth/Studica endpoints plus in-memory credentials: end-to-end schedule poll, state mismatch and error categories, cancellation, overall timeout, refresh/rotation/expiry, 401 retry, multiple schools, failed-delete marker, persisted-lookup restart and sign-out |
| `src/settings.rs` | `Settings` and atomic TOML persistence (`settings.toml` in the config dir; corrupt file falls back to defaults). Stores preferences and only non-secret school/student-entity IDs, never tokens or usernames; shared with the real source. Includes the `language` preference (`system` / `da` / `en`, `LanguagePref`; missing key loads as `system`) |
| `src/i18n.rs` | Message-catalog access (`rune-i18n`): the embedded catalog from `build.rs`, `APP_NAME` (the single app-name constant, passed to catalogs as `{{app}}`), compile-time key constants (`k`, `p`), `t`/`fmt`/`count` template helpers, localized weekday/month names, and `LanguagePref` -> locale resolution (System negotiates `system_languages()`) |
| `build.rs` | Compiles `i18n/` into the embedded `rune-i18n` catalog and generates the key constants (`OUT_DIR/keys.rs`, `plurals.rs`) from the source catalog |
| `i18n/` | Message catalogs: `locales.json` (locale list) and one flat JSON per locale per layer (`app/en.json` source/fallback, `app/da.json`). A new language is one more `<id>.json` plus one `locales.json` entry |
| `src/platform/` | `tray.rs` (next-class header, menu, alert icon; wording from the catalogs), `notify.rs` (renders `studica-core`'s structured notifications into localized toast titles/bodies plus one session-expired toast), `keyring.rs` (`TokenStore`: raw refresh-token chunks of at most 2,048 bytes plus a version/checksum/expiry header written last, legacy single-record reads, stale-chunk cleanup on overwrite/delete, redacted `Debug`, zeroized owned secrets and JSON buffers), `autostart.rs` (opt-in login item) |
| `src/timeline.rs` | ISO weeks, the auto-expanding hour axis, lane layout for overlapping lessons, change marks per lesson; localized weekday/month names, week/day titles and the spoken forms (`speakable`, `Marks::spoken`) through the catalogs. Change marks fold newest-wins (a later addition reinstates a cancelled lesson; cross-day shifts name their old day); `step_school_day` never loops |
| `src/demo.rs` | Fake demo week and change events covering all six variants; `monday_for` rolls the demo week forward once its last lesson is over, so demo data always has future lessons; the demo week also carries one calendar event and one exam |
| `src/scenes.rs` | Headless scenes: `week`, `day`, `detail`, `changes`, `assignments`, `expired`, `week-rail`, `settings`, `login-username`, `login-openapp`, `login-codeapp`, `login-qr`, `login-qr-b`, `login-approving`, `login-rejected`, `login-expired`, `login-botcheck`, `login-signing-in`, `login-school`. `LECTICA_LANG=da` (or `en`) forces the interface language of a headless render; without it scenes stay English |
| `src/ui/theme.rs` | Semantic dark-mode tokens and type scale; `install` applies the OS text-size setting as a layout zoom and makes Enter activate the focused control |
| `src/ui/shell.rs`, `widgets.rs` | Sidebar (collapsible to the 56 px rail, folded automatically below `shell::COMPACT_W`), top bar with a polite live region, landmarks, shared controls (one-Tab-stop segmented toggle with arrow keys, buttons, badges, icons) |
| `src/ui/schedule.rs`, `detail.rs` | Week grid (per-day headings and lesson lists for screen readers; compact rows below `schedule::NARROW_W`) and day view; lesson detail slide-over with focus moved in and restored on close |
| `src/ui/changes.rs`, `assignments.rs`, `settings.rs` | Change log; assignments empty state; Settings view (notifications, opt-in autostart, default week view, sign out, about) |
| `src/ui/login.rs`, `login_flow.rs` | MitID screens and state using `AppChallenge`/`CodeAppChallenge`/`PollOutcome`/`MitIdError` directly; real two-frame QR, signing-in progress and multi-school picker. Real outcomes are attempt-scoped so Cancel drops stale events; deterministic scripted flow and demo controls remain in demo mode |
| `src/ui/tests.rs`, `a11y_tests.rs` | `rune::Runtime` tests for navigation, keys, login states and the slide-over; accessibility tests for names, roles, states, focus order, landmarks, live regions, target sizes and text scaling |

Render a scene headless with `cargo run -p lectica -- --snap out.png --scene week --scale 1`. Headless scenes and tests always use deterministic demo state and never touch the OS credential store or network. Normal launches use the real backend; `LECTICA_DEMO=1` selects the demo source and scripted login. `RUST_LOG=lectica=debug` logs static login-hop names/hosts/statuses and schedule-sync outcome categories without credentials, identifiers, paths with session IDs, or query values.

## `fake-studica`

Standalone loopback fake of the full login chain and Studica API surface (`tools/fake-studica/`, GPL-3.0-only because it links `mitid-auth`). See `docs/DEVELOPING.md`.

| File | Contents |
| --- | --- |
| `src/lib.rs` | Axum router covering all 28 login hops, KMD OAuth2 token endpoint, Studica API, and `/_fake/*` controls; `spawn_http` and `spawn_https` server runners |
| `src/main.rs` | CLI binary (`--port`, `--tls`, `--tls-port`, `--cert-out`, `--approve-after`, `--manual`, `--current-week`, `--bot-check`) with interactive terminal controls |
| `src/state.rs` | Shared in-memory state (`FakeConfig`, `SharedState`, `RequestOrigin` supporting HTTP/1.1 `Host` and HTTP/2 `:authority`), mutable `StudicaData` loaded from `fixtures/` |
| `src/srp.rs` | Server side of MitID's 4096-bit SRP-6a variant, `flowValueProof` check, and AES-256-GCM signature verification reusing `mitid-auth`'s modulus and crypto helpers |
| `src/chain.rs` | KMD OAuth2 authorize/token endpoints (PKCE S256 verification, refresh rotation, `invalid_grant`), KMD idpproxy, Unilogin broker, and NemLog-in HTML/SAML hops |
| `src/mitid.rs` | MitID core-client-backend, code-app-auth (`init-auth`, SRP `init`/`prove`/`verify`), long-polling state notifier (`channel_validation_tqr` -> `channel_verified` -> `OK`), and finalization |
| `src/studica.rs` | Bearer-protected Studica API endpoints (`AvailableSchools`, `AuthorizationClaims`, `StudentProfileForStudent`, `SessionPlan`, `EmployeeNames`, `MultipleSchoolHourEntryStartAndEndTimes`, `RoomDesignations`, and empty `CalendarEventsPlan` / `PublishedExamsForStudent` lists) |
| `src/control.rs` | `/_fake/approve`, `/_fake/reject`, `/_fake/mutate?kind=cancel\|room\|time\|add`, `/_fake/bot-check`, `/_fake/expire-tokens` |
| `src/tls.rs` | Ephemeral RFC 5280 local root CA and signed server certificate (`rcgen` + `tokio-rustls`) covering all Studica/MitID hostnames plus `localhost` and `127.0.0.1` |
| `tests/end_to_end.rs` | Integration tests driving `mitid_auth::StudicaLogin` (real `ReqwestTransport`), `studica_api::auth::OAuthClient`, `studica_api::StudicaClient`, and `studica_core::StudicaSource` against live loopback instances |

## `mitid-pp-probe`

Opt-in developer CLI under `tools/mitid-pp-probe/` that exercises `mitid-auth`'s public `MitIdClient` API against MitID's public pre-production test environment (`https://pp.mitid.dk`) using caller-supplied fictitious test identities from environment variables. Never runs during `cargo test` and never contacts production MitID.

| File | Contents |
| --- | --- |
| `src/guard.rs` | `HostPolicy` (`PreprodOnly` hard-pinned to `https://pp.mitid.dk`, `LoopbackOnly` for offline tests) and `GuardedTransport<T>` wrapping `HttpTransport` with origin allowlist enforcement and redacted `StepTrace` recording (`redact_path`) |
| `src/bootstrap.rs` | `BootstrapMode` and `bootstrap`: obtains `BrokerParameters` via `pp.mitid.dk`'s `/mitid-administrative-idp/v1/initialize` (with optional guarded start-URL redirects) or from pre-bootstrapped `MITID_PP_AUX_B64` / `MITID_PP_SESSION_ID` + `MITID_PP_CLIENT_HASH` |
| `src/simulator.rs` | Unauthenticated Code App Simulator auto-approver (`auth-key` -> `pull` -> `perform-auth` -> `confirm`) over `GuardedTransport` using caller-supplied test identity UUID and simulator authenticator ID |
| `src/probe.rs` | `run_probe`: drives `MitIdClient::{with_endpoints, begin, poll, finish}` with optional concurrent simulator approval, returning a redacted `ProbeReport` or `ProbeFailure` with collected step traces |
| `src/error.rs` | Redacted `ProbeError` (`thiserror`) |
| `src/main.rs` | Opt-in CLI (`--no-approve`, `--json`, `--timeout`, `--help`), reading test identity values from `MITID_PP_*` env vars and enforcing `HostPolicy::PreprodOnly` |
| `tests/offline_probe.rs` | Offline `wiremock` integration tests: full end-to-end flow with real 4096-bit SRP-6a verification and AES-256-GCM signature decryption, concurrent simulator approval, production-origin and `pollUrl` escape blocking, schema-drift reporting, rejection handling, and secret-redaction checks |
| `README.md` | Usage instructions, env vars, safety guardrails, and published MitID / NemLog-in pre-production documentation citations |
