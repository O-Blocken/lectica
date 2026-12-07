# Architecture

## Project structure

> Status: early implementation. The workspace builds and its offline tests pass. `studica-core`, the
> MitID protocol core and a demo-data UI are implemented. The Studica API and the
> Studica -> Unilogin -> MitID redirect chain are not mapped yet, so nothing talks to Studica.
> Update the "Current contents" column as files land. Rows marked *Planned* are paths the specs name that do not exist yet.

| Path | Purpose | Current contents |
| --- | --- | --- |
| `README.md` | Project intro, in English and Danish, with links to the docs below | Written |
| `AGENTS.md` | Rules for AI coding agents: crate boundaries, constraints, commands, conventions | Written |
| `CHANGELOG.md` | Release history | Empty |
| `LICENSE` | GPL-3.0, covering the app (`lectica`, `studica-core`) and, for now, `mitid-auth` | Standard GPL-3.0 text |
| `.gitignore` | Ignore rules: Rust build output and agent planning files | Written |
| `.github/CONTRIBUTING.md` | Contributor guide: ground rules, checks, conventions, architecture-doc rule | Written |
| `.github/SECURITY.md` | Vulnerability reporting policy and scope | Written |
| `Cargo.toml` | Workspace root: members, shared `[workspace.dependencies]`, Rune pin and its `[patch.crates-io]` block, workspace lints | Four members; `default-members` excludes `lectica` so plain `cargo check`/`test` skip the Rune build |
| `Cargo.lock` | Locked dependency graph | Generated |
| `rust-toolchain.toml` | Toolchain pin | Rust 1.99.1, the toolchain the pinned Rune revision builds with |
| `clippy.toml` | Clippy config | Allows `unwrap`/`expect` in tests only; the workspace warns on them elsewhere |
| `docs/ARCHITECTURE.md` | Source of truth for the repository's current state (this file) | Project structure, dependencies, per-crate contents |
| `docs/IDEA.md` | Product spec and the project's only roadmap: problem, vision, principles, v1.0 / v1.1+ features, open risks | Written |
| `docs/DESIGN.md` | UI and visual design spec: tokens, themes, dashboard widgets, share configs, views, tray, shortcuts; follows IDEA.md's release targets | Written (draft) |
| `docs/research/STUDICA_API.md` | Notes from reverse-engineering the Studica API | Empty; waiting for the live capture |
| `docs/research/MITID_PROTOCOL.md` | MitID protocol as implemented in `mitid-auth`: steps, sources and licences, confidence per step, live-capture checklist | Written |
| `crates/mitid-auth/` | Pure-HTTP MitID login (SRP-6a, two-frame QR, code app) and the Unilogin broker boundary. No UI | See below |
| `crates/studica-api/` | Async Studica client and typed DTOs (MIT, `LICENSE` in the crate) | `ApiError` only; `src/models/` is empty until the API is mapped |
| `crates/studica-core/` | Schedule domain model, diff engine, notification coalescing, SQLite cache, poller | See below |
| `crates/lectica/` | Rune desktop app | Demo-data UI; see below |
| `crates/lectica/src/platform/` | OS plumbing: tray, notifications, keyring, autostart | Empty |
| `crates/lectica/src/config/` | Theme, dashboard and share-code parsing and clamping (v1.1+) | *Planned* |
| `assets/fonts/`, `assets/icons/` | Bundled fonts and app/tray icons | Empty (the UI uses Rune's embedded Inter and inline SVG icons) |
| `fixtures/` | Anonymised offline JSON fixtures for API tests | Empty |
| `scripts/` | Dev and helper scripts | Empty |

User configuration (`themes/*.toml`, `dashboard.toml`, both v1.1+) lives in the OS config directory, not in the repository: `%APPDATA%\lectica\` on Windows, `~/.config/lectica/` on Linux and macOS.

## Dependencies

All versions are declared once in the root `Cargo.toml` and inherited with `workspace = true`.

| Crate | Depends on |
| --- | --- |
| `mitid-auth` | `thiserror`, `serde`, `serde_json`, `reqwest` (rustls, cookies), `url`, `rand`, `tracing`, `sha2`, `hmac`, `aes-gcm`, `num-bigint`, `base64`, `hex`, `qrcode`; dev: `tokio` |
| `studica-api` | `thiserror`, `serde`, `serde_json` |
| `studica-core` | `studica-api`, `thiserror`, `serde`, `serde_json`, `jiff`, `rusqlite` (bundled SQLite), `tokio`, `rand`, `tracing` |
| `lectica` | `studica-core`, `jiff`, `rune` (git, pinned rev; nine `[patch.crates-io]` entries at the same rev) |

## `mitid-auth`

Implemented from public, MIT-licensed reverse-engineering references (listed in `docs/research/MITID_PROTOCOL.md`); not yet run against live MitID.

| File | Contents |
| --- | --- |
| `src/api.rs` | Every MitID endpoint path and wire DTO |
| `src/srp.rs` | MitID's 4096-bit SRP-6a variant (`SrpClient`), including its decimal/hex encodings and server-proof check |
| `src/crypto.rs` | App-response password derivation, flow-value HMAC, AES-256-GCM signature encryption |
| `src/qr.rs` | Two-frame QR payloads from the channel binding value, and `QrMatrix` bit matrices for the UI to draw |
| `src/flow.rs` | Caller-driven `MitIdClient::begin -> poll -> finish` state machine (`AppChallenge`, `PollOutcome`) |
| `src/transport.rs` | `HttpTransport` trait and the cookie-keeping `ReqwestTransport` |
| `src/broker.rs` | `BrokerParameters`, `UniloginBroker`, `AuthResult`: the unmapped Unilogin/Studica boundary (`TODO(api-mapping)`) |
| `src/error.rs` | `MitIdError`, including `BotChallenge` for STIL's `security-check.stil.dk` |
| `tests/` | Offline tests: SRP and crypto golden vectors, QR matrices, flow with a mocked transport, broker parsing |

## `studica-core`

| File | Contents |
| --- | --- |
| `src/model.rs` | Shared contract: `Lesson`, `LessonId`, `TimeRange`, `LessonStatus`, `ScheduleSnapshot`, `ScheduleEvent` (six variants), `Priority`. Times are Danish wall-clock `jiff::civil` values |
| `src/diff.rs` | `diff(prev, next) -> Vec<ScheduleEvent>`: pure, deterministic, compares only the overlap of the two snapshot windows |
| `src/notify.rs` | `coalesce(events, now) -> Vec<Notification>`: high-priority, still-relevant events grouped per day into single or summary toasts |
| `src/cache.rs` | `Cache` over SQLite: snapshots by date window, change log with seen flags, last-sync time; `CoreError` |
| `src/poller.rs` | `ScheduleSource` trait, adaptive `base_interval` + jitter, `Poller` (diff, cache, notify; pauses once on 401; backoff; sync-now and wake triggers) |
| `migrations/0001_init.sql` | Initial schema, applied in a transaction and tracked with `PRAGMA user_version` |
| `tests/` | Offline tests for diff, notify, cache and poller |

## `lectica`

| File | Contents |
| --- | --- |
| `src/main.rs` | Entry point |
| `src/app.rs` | App state, navigation, keyboard rules (`2`/`3`/`4`, Left/Right, `T`, `R`, Escape) |
| `src/timeline.rs` | ISO weeks, the auto-expanding hour axis, lane layout for overlapping lessons, change marks per lesson |
| `src/demo.rs` | Fake demo week, change events covering all six variants, fake QR matrix |
| `src/scenes.rs` | Headless scenes: `week`, `day`, `detail`, `changes`, `assignments`, `expired`, `login-username`, `login-qr`, `login-botcheck` |
| `src/ui/theme.rs` | Semantic dark-mode tokens and type scale |
| `src/ui/shell.rs`, `widgets.rs` | Sidebar, top bar, shared controls (segmented toggle, buttons, badges, icons) |
| `src/ui/schedule.rs`, `detail.rs` | Week grid and day view; lesson detail slide-over |
| `src/ui/changes.rs`, `assignments.rs`, `login.rs` | Change log; assignments empty state; MitID login (username, QR, bot-check banner) |
| `src/ui/tests.rs` | `rune::Runtime` tests for navigation, keys and the slide-over |

Render a scene headless with `cargo run -p lectica -- --snap out.png --scene week --scale 1`. The app is not wired to `studica-core`'s poller or to `mitid-auth` yet; every view shows demo data.
