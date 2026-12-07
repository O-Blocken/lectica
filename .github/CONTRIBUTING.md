# Contributing to Lectica

Thanks for helping out. Lectica is an unofficial, local-first Studica desktop client written in Rust. This guide covers what you need to know before opening a pull request.

## Start with `docs/ARCHITECTURE.md`

[`docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md) is the source of truth for the project's current state. It describes the structure and contents of the repository well enough that you can orient yourself without reading the rest of the project.

Lectica is a Cargo workspace with four strictly separated crates:

| Crate | What it does |
| --- | --- |
| `mitid-auth` | Pure-HTTP MitID login (SRP-6a + QR) and the Unilogin handshake. No UI. |
| `studica-api` | Async HTTP client and typed Studica models. MIT licensed, standalone, tested against offline fixtures. |
| `studica-core` | Local SQLite cache, schedule diff engine, notification coalescing, background poller. |
| `lectica` | The desktop app: Rune UI plus tray, notifications, keyring and autostart. |

## Using AI coding agents

If you are using an AI coding agent (Claude Code, Cursor, Codex, Renai, etc.), point it at [`AGENTS.md`](../AGENTS.md) before making changes. It contains the workspace constraints, crate boundaries, and required verification commands in a format tailored for agents.

You are still responsible for reviewing, testing, and understanding every line in your pull request.

## Ground rules

These are not up for debate in a pull request. If you think one should change, open an issue first.

- **No WebViews or Electron.** No `wry`, Tauri or embedded browsers. Login runs over plain HTTP with a native QR code.
- **Crate boundaries hold.**
  - `studica-api` and `mitid-auth` never depend on `studica-core`, `lectica`, Rune or SQLite.
  - `studica-core` never depends on Rune or OS tray/notification crates.
  - Dependencies are declared once in the root `Cargo.toml` under `[workspace.dependencies]` and inherited with `workspace = true`.
- **Rune stays pinned** to its git revision. Do not bump it as part of an unrelated change.
- **No credentials or personal data, ever.**
  - Never log, print or store session tokens, cookies, CPR numbers or real student names.
  - Never commit `*.har`, `*.db`, `.env` or raw API responses. Everything in `fixtures/` must be anonymised.
  - Tokens are stored only in the OS credential store (through Rune's credentials API).
- **`studica-api` stays MIT-compatible.** No GPL-licensed crates in it.

Found a security problem? Do not open an issue; follow [`SECURITY.md`](SECURITY.md).

## Setting up

- [Rust](https://rustup.rs/), latest stable.
- **Windows:** if building Rune needs `dlltool`, install [MSYS2](https://www.msys2.org/), run `pacman -S mingw-w64-ucrt-x86_64-binutils` and add `C:\msys64\ucrt64\bin` to your `PATH`.

```bash
cargo run -p lectica
```

## Before you open a pull request

Everything below must pass:

```bash
cargo check --workspace
cargo test --workspace
python -I -m unittest discover -s scripts/tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

For UI changes, check layout with Rune's headless mode (render frames to PNG or dump the element tree) and include a screenshot in the pull request.

## Coding conventions

- **Errors:** use `thiserror` for typed errors in the library crates. No `.unwrap()` or `.expect()` on paths that handle network responses or SQLite.
- **Schedule diffing** is pure and deterministic: previous snapshot + new snapshot in, `Vec<ScheduleEvent>` out. There are six event types: `LessonCancelled`, `RoomChanged`, `TimeShifted` and `LessonAdded` (high priority), and `TeacherChanged` and `NoteUpdated` (low priority). Changes need tests for every type plus coalesced multi-lesson changes.
- **Studica endpoints and JSON field names** live only in `crates/studica-api/src/models/`. Mark optional or volatile fields `#[serde(default)]` so small schema changes don't break parsing.
- **The background poller** uses adaptive intervals with jitter and stops on `401 Unauthorized`, showing a single session-expired notification.
- **UI:** keep animations on the render thread; don't rebuild the whole view tree on timer ticks.

## Commits and branches

- Commits follow [Conventional Commits](https://www.conventionalcommits.org/), e.g. `feat(studica-api): add schedule endpoint models`.
- Branch names are lowercase: `feat/schedule-diff`, `fix/tray-icon`. Open pull requests against `main`.
- **Keep references self-contained.** Code, comments, docs and commit messages may only point to things that are in the repository or public. Don't write "see `PLAN.md`" for a file you never committed, and don't use paths from your own machine (`C:\Users\you\...`). Use repo-relative paths or generic ones like `~/.config/lectica/`. If a decision matters, write it into a committed doc.

## Keep `docs/ARCHITECTURE.md` up to date

The architecture doc is only useful while it is accurate, so **update it before every push**:

- Check it against what you are pushing: new, moved or removed files and folders, crates, modules, dependencies, migrations, and changes to what a part does or contains.
- Bring it fully up to date and commit the change as part of the push, e.g. `docs(architecture): add schedule diff module`.
- Do not push while it is stale. Pull requests that change the structure without updating it will be asked to.
