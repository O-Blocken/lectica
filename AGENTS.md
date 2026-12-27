# AGENTS.md

Instructions for AI coding agents working on **Lectica** — an unofficial, local-first Studica desktop client written in Rust.

## Project Overview & Architecture

**[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) is the source of truth for the project's current state.** It describes the structure and contents of the repository well enough that you do not need to read the rest of the project to orient yourself. Read it first, and trust it. Its accuracy depends on every agent keeping it up to date (see Git Workflow).

Lectica is a Cargo workspace with four strictly separated crates, plus the thin Android wrapper `crates/lectica-android` and the MCP server `crates/lectica-mcp`:

- `crates/mitid-auth` — Pure-HTTP MitID (4096-bit SRP-6a + alternating QR frame stream) and Unilogin broker handshake. Zero UI dependencies.
- `crates/studica-api` — Async `reqwest` HTTP client and typed Studica DTOs. **MIT licensed.** Zero UI or database dependencies; must remain standalone and testable against offline JSON fixtures.
- `crates/studica-core` — Local SQLite cache (`rusqlite`), deterministic schedule diff engine, notification coalescing, and adaptive background poller.
- `crates/lectica` — Desktop binary and Android library using [Rune](https://github.com/anomalyco/rune) (native GPU UI with software renderer fallback) plus OS plumbing through Rune's built-in tray, credentials, login-item and single-instance APIs and `rune-notify` for toasts (they integrate with Rune's event loop; do not add `tray-icon`, `notify-rust`, `keyring` or `auto-launch`). Rune has no Android credential store or notifications: on Android only, `TokenStore` uses `android-native-keyring-store` (Android Keystore) and notifications go through the Kotlin host. See [`docs/ANDROID.md`](docs/ANDROID.md).
- `crates/lectica-android` — The `cdylib` the Android APK loads: JNI entry points and the Gradle-free Kotlin host. It is the only crate allowed `unsafe` (JNI exports only, each with a `SAFETY` comment). Build it with `nix develop .#android -c scripts/android.sh build`.
- `crates/lectica-mcp` — Read-only MCP server (stdio) that lets a local AI assistant read the cache. It depends on `studica-core` only: no network, credentials, Rune or writes, and nothing is shared unless the user turned it on. See [`docs/MCP.md`](docs/MCP.md).

## Non-Negotiable Constraints

1. **No WebViews or Electron:** Never introduce `wry`, Tauri, or embedded browsers. Auth runs over pure HTTP (`mitid-auth`) with native QR rendering in Rune.
2. **Strict Crate Boundaries:**
   - `studica-api` and `mitid-auth` must never depend on `studica-core`, `lectica`, Rune, or SQLite.
   - `studica-core` must never depend on Rune or OS tray/notification crates.
   - All workspace dependencies are declared in the root `Cargo.toml` under `[workspace.dependencies]` and inherited with `workspace = true`.
3. **Pin Pre-Release Dependencies:** Rune is pinned to a specific git revision in `Cargo.toml` / `Cargo.lock`. Do not bump or unpin it unless explicitly requested.
4. **Zero Credential or PII Leakage:**
   - Never log, print, or persist raw session tokens, cookies, CPR numbers, or real student names.
   - Never commit `*.har`, `*.db`, `.env`, or unsanitized API responses. All files in `fixtures/` must be anonymized.
   - Keep raw HAR captures outside the repository. Run them through `scripts/har_tool.py sanitize` before working from them, and make fixtures with `scripts/har_tool.py fixture`.
   - Tokens must only be stored via the OS credential store (Rune's credentials API, or the Android Keystore on Android, both wrapped by `TokenStore` in `crates/lectica/src/platform/keyring.rs`).
5. **Licensing:** Keep `studica-api` compatible with **MIT** (`crates/studica-api/LICENSE`). Do not pull GPL-licensed crates into `studica-api`.

## Build, Test & Verification Commands

Run these before finishing any task:

```bash
# Fast check across the entire workspace
cargo check --workspace

# Run all offline tests (includes the Rune app, so the first run is slow)
cargo test --workspace

# HAR tool tests
python -I -m unittest discover -s scripts/tests

# Lint and format
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

After changes to `crates/lectica` or `crates/lectica-android`, also lint the Android build:

```bash
nix develop .#android -c scripts/android.sh clippy
```

### UI Verification (Rune)
- Prefer Rune's headless mode to render frames to PNG or dump the element tree when verifying layout and visual changes.
- Keep animations on the render thread; avoid rebuilding the full view tree on background timer ticks.

## Coding Conventions

- **Error Handling:** Use `thiserror` for typed library errors in `mitid-auth`, `studica-api`, and `studica-core` (e.g., `ApiError::Unauthorized`, `ApiError::RateLimited`, `ApiError::SchemaChanged`). Never use `.unwrap()` or `.expect()` in production paths that touch network responses or SQLite.
- **Deterministic Diffing:** Schedule change detection in `studica-core` must be pure and deterministic (input: previous snapshot + new snapshot -> output: typed `Vec<ScheduleEvent>`). `ScheduleEvent` has six variants: high priority `LessonCancelled`, `RoomChanged`, `TimeShifted`, `LessonAdded`; low priority `TeacherChanged`, `NoteUpdated`. Unit tests must cover every variant plus multi-lesson coalescing.
- **API Resilience:** Isolate all Studica endpoint URLs and JSON field names inside `crates/studica-api/src/models/`. Use `#[serde(default)]` on optional/volatile fields so minor KMD schema tweaks do not crash deserialization.
- **Background Efficiency:** The background poller must use adaptive intervals with random jitter and pause immediately on `401 Unauthorized` (surfacing a single session-expired notification).

## Git Workflow

- **Commits:** Follow [Conventional Commits](https://www.conventionalcommits.org/) (e.g., `feat(studica-api): add schedule endpoint models`, `fix(mitid-auth): handle stil security-check redirect`).
- **Branches:** Lowercase branch names (`feat/schedule-diff`, `fix/tray-icon`). The default branch is `main`, locally and on the remote.
- **Committed files must stand on their own.** Anything committed (code, comments, docs, commit messages) may only reference things a fresh clone has or that are public:
  - Never point to git-ignored or uncommitted files (`PLAN.md`, `.plans/`, `.pi/`, scratch notes, anything else only on your machine) as the place where something is documented or decided. If it matters, move it into a committed doc such as `docs/ARCHITECTURE.md` or `docs/IDEA.md`.
  - Never use machine-specific paths (`C:\Users\<name>\...`, `/home/<name>/...`, your workspace layout, `CARGO_TARGET_DIR` locations). Use repo-relative paths, or generic placeholders such as `%APPDATA%\lectica\` and `~/.config/lectica/`.
  - Never reference private chats, local agent memory or tooling that only exists on one machine.
- **Update `docs/ARCHITECTURE.md` before every push.** Check it against what is actually being pushed: new, moved, or removed files and folders, crates, modules, dependencies, migrations, and changes to what a part does or contains. Bring it fully up to date and commit the update (`docs(architecture): ...`) as part of the push. Do not push while it is stale.