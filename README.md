<div align="center">

<img src="assets/icons/lectica.svg" alt="Lectica logo" width="96" height="96" />

# Lectica

**An unofficial, local-first Studica client built in Rust.**

[![Nightly](https://github.com/O-Blocken/lectica/actions/workflows/nightly.yml/badge.svg)](https://github.com/O-Blocken/lectica/actions/workflows/nightly.yml)
[![Latest Nightly](https://img.shields.io/github/v/release/O-Blocken/lectica?include_prereleases&label=nightly&color=3B82F6)](https://github.com/O-Blocken/lectica/releases)
[![Rust](https://img.shields.io/badge/Rust-1.99.1-orange?logo=rust&logoColor=white)](rust-toolchain.toml)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android%20%7C%20iOS-3B82F6)](#downloads--platforms)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)
[![studica-api: MIT](https://img.shields.io/badge/studica--api-MIT-green.svg)](crates/studica-api/LICENSE)

**[English](#english)** · **[Dansk](#dansk)**

</div>

---

<a id="english"></a>

## English

**Lectica** is an unofficial, student-led Studica client built to be fast, lightweight, and private in pure Rust.  
*If you or a fellow student has been wronged by the replacement of Lectio, you may be entitled to Lectica.*

> **Status:** Active development — automated nightly pre-releases are published on [GitHub Releases](https://github.com/O-Blocken/lectica/releases) for Windows, macOS, Linux, Android, and iOS.

### Why Lectica?

When Danish schools migrated from Lectio to `app.studica.dk`, students lost a fast, dense overview of their school day. Studica's web interface is slow, splits everyday workflows across too many tabs, and gives no reliable background alerts when your schedule changes.

Lectica replaces the browser tab with a native, local-first app designed to stay quietly in your system tray (or pocket) all day:

- **Pure Rust, Zero WebViews:** Native GPU-rendered UI powered by [Rune](https://github.com/anomalyco/rune) with an automatic CPU software renderer fallback—no bundled browser, Electron, or WebView runtime.
- **Dashboard & Fast Navigation:** Opens on a live Dashboard (current & next lesson, rest of today, upcoming deadlines, recent changes, upcoming exams, and sync status), with `1`–`7` view shortcuts and a fuzzy `Ctrl+K` / `Cmd+K` command palette.
- **Live Schedule & Smart Alerts:** Adaptive background polling with deterministic diffing—native OS notifications for cancellations, room moves, and time shifts, plus optional deadline reminders, new-grade notices (grade hidden on lock screens by default), and a Sunday weekly preview.
- **Assignments, Homework, Absence & Grades:** Connect your school Microsoft account (via device-code sign-in) for hand-ins, homework, total and per-subject absence with a neutral 10% guide line, Danish 7-step scale grades, published exams, and local *"What if?"* calculators for both absence and grades.
- **Offline-First & Calendar Export:** Schedules, assignments, homework, absence, grades, and exams are cached locally in SQLite so the app opens instantaneously and works offline. On desktop, export your schedule and open deadlines to separate `.ics` files under **Settings → Calendar**.
- **Desktop & Mobile:** System tray, opt-in autostart, and System/Dark/Light themes on desktop; native Android app with Keystore credentials, background sync, optional biometric/device-lock unlock, and a home-screen widget; plus unsigned iOS nightly builds.
- **11 Interface Languages:** English, Danish, Greenlandic (Kalaallisut), Faroese, Arabic, Ukrainian, Turkish, Polish, Somali, Urdu, and Persian—with full right-to-left layout for Arabic, Urdu, and Persian.
- **Local-First Privacy:** Direct device-to-Studica communication with no proxy servers, no telemetry, and no credential collection. Authentication runs via pure-HTTP MitID QR / app-switch login, and refresh tokens stay in your OS credential store.

### Downloads & Platforms

Pre-built nightly packages (with `SHA256SUMS.txt`) are available on [GitHub Releases](https://github.com/O-Blocken/lectica/releases):

| Platform | Artifacts | Notes |
| :--- | :--- | :--- |
| **Windows** (`x86_64`) | Per-user NSIS installer & portable `.zip` | Installs under `%LOCALAPPDATA%\Programs\Lectica`; no admin rights needed |
| **macOS** (Universal) | `Lectica.app` `.zip` (`x86_64` + `arm64`) | Ad-hoc signed universal bundle |
| **Linux** (`x86_64`, `aarch64`) | AppImage & Nix flake (`nix build`) | Requires `fuse3` for FUSE mounting on Ubuntu 24.04 (or `--appimage-extract-and-run`) |
| **Android** (`arm64-v8a`, `x86_64`) | `.apk` | Keystore credentials, background sync, biometric lock & home-screen widget |
| **iOS** (`arm64`) | Unsigned `.ipa` & AltStore source | AltStore/SideStore feed published on the `altstore` branch |

### Tech Stack & Architecture

Lectica is organized as a Cargo workspace with strict crate boundaries:

| Layer | Crate / Technology | Purpose |
| :--- | :--- | :--- |
| **UI** | [`lectica`](crates/lectica) · [Rune](https://github.com/anomalyco/rune) | Native GPU-rendered UI (with CPU software fallback), desktop tray, toasts, credentials & autostart |
| **Android Host** | [`lectica-android`](crates/lectica-android) | Gradle-free Android `cdylib` + Kotlin host (Keystore, notifications, background sync, widget) |
| **Auth** | [`mitid-auth`](crates/mitid-auth) | Pure-HTTP MitID (4096-bit SRP-6a + alternating QR / app-switch) & Unilogin broker handshake |
| **API** | [`studica-api`](crates/studica-api) (`reqwest` + `serde`) | Standalone **MIT-licensed** async HTTP client & typed DTOs for Studica, KMD OAuth2, and Studica Teams |
| **Core** | [`studica-core`](crates/studica-core) (`rusqlite` + `tokio`) | Local SQLite cache, deterministic schedule diffing, notification coalescing, `.ics` export, calculators & adaptive poller |
| **AI assistants** | [`lectica-mcp`](crates/lectica-mcp) (`rmcp`) | Opt-in, read-only [MCP server](docs/MCP.md) over the local cache. In development; built from source only |

```text
crates/
├── mitid-auth/       # Pure-HTTP MitID & Unilogin handshake
├── studica-api/      # Standalone MIT-licensed Studica & Teams API client
├── studica-core/     # SQLite cache, diff engine, alerts, calculators & poller
├── lectica/          # Rune desktop & mobile UI, i18n & OS integrations
├── lectica-mcp/      # Read-only MCP server for local AI assistants (in development)
└── lectica-android/  # Android JNI bridge & Gradle-free Kotlin host
tools/
├── fake-studica/     # Local loopback fake server for development & E2E tests
└── mitid-pp-probe/   # Opt-in MitID pre-production protocol probe
```

### Building from Source

#### Prerequisites

- **[Rustup](https://rustup.rs/):** Automatically installs the Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (`1.99.1`).
- **Nix (optional):** Run `nix develop` for a complete Linux dev shell, `nix develop .#android` for Android builds, or `nix develop .#windows` to cross-compile Windows installers from Linux.
- **Windows:** If building Rune from source requires `dlltool`, install [MSYS2](https://www.msys2.org/), run `pacman -S mingw-w64-ucrt-x86_64-binutils`, and add `C:\msys64\ucrt64\bin` to your `PATH`.
- **Linux (Ubuntu 24.04 LTS):**

```bash
sudo apt update
sudo apt install build-essential git ca-certificates
```

Use a Wayland or X11 desktop session with a session D-Bus. The tray needs a StatusNotifierItem host, schedule alerts need a notification daemon, and persistent sign-in needs an unlocked Secret Service provider such as GNOME Keyring. Opt-in autostart uses XDG.

For an AppImage, make the file executable and keep it in a stable location if you enable autostart. On Ubuntu 24.04, install `fuse3` for FUSE mounting (`fusermount3`), or launch manually with `--appimage-extract-and-run`. Headless screenshots require Vulkan, which can run in software with `libvulkan1` and `mesa-vulkan-drivers`. See the [contributing guide](.github/CONTRIBUTING.md#setting-up) and [Linux release steps](docs/RELEASING.md#linux-appimage) for full package lists.

#### Build & Launch

```bash
git clone https://github.com/O-Blocken/lectica.git
cd lectica
cargo run -p lectica
```

A normal launch uses the real MitID login and Studica schedule source. Only the refresh token and its optional expiry are stored in the OS credential store; access tokens remain in memory.

For deterministic offline demo mode (no network or OS credential-store calls):

```bash
LECTICA_DEMO=1 cargo run -p lectica
# Demo with periodic schedule mutations (implies demo mode):
LECTICA_DEMO_CHANGES=1 cargo run -p lectica
```

For redacted login-hop and sync diagnostics (no credentials, identifiers, or query values):

```bash
RUST_LOG=lectica=debug cargo run -p lectica
```

For Android builds (inside the Nix Android shell):

```bash
nix develop .#android -c scripts/android.sh build
```

#### Run Offline Tests

```bash
cargo test --workspace
python3 -I -m unittest discover -s scripts/tests
```

### Documentation & Contributing

- **[Architecture](docs/ARCHITECTURE.md)** — Source of truth for the repository layout, crates, and modules. Start here.
- **[User Guide](docs/USER_GUIDE.md)** — End-user documentation and privacy notice (English & Danish).
- **[Android Guide](docs/ANDROID.md)** — Building, running, and testing the Gradle-free Android APK.
- **[Developing](docs/DEVELOPING.md)** — Local `fake-studica` server, benchmarks, UI snapshots, and developer tools.
- **[Product Spec & Roadmap](docs/IDEA.md)** and **[UI Design Spec](docs/DESIGN.md)**.
- **[Releasing](docs/RELEASING.md)** & **[Changelog](CHANGELOG.md)**.
- **[Contributing Guide](.github/CONTRIBUTING.md)** & **[Security Policy](.github/SECURITY.md)** (report vulnerabilities privately, never in a public issue).

### Disclaimer & License

Lectica is an independent, unofficial open-source project and is **not affiliated with, endorsed by, or connected to KMD A/S, Studica, STIL, or MitID**.

- The **Lectica** application (`lectica`, `lectica-android`, `lectica-mcp`, `studica-core`, `mitid-auth`) is licensed under [GPL-3.0](LICENSE).
- The **`studica-api`** crate is licensed under [MIT](crates/studica-api/LICENSE) so other developers can freely build their own tools on top of it.

---

<a id="dansk"></a>

## Dansk

**Lectica** er en uofficiel, elevdrevet Studica-klient skrevet i ren Rust — hurtig, letvægt og med fokus på privatliv.  
*Hvis du eller en medelev er blevet ramt af overgangen fra Lectio, kan du være berettiget til Lectica.*

> **Status:** Aktiv udvikling — automatiske nightly-udgivelser findes på [GitHub Releases](https://github.com/O-Blocken/lectica/releases) til Windows, macOS, Linux, Android og iOS.

### Hvorfor Lectica?

Da skolerne skiftede fra Lectio til `app.studica.dk`, forsvandt det hurtige overblik over skoledagen. Studicas webside er langsom, spreder hverdagens funktioner over for mange faner og giver ingen pålidelige beskeder i baggrunden, når skemaet ændrer sig.

Lectica erstatter browserfanen med en native, local-first app, der kan køre stille i baggrunden hele dagen uden at æde din RAM:

- **Ren Rust, ingen WebViews:** Native GPU-renderet brugerflade bygget med [Rune](https://github.com/anomalyco/rune) og automatisk software-renderer som fallback — ingen indbygget browser, Electron eller WebView.
- **Dashboard & hurtig navigation:** Åbner på et live-dashboard (igangværende og næste modul, resten af dagen, kommende frister, seneste ændringer, kommende eksamener og synkroniseringsstatus) med genvejstaster (`1`–`7`) og kommandopalette (`Ctrl+K` / `Cmd+K`).
- **Notifikationer ved skemaændringer & påmindelser:** Adaptiv baggrundssynkronisering med deterministisk diffing — native notifikationer ved aflysninger, lokaleskift og rykkede moduler samt valgfrie fristpåmindelser, besked ved nye karakterer (selve karakteren skjules som standard på låseskærmen) og søndagsoversigt for næste uge.
- **Afleveringer, lektier, fravær & karakterer:** Forbind din skoles Microsoft-konto (via enhedskode-login) for at se afleveringer, lektier, samlet fravær og fravær pr. fag med en neutral 10 %-linje, karakterer på 7-trinsskalaen, offentliggjorte eksamener og lokale *"Hvad nu hvis?"*-beregnere til både fravær og karakterer.
- **Offline først & kalendereksport:** Skema, opgaver, lektier, fravær, karakterer og eksamener gemmes lokalt i SQLite, så appen åbner øjeblikkeligt og virker offline. På computeren kan du eksportere skema og ufærdige frister til separate `.ics`-filer under **Indstillinger → Kalender**.
- **Desktop & mobil:** Systembakke, valgfri autostart og System/Mørk/Lys-tema på computeren; native Android-app med Android Keystore, baggrundssynkronisering, valgfri biometrisk lås og hjemmeskærm-widget samt usignerede iOS nightly-builds.
- **11 sprog i brugerfladen:** Dansk, engelsk, grønlandsk (kalaallisut), færøsk, arabisk, ukrainsk, tyrkisk, polsk, somali, urdu og persisk — med fuldt højre-til-venstre-layout på arabisk, urdu og persisk.
- **Privatliv først:** Direkte forbindelse mellem din enhed og Studica uden mellemservere, telemetri eller indsamling af adgangskoder. Login sker via ren HTTP MitID QR-/app-switch-login, og refresh-tokens gemmes sikkert i operativsystemets nøglering.

### Downloads & platforme

Færdigbyggede nightly-pakker (med `SHA256SUMS.txt`) ligger på [GitHub Releases](https://github.com/O-Blocken/lectica/releases):

| Platform | Filer | Bemærkninger |
| :--- | :--- | :--- |
| **Windows** (`x86_64`) | NSIS-installationsprogram (pr. bruger) & portabel `.zip` | Installerer i `%LOCALAPPDATA%\Programs\Lectica`; kræver ikke administratorrettigheder |
| **macOS** (Universal) | `Lectica.app` `.zip` (`x86_64` + `arm64`) | Ad-hoc-signeret universal-pakke |
| **Linux** (`x86_64`, `aarch64`) | AppImage & Nix flake (`nix build`) | Kræver `fuse3` til FUSE-montering på Ubuntu 24.04 (eller `--appimage-extract-and-run`) |
| **Android** (`arm64-v8a`, `x86_64`) | `.apk` | Keystore-login, baggrundssynkronisering, biometrisk lås & hjemmeskærm-widget |
| **iOS** (`arm64`) | Usigneret `.ipa` & AltStore-kilde | AltStore/SideStore-feed udgives på `altstore`-branchen |

### Tech Stack & arkitektur

Projektet er opbygget som et Cargo workspace med skarp adskillelse mellem crates:

| Lag | Crate / Teknologi | Formål |
| :--- | :--- | :--- |
| **UI** | [`lectica`](crates/lectica) · [Rune](https://github.com/anomalyco/rune) | Native GPU-renderet UI (med CPU-fallback), systembakke, notifikationer, nøglering & autostart |
| **Android-vært** | [`lectica-android`](crates/lectica-android) | Gradle-fri Android `cdylib` + Kotlin-vært (Keystore, notifikationer, baggrundssynk, widget) |
| **Auth** | [`mitid-auth`](crates/mitid-auth) | Pure-HTTP MitID (4096-bit SRP-6a + QR-kode / app-switch) & Unilogin-handshake |
| **API** | [`studica-api`](crates/studica-api) (`reqwest` + `serde`) | Selvstændig **MIT-licenseret** asynkron HTTP-klient & typede modeller til Studica, KMD OAuth2 og Studica Teams |
| **Core** | [`studica-core`](crates/studica-core) (`rusqlite` + `tokio`) | Lokal SQLite-cache, deterministisk skema-diffing, notifikationsgruppering, `.ics`-eksport, beregnere & adaptiv poller |
| **AI-assistenter** | [`lectica-mcp`](crates/lectica-mcp) (`rmcp`) | Valgfri [MCP-server](docs/MCP.md) med læseadgang til den lokale cache. Under udvikling; kan kun bygges fra kildekode |

### Byg fra kildekode

#### Krav

- **[Rustup](https://rustup.rs/):** Installerer automatisk den Rust-version, der er fastlagt i [`rust-toolchain.toml`](rust-toolchain.toml) (`1.99.1`).
- **Nix (valgfrit):** Brug `nix develop` til et komplet Linux-udviklingsmiljø, `nix develop .#android` til Android-builds eller `nix develop .#windows` til krydskompilering af Windows-installationsprogrammet fra Linux.
- **Windows:** Hvis kompilering af Rune kræver `dlltool`, installer [MSYS2](https://www.msys2.org/), kør `pacman -S mingw-w64-ucrt-x86_64-binutils`, og tilføj `C:\msys64\ucrt64\bin` til din `PATH`.
- **Linux (Ubuntu 24.04 LTS):**

```bash
sudo apt update
sudo apt install build-essential git ca-certificates
```

Brug en Wayland- eller X11-skrivebordssession med en D-Bus-sessionsbus. Ikonet i systembakken kræver en StatusNotifierItem-vært, skemanotifikationer kræver en notifikationsdæmon, og vedvarende login kræver en oplåst Secret Service-udbyder som GNOME Keyring. Valgfri autostart bruger XDG.

Gør AppImage-filen eksekverbar, og læg den på en fast placering, hvis du slår autostart til. På Ubuntu 24.04 skal du installere `fuse3` til FUSE-montering (`fusermount3`), eller starte manuelt med `--appimage-extract-and-run`. Skærmbilleder i headless-tilstand kræver Vulkan, som kan køre i software med `libvulkan1` og `mesa-vulkan-drivers`. Se [guiden til bidragydere](.github/CONTRIBUTING.md#setting-up) og [udgivelsestrinene for Linux](docs/RELEASING.md#linux-appimage) for den fulde pakkeliste.

#### Byg & start

```bash
git clone https://github.com/O-Blocken/lectica.git
cd lectica
cargo run -p lectica
```

En almindelig start bruger den rigtige MitID-login og Studica-skemakilde. Kun refresh-tokenet og dets valgfrie udløbstid gemmes i operativsystemets nøglering; access tokens bliver kun i hukommelsen.

Brug den deterministiske offline-demo i stedet (uden netværk eller nøglering):

```bash
LECTICA_DEMO=1 cargo run -p lectica
# Demo med løbende skemaændringer (aktiverer også demotilstand):
LECTICA_DEMO_CHANGES=1 cargo run -p lectica
```

For anonymiseret diagnostik af login-trin og synkronisering (uden legitimationsoplysninger, id'er eller forespørgselsværdier):

```bash
RUST_LOG=lectica=debug cargo run -p lectica
```

Android-build (i Nix Android-shell):

```bash
nix develop .#android -c scripts/android.sh build
```

#### Kør offline tests

```bash
cargo test --workspace
python3 -I -m unittest discover -s scripts/tests
```

### Dokumentation & bidrag

Brugervejledningen findes på både dansk og engelsk; øvrig teknisk dokumentation er på engelsk.

- **[Arkitektur](docs/ARCHITECTURE.md)** — Repositoriets nuværende struktur. Start her.
- **[Brugervejledning](docs/USER_GUIDE.md)** — Vejledning og privatlivsoversigt (dansk & engelsk).
- **[Android-guide](docs/ANDROID.md)** — Byg, kør og test den Gradle-frie Android-APK.
- **[Udvikling](docs/DEVELOPING.md)** — Lokal `fake-studica`-server, benchmarks, UI-snapshots og udviklingsværktøjer.
- **[Produktspecifikation & roadmap](docs/IDEA.md)** og **[UI-designspecifikation](docs/DESIGN.md)**.
- **[Udgivelse](docs/RELEASING.md)** & **[Ændringslog](CHANGELOG.md)**.
- **[Guide til bidragydere](.github/CONTRIBUTING.md)** & **[Sikkerhedspolitik](.github/SECURITY.md)** (rapportér sårbarheder privat, aldrig i et offentligt issue).

### Ansvarsfraskrivelse & Licens

Lectica er et uafhængigt, uofficielt open source-projekt og er **ikke tilknyttet, godkendt af eller forbundet med KMD A/S, Studica, STIL eller MitID**.

- **Lectica**-applikationen (`lectica`, `lectica-android`, `lectica-mcp`, `studica-core`, `mitid-auth`) er udgivet under [GPL-3.0](LICENSE).
- **`studica-api`**-craten er udgivet under [MIT](crates/studica-api/LICENSE), så andre udviklere frit kan bygge deres egne værktøjer oven på den.