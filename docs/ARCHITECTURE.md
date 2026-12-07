# Architecture

## Project structure

> Status: early implementation. The workspace builds and its offline tests pass. The Studica schedule API,
> KMD OAuth2 and the MitID-route login chain (Studica -> KMD identity -> Unilogin -> NemLog-in -> MitID) are
> mapped from sanitized captures and implemented, but tested only offline: no live login has run yet, and the
> desktop app still runs on its demo schedule source and scripted login.
> Update the "Current contents" column as files land. Rows marked *Planned* are paths the specs name that do not exist yet.

| Path | Purpose | Current contents |
| --- | --- | --- |
| `README.md` | Project intro, in English and Danish, with links to the docs below | Written |
| `AGENTS.md` | Rules for AI coding agents: crate boundaries, constraints, commands, conventions | Written |
| `CHANGELOG.md` | Release history | Empty |
| `LICENSE` | GPL-3.0, covering the app (`lectica`, `studica-core`) and, for now, `mitid-auth` | Standard GPL-3.0 text |
| `.gitignore` | Ignore rules: Rust build output, agent planning files, `*.har`, `*.db`, `.env`, Python bytecode | Written |
| `.github/CONTRIBUTING.md` | Contributor guide: ground rules, checks, conventions, architecture-doc rule, guidance for AI coding agents (point them at `AGENTS.md`) | Written |
| `.github/SECURITY.md` | Vulnerability reporting policy and scope | Written |
| `Cargo.toml` | Workspace root: members, shared `[workspace.dependencies]`, Rune pin and its `[patch.crates-io]` block, workspace lints | Four members; `default-members` excludes `lectica` so plain `cargo check`/`test` skip the Rune build |
| `Cargo.lock` | Locked dependency graph | Generated |
| `rust-toolchain.toml` | Toolchain pin | Rust 1.99.1, the toolchain the pinned Rune revision builds with |
| `clippy.toml` | Clippy config | Allows `unwrap`/`expect` in tests only; the workspace warns on them elsewhere |
| `docs/ARCHITECTURE.md` | Source of truth for the repository's current state (this file) | Project structure, dependencies, per-crate contents |
| `docs/IDEA.md` | Product spec and the project's only roadmap: problem, vision, principles, v1.0 / v1.1+ features, open risks | Written |
| `docs/DESIGN.md` | UI and visual design spec: tokens, themes, dashboard widgets, share configs, views, tray, shortcuts; follows IDEA.md's release targets | Written (draft) |
| `docs/research/STUDICA_API.md` | Notes from reverse-engineering the Studica API | Capture procedure, auth model (KMD OAuth2 code + PKCE, bearer + school-code headers), mapped endpoints, unmapped areas (assignments, absence overview, refresh-token lifetime), fixture commands |
| `docs/research/MITID_PROTOCOL.md` | MitID protocol as implemented in `mitid-auth`: the 28-hop login chain, steps, sources and licences, what the capture verified, what still needs a live test | Written |
| `crates/mitid-auth/` | Pure-HTTP MitID login (SRP-6a, two-frame QR, code app) and the Studica login hop chain through KMD, Unilogin and NemLog-in. No UI | See below |
| `crates/studica-api/` | Async Studica client, KMD OAuth2 client and typed DTOs (MIT, `LICENSE` in the crate) | See below |
| `crates/studica-core/` | Schedule domain model, diff engine, notification coalescing, SQLite cache, poller, Studica schedule source | See below |
| `crates/lectica/` | Rune desktop app | UI, background runtime and OS plumbing on a demo source; see below |
| `crates/lectica/src/config/` | Theme, dashboard and share-code parsing and clamping (v1.1+) | *Planned* |
| `assets/fonts/`, `assets/icons/` | Bundled fonts and app/tray icons | Empty (Rune's embedded Inter, inline SVG icons, tray icons drawn in code) |
| `fixtures/` | Anonymised offline JSON fixtures for API tests | `README.md` (rules), `session-plan.json`, `session-plan-custom-title.json`, `employee-names.json`, `room-designations.json`, `school-hour-entry-times.json`, `authorization-claims.json`, `available-schools.json`, `student-profile.json`; ids hashed consistently so they join |
| `scripts/har_tool.py` | Stdlib-only HAR tool: `sanitize` (redact secrets, including hidden-form and inline-script secrets, and personal data; `--pii TERM` for names or school ids the heuristics can't know), `inventory` (endpoint table and JSON key shapes), `fixture` (anonymised response bodies: free text replaced, ids hashed across fixtures; `--index`, `--all-matching`, `--max-records`, `--related-to`). Refuses to write into the repo without `--allow-repo` | Written |
| `scripts/tests/` | `unittest` suite for `har_tool.py` with a synthetic HAR (`synthetic.har.json`) | Written |

User configuration (`themes/*.toml`, `dashboard.toml`, both v1.1+) lives in the OS config directory, not in the repository: `%APPDATA%\lectica\` on Windows, `~/.config/lectica/` on Linux and macOS.

## Dependencies

All versions are declared once in the root `Cargo.toml` and inherited with `workspace = true`.

| Crate | Depends on |
| --- | --- |
| `mitid-auth` | `thiserror`, `serde`, `serde_json`, `reqwest` (rustls, cookies), `url`, `rand`, `tracing`, `sha2`, `hmac`, `aes-gcm`, `num-bigint`, `base64`, `hex`, `qrcode`, `html5gum` (HTML form parsing); dev: `tokio` |
| `studica-api` | `thiserror`, `serde`, `serde_json`, `reqwest`, `url`, `tracing`, `httpdate`, `zeroize`, `base64`, `rand`, `sha2` (PKCE), `jiff`, `uuid` (correlation ids); dev: `wiremock`, `tokio` |
| `studica-core` | `studica-api`, `thiserror`, `serde`, `serde_json`, `jiff`, `rusqlite` (bundled SQLite), `tokio`, `rand`, `tracing`; dev: `wiremock` |
| `lectica` | `studica-core`, `mitid-auth`, `jiff`, `rune` and `rune-notify` (git, pinned rev; nine `[patch.crates-io]` entries at the same rev), `serde`, `toml`, `directories`, `tokio`, `tracing`, `tracing-subscriber`, `rand`, `tempfile` |

Tray, credentials, autostart and single-instance use Rune's built-in APIs and toasts use `rune-notify`, instead of `tray-icon`, `keyring`, `auto-launch` and `notify-rust`: they plug into Rune's event loop (Windows tray icons need the message pump Rune owns) and have in-memory backends for headless runs and tests.

## `mitid-auth`

Implemented from public, MIT-licensed reverse-engineering references (listed in `docs/research/MITID_PROTOCOL.md`) and corrected against a sanitized live capture of the MitID route; not yet run against live MitID.

| File | Contents |
| --- | --- |
| `src/api.rs` | Every MitID endpoint path and wire DTO |
| `src/srp.rs` | MitID's 4096-bit SRP-6a variant (`SrpClient`), including its decimal/hex encodings and server-proof check |
| `src/crypto.rs` | App-response password derivation, flow-value HMAC, AES-256-GCM signature encryption |
| `src/qr.rs` | Two-frame QR payloads from the channel binding value, and `QrMatrix` bit matrices for the UI to draw |
| `src/flow.rs` | Caller-driven `MitIdClient::begin -> poll -> finish` state machine (`AppChallenge`, public `CodeAppChallenge::new` with redacted `Debug`, `PollOutcome`) |
| `src/transport.rs` | `HttpTransport` trait and the cookie-keeping `ReqwestTransport`: manual redirects, form posts, response `Location` |
| `src/studica.rs` | `StudicaLogin::{start, submit_username, poll, finish}`: drives the whole chain from a KMD authorize URL to `AuthorizationResponse { code, state }` (redacted `Debug`) without following the final redirect to Studica |
| `src/html.rs` | Auto-submit form extraction (action, method, hidden inputs) over `html5gum` |
| `src/broker.rs` | `BrokerParameters` (from NemLog-in's `Aux`), `UniloginBroker`, `AuthResult` |
| `src/error.rs` | `MitIdError`, including `BotChallenge` for STIL's `security-check.stil.dk` |
| `tests/` | Offline tests: SRP and crypto golden vectors, QR matrices, flow with a mocked transport, broker parsing, and `studica_login.rs` replaying a synthetic 29-request chain (`tests/fixtures/`) including cancel, bot-check and unexpected-page errors |

## `studica-api`

Endpoints and field names live only under `src/models/`; see `docs/research/STUDICA_API.md`.

| File | Contents |
| --- | --- |
| `src/auth.rs` | KMD OAuth2: `OAuthConfig::studica`, `OAuthClient::{authorize_request, exchange_code, refresh}`, `PkceVerifier` (S256), `TokenSet` (redacted); `invalid_grant` on refresh -> `AuthError::RefreshTokenExpired` |
| `src/client.rs` | `ClientConfig` (with `with_school_code`), `StudicaClient::{new, send_json, send_json_with_body, set_session, session}` plus typed calls (`available_schools`, `authorization_claims`, `student_profile_for_student`, `session_plan`, `employee_names`, `school_hour_entry_times`, `room_designations`). Sends `X-Selected-SchoolCode` and a fresh `X-Correlation-Id` per request. Maps 401/403, auth redirects and HTML-instead-of-JSON to `Unauthorized`, 429 to `RateLimited` (both `Retry-After` forms), decode failures to `SchemaChanged`. Follows no redirects, retries nothing |
| `src/session.rs` | `Session`: cookies and/or bearer token; redacted `Debug`, no `Display`, zeroized on drop |
| `src/error.rs` | `ApiError` (`Unauthorized`, `RateLimited`, `SchemaChanged` with a redacted `DecodeError`, `Http`, `Network`) |
| `src/models/` | `Endpoint` descriptor and `render_path`; DTOs in `auth`, `permission`, `student`, `schedule`, `administration`, with `temporal` date/time parsing; `test_double` exists only under `cfg(test)` |
| `src/tests.rs`, `tests/` | `wiremock` tests for every status mapping, OAuth exchange/refresh, typed calls against `fixtures/`, and secrets staying out of `Debug` and error text |

## `studica-core`

| File | Contents |
| --- | --- |
| `src/model.rs` | Shared contract: `Lesson`, `LessonId`, `TimeRange`, `LessonStatus`, `ScheduleSnapshot`, `ScheduleEvent` (six variants), `Priority`. Times are Danish wall-clock `jiff::civil` values |
| `src/diff.rs` | `diff(prev, next) -> Vec<ScheduleEvent>`: pure, deterministic, compares only the overlap of the two snapshot windows |
| `src/notify.rs` | `coalesce(events, now) -> Vec<Notification>`: high-priority, still-relevant events grouped per day into single or summary toasts |
| `src/cache.rs` | `Cache` over SQLite: snapshots by date window with presence markers (including empty snapshots), change log with seen flags, last-sync time; `CoreError` |
| `src/poller.rs` | `ScheduleSource` trait; baseline-aware `Poller` (a window's first snapshot emits no events/toasts), adaptive `base_interval` + jitter exposed as `PollOutcome::next_delay`, `pause(PauseReason)`/`resume`, exactly-once 401 pause, backoff, sync-now and wake triggers |
| `src/studica_source.rs` | `StudicaSource::new(client, entity_id)`: `ScheduleSource` over `SessionPlan`, resolving teachers, rooms and school-hour times (cached across polls) into `Lesson`s; maps API errors to `SourceError`. Homework is not in the captured data, so `has_homework` is always false |
| `migrations/0001_init.sql` | Initial schema, applied in a transaction and tracked with `PRAGMA user_version` |
| `tests/` | Offline tests for diff, notify, cache, poller and `StudicaSource` (from `fixtures/`) |

## `lectica`

| File | Contents |
| --- | --- |
| `src/main.rs` | Entry point: single instance, tray, toasts and the backend start only for real (non-headless) runs |
| `src/app.rs` | App state, navigation, keyboard rules (`2`/`3`/`4`, Left/Right, `T`, `R`, Escape); `poll` drains backend events |
| `src/backend.rs` | Background thread with a Tokio runtime owning the `ScheduleSource`, `Poller`, SQLite `Cache`, token store and settings saves; talks to the UI over channels and wakes Rune. Uses core baseline, scheduling and pause outcomes without duplicating them. `DemoSource` serves the demo week (`LECTICA_DEMO_CHANGES=1` mutates it every few polls) |
| `src/settings.rs` | `Settings` and its TOML persistence (`settings.toml` in the config dir; atomic save, corrupt file falls back to defaults) |
| `src/platform/` | `tray.rs` (next-class header, menu, alert icon), `notify.rs` (toasts, one session-expired toast), `keyring.rs` (`TokenStore`), `autostart.rs` (opt-in login item) |
| `src/timeline.rs` | ISO weeks, the auto-expanding hour axis, lane layout for overlapping lessons, change marks per lesson |
| `src/demo.rs` | Fake demo week and change events covering all six variants |
| `src/scenes.rs` | Headless scenes: `week`, `day`, `detail`, `changes`, `assignments`, `expired`, `week-rail`, `settings`, `login-username`, `login-openapp`, `login-codeapp`, `login-qr`, `login-qr-b`, `login-approving`, `login-rejected`, `login-expired`, `login-botcheck` |
| `src/ui/theme.rs` | Semantic dark-mode tokens and type scale |
| `src/ui/shell.rs`, `widgets.rs` | Sidebar (collapsible to the 56 px rail), top bar, shared controls (segmented toggle, buttons, badges, icons) |
| `src/ui/schedule.rs`, `detail.rs` | Week grid and day view; lesson detail slide-over |
| `src/ui/changes.rs`, `assignments.rs`, `settings.rs` | Change log; assignments empty state; Settings view (notifications, opt-in autostart, default week view, sign out, about) |
| `src/ui/login.rs`, `login_flow.rs` | MitID login screens and their state, using `mitid-auth`'s `AppChallenge`/`CodeAppChallenge`/`PollOutcome`/`MitIdError` directly; real two-frame QR from `QrFrames`; scripted demo flow, no network |
| `src/ui/tests.rs` | `rune::Runtime` tests for navigation, keys and the slide-over |

Render a scene headless with `cargo run -p lectica -- --snap out.png --scene week --scale 1`. The live app polls the demo source through `studica-core`; the login screens are not yet connected to `StudicaLogin`, and `StudicaSource` is not yet wired in.
