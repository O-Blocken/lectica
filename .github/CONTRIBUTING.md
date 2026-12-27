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
| `lectica-mcp` | Read-only MCP server that lets a local AI assistant read the cache. Not released yet, see [`docs/MCP.md`](../docs/MCP.md). |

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

- [Rustup](https://rustup.rs/) installs the Rust version pinned in `rust-toolchain.toml`.
- **Windows:** if building Rune needs `dlltool`, install [MSYS2](https://www.msys2.org/), run `pacman -S mingw-w64-ucrt-x86_64-binutils` and add `C:\msys64\ucrt64\bin` to your `PATH`.

### Ubuntu 24.04 LTS

Install the tools for building from source and running the Python tests.

```bash
sudo apt update
sudo apt install build-essential git ca-certificates python3
```

The pinned Rune loads Wayland, X11, XKB and fontconfig libraries at runtime. The Rust build needs neither `pkg-config` nor the GUI development packages. On a minimal installation, use the libraries for your desktop session.

- Wayland uses `libwayland-client0`, `libwayland-cursor0` and `libxkbcommon0`.
- X11 uses `libx11-6`, `libx11-xcb1`, `libxcursor1`, `libxi6`, `libxrandr2` and `libxkbcommon-x11-0`.
- Install `libfontconfig1` and a font package such as `fonts-dejavu-core` for system font lookup.

The tray, notification and credential services use the same session D-Bus as the
app.

- The tray needs a StatusNotifierItem host. Check the
  `org.kde.StatusNotifierWatcher` service and its `RegisteredStatusNotifierItems`
  property. On GNOME, use an AppIndicator extension if the session has no SNI host.
- Native schedule alerts need `org.freedesktop.Notifications`, provided by the
  desktop or a daemon such as `dunst` or `xfce4-notifyd`.
- Persistent sign-in needs an unlocked `org.freedesktop.secrets` provider, such
  as GNOME Keyring. Install `libsecret-tools` to check a disposable keyring with
  `secret-tool`.
- The startup toggle in Settings uses XDG autostart. The desktop reads entries
  from `${XDG_CONFIG_HOME:-$HOME/.config}/autostart/` at sign-in. Keep the
  AppImage at its registered path while the setting is enabled.

On Ubuntu 24.04, `fuse3` (`fusermount3`) enables AppImage mounting. The AppImage also
supports `--appimage-extract-and-run` for manual launches when FUSE is unavailable. The AppImage's generated autostart entry uses FUSE. It uses the host
display libraries, fonts, graphics drivers and desktop services listed here.
See [Linux AppImage release steps](../docs/RELEASING.md#linux-appimage) for
packaging and the offline desktop smoke test.

```bash
cargo run -p lectica
cargo run -p lectica -- --snap week.png --scene week --scale 1
```

The snapshot command uses the built-in demo and can run without a display server or a session bus. Rune's snapshot renderer needs Vulkan. On a headless machine without a Vulkan-capable GPU, install Mesa's software Vulkan driver.

```bash
sudo apt install libvulkan1 mesa-vulkan-drivers
```

Pass `--list-scenes` for the other scenes.

### NixOS and other systems with Nix

`flake.nix` provides the same environment as the Ubuntu section: the pinned Rust 1.99.1
toolchain with `clippy` and `rustfmt` (read from `rust-toolchain.toml`, not a second version
pin), `pkg-config`, `cargo-deny`, Python 3 and the libraries Rune loads at run time — the
Vulkan loader, Wayland, X11, xkbcommon and fontconfig. `LD_LIBRARY_PATH` is set, so the app
and the snapshot renderer find them without further setup. An `.envrc` with `use flake` is
included if you use [direnv](https://direnv.net/).

```bash
nix develop
cargo run -p lectica
cargo run -p lectica -- --snap week.png --scene week --scale 1
```

`nix build` (or `nix run .`) builds the release binary with that toolchain and wraps it in
`LD_LIBRARY_PATH` for the libraries it `dlopen`s, so the result runs on NixOS; the desktop file,
metadata and icons are installed next to it. The shell brings Mesa's software Vulkan driver
along for headless `--snap` runs on machines without a GPU driver. The desktop services above
still apply: the flake supplies libraries, not your session's notification daemon, Secret
Service provider or StatusNotifierItem host.

`nix flake check` runs the gates that need neither network access nor a full Rune compile:
`cargo fmt --all -- --check` and the `scripts/tests` suite. The rest run from the shell, as in
the Ubuntu section:

```bash
nix develop -c bash -c 'cargo check --workspace && cargo test --workspace \
  && cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all -- --check'
```

Dependencies are vendored from `Cargo.lock`, including the pinned Rune git revision. When you
bump that revision, refresh the hash in `flake.nix` (the `outputHashes` of its
`importCargoLock` call) from the `got:` line of `nix build`.

## Before you open a pull request

Everything below must pass:

```bash
cargo check --workspace
cargo test --workspace
python -I -m unittest discover -s scripts/tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Optional until CI returns (requires [`cargo-deny`](https://embarkstudios.github.io/cargo-deny/); see [`docs/DEPENDENCIES.md`](../docs/DEPENDENCIES.md)):

```bash
cargo deny --locked --workspace check
```

For UI changes, check layout with Rune's headless mode (render frames to PNG or dump the element tree) and include a screenshot in the pull request.

To work on the real login chain, token refresh or schedule sync without a Danish school account, run the local `fake-studica` server against the anonymous fixtures; see [`docs/DEVELOPING.md`](../docs/DEVELOPING.md).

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
