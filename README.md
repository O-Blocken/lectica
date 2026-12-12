# Lectica

**[English](#english)** · **[Dansk](#dansk)**

---

<a id="english"></a>

## English

**Lectica** is an unofficial, student-led Studica client built to be blazingly fast in Rust.  
*If you or a fellow student has been wronged by the replacement of Lectio, you may be entitled to Lectica.*

> **Status:** Early development — targeting a free public v1 release this December.

### Why Lectica?

When Danish schools migrated from Lectio to `app.studica.dk`, students lost a fast, dense overview of their school day. Studica's web interface is slow, splits core workflows across too many views, and gives no reliable background awareness when your schedule changes.

Lectica replaces the browser tab with a lightweight, local-first desktop app designed to stay running quietly in your system tray all day:

- **Minimal Memory Footprint:** Pure Rust with no bundled browser, Electron, or WebView runtime.
- **Live Schedule Notifications:** Adaptive background polling with deterministic diffing—get native OS notifications when a class is cancelled, moved, or rescheduled, without notification spam.
- **Instant Local Overview:** Schedules, assignments, and absence data are cached locally in SQLite so the app launches instantaneously and works offline.
- **Absence & Grades:** Total and per-subject absence with a neutral 10% line, grades on the Danish 7-step scale, and your upcoming exams. Try out missed lessons and hypothetical grades with the local calculators.
- **Calendar export:** On desktop, save your schedule and unfinished work deadlines to separate .ics files under Settings → Calendar.
- **Local-First Privacy:** Direct device-to-Studica communication. No proxy servers, no telemetry, and no credential collection—authentication runs via native MitID QR code login, and tokens are stored in your OS credential store.

### Tech Stack & Architecture

Lectica is built as a Cargo workspace with four decoupled crates:

| Layer | Technology | Purpose |
| :--- | :--- | :--- |
| **UI** | [Rune](https://github.com/anomalyco/rune) | Native GPU-rendered Rust UI framework (with software renderer fallback) |
| **Auth** | `mitid-auth` (Pure Rust) | Pure-HTTP MitID (SRP-6a + alternating QR) & Unilogin broker handshake |
| **API** | `studica-api` (`reqwest` + `serde`) | Async HTTP client & typed Studica DTOs |
| **Core** | `studica-core` (`rusqlite` + `tokio`) | Local SQLite cache, schedule diff engine & adaptive background poller |
| **OS Plumbing** | Rune's tray, credentials & login-item APIs, `rune-notify` | System tray, native notifications, OS credential store & autostart |

```text
crates/
├── mitid-auth/    # Pure-HTTP MitID & Unilogin handshake
├── studica-api/   # Async Studica API client & models
├── studica-core/  # SQLite cache, diff engine & background poller
└── lectica/       # Rune desktop UI & OS integrations
```

### How to Run

#### Prerequisites
- [Rustup](https://rustup.rs/) installs the Rust version pinned in `rust-toolchain.toml`.
- **Windows:** If building Rune from source requires `dlltool`, install [MSYS2](https://www.msys2.org/) and run `pacman -S mingw-w64-ucrt-x86_64-binutils`, then add `C:\msys64\ucrt64\bin` to your `PATH`.

**Linux (Ubuntu 24.04 LTS)**

```bash
sudo apt update
sudo apt install build-essential git ca-certificates
```

Use a Wayland or X11 desktop session with a session D-Bus. The tray needs a StatusNotifierItem host, schedule alerts need a notification daemon, and persistent sign-in needs an unlocked Secret Service provider such as GNOME Keyring. The desktop handles opt-in autostart through XDG.

For an AppImage, make the file executable and run it from a stable location if you enable autostart. On Ubuntu 24.04, install `fuse3` for FUSE mounting (the AppImage runtime uses `fusermount3`), which the autostart entry uses. For a manual launch without FUSE, use `--appimage-extract-and-run`. See the [contributing guide](.github/CONTRIBUTING.md#setting-up) for runtime libraries and [Linux release steps](docs/RELEASING.md#linux-appimage) for packaging. Headless screenshots need Vulkan, which can run in software with `libvulkan1` and `mesa-vulkan-drivers`.

#### Build & Launch

```bash
git clone https://github.com/O-Blocken/lectica.git
cd lectica
cargo run -p lectica
```

A normal launch uses the real MitID login and Studica schedule source. Only the refresh token and its optional expiry are stored in the OS credential store; access tokens stay in memory. For the deterministic demo instead:

```bash
LECTICA_DEMO=1 cargo run -p lectica
# Demo with schedule mutations every few polls (also implies demo mode):
LECTICA_DEMO_CHANGES=1 cargo run -p lectica
```

For redacted login-hop and sync diagnostics (no credentials, identifiers or query values):

```bash
RUST_LOG=lectica=debug cargo run -p lectica
```

Headless scenes and tests always use demo state and never make network or OS credential-store calls.

#### Run Offline Tests

```bash
cargo test --workspace
```

### Documentation & Contributing

- [Architecture](docs/ARCHITECTURE.md): the current structure of the repository. Start here.
- [Product spec & roadmap](docs/IDEA.md) and [UI design spec](docs/DESIGN.md).
- [Contributing guide](.github/CONTRIBUTING.md).
- [Security policy](.github/SECURITY.md): report vulnerabilities privately, never in a public issue.

### Disclaimer & License

Lectica is an independent, unofficial open-source project and is **not affiliated with, endorsed by, or connected to KMD A/S, Studica, STIL, or MitID**.

- The **Lectica** desktop application (`lectica`, `studica-core`) is licensed under [GPL-3.0](LICENSE).
- The **`studica-api`** crate is licensed under [MIT](crates/studica-api/LICENSE) so other developers can freely build their own tools on top of it.

---

<a id="dansk"></a>

## Dansk

**Lectica** er en uofficiel, elevdrevet Studica-klient skrevet i Rust, så den kører lynhurtigt.  
*Hvis du eller en medelev er blevet ramt af overgangen fra Lectio, kan du være berettiget til Lectica.*

> **Status:** Tidlig udvikling — sigter mod en gratis, offentlig v1-udgivelse i december.

### Hvorfor Lectica?

Da skolerne skiftede fra Lectio til `app.studica.dk`, forsvandt det hurtige overblik over skoledagen. Studicas webside er langsom, spreder simple funktioner over for mange faner og giver ikke besked i baggrunden, når skemaet ændrer sig.

Lectica erstatter browserfanen med en letvægts desktop-app, der kan køre stille i baggrunden hele dagen uden at æde din RAM:

- **Minimalt RAM-forbrug:** Ren Rust uden indbygget browser, Electron eller WebView.
- **Notifikationer ved skemaændringer:** Kører i baggrunden og sammenligner dit skema lokalt—du får besked direkte i Windows/macOS/Linux, hvis et modul bliver aflyst, flyttet til et andet lokale eller rykket.
- **Øjeblikkeligt overblik:** Skema, lektier, afleveringer og fravær gemmes lokalt i SQLite, så appen åbner med det samme og virker offline.
- **Fravær og karakterer:** Samlet fravær og fravær pr. fag med en neutral grænse ved 10 %, karakterer på 7-trinsskalaen og dine kommende eksamener. Brug de lokale beregnere til at se, hvad fravær og mulige karakterer vil betyde.
- **Kalendereksport:** På computeren kan du gemme dit skema og frister for ufærdige opgaver i separate .ics-filer under Indstillinger → Kalender.
- **Privatliv først:** Direkte forbindelse fra din computer til Studica. Ingen mellemservere, ingen telemetri og ingen adgangskoder—login sker via MitID QR-kode, og sessionstokens gemmes sikkert i operativsystemets nøglering.

### Tech Stack & Arkitektur

Projektet er opbygget som et Cargo workspace med fire adskilte crates:

| Lag | Teknologi | Formål |
| :--- | :--- | :--- |
| **UI** | [Rune](https://github.com/anomalyco/rune) | Native GPU-renderet Rust UI-framework (med software-renderer som fallback) |
| **Auth** | `mitid-auth` (Ren Rust) | Pure-HTTP MitID (SRP-6a + QR-kode) & Unilogin-handshake |
| **API** | `studica-api` (`reqwest` + `serde`) | Asynkron HTTP-klient & typede Studica-modeller |
| **Core** | `studica-core` (`rusqlite` + `tokio`) | Lokal SQLite-cache, skema-diffing & baggrunds-poller |
| **OS-integration** | Runes tray-, credentials- og login-item-API'er, `rune-notify` | System tray, notifikationer, nøglering & autostart |

### Sådan kører du det

#### Krav
- [Rustup](https://rustup.rs/) installerer den Rust-version, der er fastlagt i `rust-toolchain.toml`.
- **Windows:** Hvis kompilering af Rune kræver `dlltool`, installer [MSYS2](https://www.msys2.org/), kør `pacman -S mingw-w64-ucrt-x86_64-binutils`, og tilføj `C:\msys64\ucrt64\bin` til din `PATH`.

**Linux (Ubuntu 24.04 LTS)**

```bash
sudo apt update
sudo apt install build-essential git ca-certificates
```

Brug en Wayland- eller X11-skrivebordssession med en D-Bus-sessionsbus. Ikonet i systembakken kræver en StatusNotifierItem-vært, skemanotifikationer kræver en notifikationsdæmon, og vedvarende login kræver en oplåst Secret Service-udbyder som GNOME Keyring. Skrivebordsmiljøet bruger XDG til autostart, hvis du slår det til.

Gør AppImage-filen eksekverbar, og kør den fra en fast placering, hvis du slår autostart til. På Ubuntu 24.04 skal du installere `fuse3` til FUSE-montering (AppImage-runtimen bruger `fusermount3`), som autostart bruger. Ved manuel start uden FUSE kan du bruge `--appimage-extract-and-run`. Se [guiden til bidragydere](.github/CONTRIBUTING.md#setting-up) for kørselsbiblioteker og [udgivelsestrinene for Linux](docs/RELEASING.md#linux-appimage) for pakning. Skærmbilleder i headless-tilstand kræver Vulkan, som kan køre i software med `libvulkan1` og `mesa-vulkan-drivers`.

#### Byg & start

```bash
git clone https://github.com/O-Blocken/lectica.git
cd lectica
cargo run -p lectica
```

En almindelig start bruger den rigtige MitID-login og Studica-skemakilde. Kun refresh-tokenet og dets valgfrie udløbstid gemmes i operativsystemets nøglering; access tokens bliver kun i hukommelsen. Brug den deterministiske demo i stedet:

```bash
LECTICA_DEMO=1 cargo run -p lectica
# Demo med skemaændringer (aktiverer også demotilstand):
LECTICA_DEMO_CHANGES=1 cargo run -p lectica
```

For anonymiseret diagnostik af login-trin og synkronisering (uden legitimationsoplysninger, id'er eller forespørgselsværdier):

```bash
RUST_LOG=lectica=debug cargo run -p lectica
```

Headless-scener og tests bruger altid demodata og kalder aldrig netværket eller operativsystemets nøglering.

#### Kør offline tests

```bash
cargo test --workspace
```

### Dokumentation & bidrag

Dokumentationen er på engelsk.

- [Arkitektur](docs/ARCHITECTURE.md): repositoriets nuværende struktur. Start her.
- [Produktspecifikation & roadmap](docs/IDEA.md) og [UI-designspecifikation](docs/DESIGN.md).
- [Guide til bidragydere](.github/CONTRIBUTING.md).
- [Sikkerhedspolitik](.github/SECURITY.md): rapportér sårbarheder privat, aldrig i et offentligt issue.

### Ansvarsfraskrivelse & Licens

Lectica er et uafhængigt, uofficielt open source-projekt og er **ikke tilknyttet, godkendt af eller forbundet med KMD A/S, Studica, STIL eller MitID**.

- **Lectica**-applikationen (`lectica`, `studica-core`) er udgivet under [GPL-3.0](LICENSE).
- **`studica-api`**-craten er udgivet under [MIT](crates/studica-api/LICENSE), så andre udviklere frit kan bygge deres egne værktøjer oven på den.