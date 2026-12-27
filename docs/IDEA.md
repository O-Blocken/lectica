# Lectica — Product & Design Spec

## The Problem

When Danish gymnasiums migrated from Lectio to `app.studica.dk`, students lost a fast, dense, and reliable overview of their school day:

- **Slow & fragmented:** Checking your schedule, homework, and absence requires clicking through sluggish, scattered web views.
- **No background awareness:** If a morning module is cancelled or moved to another room, you only find out if you manually refresh the browser tab in time.
- **Heavy footprint:** Keeping a browser tab (or an Electron wrapper) open all day wastes RAM and battery on school laptops.

## The Vision

**Lectica** is a lightweight, local-first desktop client for Studica written in pure Rust. It sits quietly in the system tray all day using minimal memory, keeps your school data synced locally, and alerts you the moment something in your schedule actually changes.

*Target: A free, open-source v1 Christmas release for students this December.*

---

## Core Design Principles

1. **Background-First, Minimal Footprint:** No Electron, no bundled browser, no WebView. Pure Rust (`Rune` UI with software renderer fallback) so students can leave it running 24/7 on low-spec laptops without noticing it.
2. **Instant & Offline-First:** Every view renders immediately from a local SQLite cache, then stale-while-revalidates in the background.
3. **Signal Over Noise:** Deterministic schedule diffing with notification coalescing. If three consecutive modules are cancelled, fire one clear summary toast—not three.
4. **Zero-Trust Privacy:** Direct device-to-Studica traffic only. No proxy servers, no telemetry, no password prompts. Auth uses native MitID QR codes and stores tokens strictly in the OS credential store.
5. **Resilient by Isolation:** Studica's internal API and MitID's handshake can drift. Auth (`mitid-auth`), API (`studica-api`), state/diffing (`studica-core`), and UI (`lectica`) stay strictly decoupled so upstream breakages are fast to patch.

---

## Feature Roadmap

This is the project's only roadmap. Other docs (e.g. [`DESIGN.md`](DESIGN.md)) follow the release targets set here.

### v1.0 — Christmas Release (MVP)

- **Native MitID Login (`mitid-auth`):**
  - Pure-HTTP Studica (KMD identity, OAuth2 code + PKCE) -> Unilogin -> NemLog-in -> MitID chain, with the MitID SRP-6a handshake. Sessions renew with the refresh token, so MitID is only needed again when it expires.
  - v1.0 supports the MitID route only. Studica's "Studica Login" route is deferred (see v1.1+).
  - Native alternating QR code rendered directly inside Rune (username only, zero password handling).
  - Explicit detection and clear guidance if STIL's `security-check.stil.dk` bot challenge triggers (e.g., VPN active).
- **System Tray & Background Poller (`studica-core`):**
  - Adaptive polling with random jitter (frequent during school hours and Sunday evenings, slow overnight).
  - Wake-from-sleep sync when opening a laptop between classes.
  - Tray tooltip/menu showing the next upcoming class, time, and room.
  - Graceful `401` handling: pause polling, badge the tray icon, and fire a single "Session expired" notification.
- **Smart Schedule Notifications:**
  - High priority: `LessonCancelled`, `RoomChanged` (same day), `TimeShifted`, `LessonAdded`.
  - Low priority: `TeacherChanged`, `NoteUpdated`.
  - Local change log inside the app so dismissed notifications aren't lost.
- **Danish and English UI:**
  - Every user-facing string (views, tray, notifications) comes from per-language message catalogs. v1.0 ships Danish and English, defaults to the OS language (Danish for Danish systems, English otherwise) and can be switched in Settings.
  - Adding a language later means adding one catalog file; nothing in the code is language-specific.
- **Fast Schedule View:**
  - Compact week view and detailed day view, switched with a Week / Day toggle, with keyboard navigation.
  - Clear visual distinction for cancelled lessons, room/teacher changes, and attached homework.
- **Dashboard (start view):**
  - A fixed overview: the lesson now and next, the rest of today, upcoming deadlines, recent high-priority changes, upcoming tests and exams, and the sync state, each linking to its full view. The configurable Space below builds on it.
- **Assignments and Homework:**
  - Two separate lists, hand-ins and homework, each grouped by urgency and sorted by actual due date.
- **Absence and Grades:**
  - Absence: total absence (percent and registrations), per-subject absence (percent, hours, registrations) and warning thresholds, from Studica's Teams statistics.
  - Grades: the Danish 7-step scale with kind (term / annual / exam), date, teacher comment and a trend per subject, plus the upcoming tests and exams.

### v1.1+ — Post-Launch Enhancements

- **School-Portal Login ("Studica Login"):**
  - Studica's school-email route redirects to each school's own identity provider (AD FS, Entra ID or similar), each with its own login pages and a password prompt.
  - Needs per-provider handling and a decision on how Lectica treats school passwords (it never asks for or stores a password in v1.0).

- **Absence "What-If" Calculator:**
  - Local simulator: toggle upcoming blocks to see an estimate of the impact on total and per-subject absence (shipped, with a grade calculator on the Grades view; the estimate and its assumptions are described in DESIGN §6.5; Studica does not publish its formula, so it is never "exact").
- **Calendar Sync (`.ics` Export):**
  - Shipped on the desktop: Settings > Calendar saves the next eight cached weeks as an `.ics` file; Android sharing and a local feed are still open.
  - One-click `.ics` export (or local feed) for Proton Calendar, Apple Calendar, and Google Calendar.
- **AI Assistants (MCP):**
  - A local, read-only, opt-in MCP server so an assistant can answer questions about the schedule, assignments and homework (built, not released; see [`MCP.md`](MCP.md)).
  - Open before release: packaging, and whether an assistant may ask for a sync. Handing in work always needs the student's confirmation in Lectica.
- **Command Palette (`Ctrl+K`):** *(shipped)*
  - Instant keyboard jump to any class, room, assignment, or grade.
- **Theming & Density:**
  - Clean dark/light modes and adjustable schedule density (Lectio-inspired compact mode vs. spacious mode). v1.0 ships Dark Mode on the same semantic theme tokens.
  - Community themes (`themes/*.toml`) with live hot-reload.
- **Configurable Dashboard ("Your Space"):**
  - Widget-based home screen driven by `dashboard.toml`, with built-in presets; drag-and-drop Edit Mode follows.
- **Shareable Configs:**
  - Export/import themes, layouts and combined spaces as `.toml` files or `lectica:v1:` share codes.
- **Ecosystem (`studica-api`):**
  - Publish `studica-api` under MIT so other students can build CLI tools, Discord bots, or mobile clients on top of it.

---

## Open Questions & Technical Risks

- **Token Lifespan & Refresh:** Need to verify from the `app.studica.dk` HAR trace whether Studica issues long-lived refresh tokens or short-lived session cookies, and how often MitID re-auth is forced.
- **School-Specific Variations:** Some schools route Unilogin through Microsoft Entra ID / school SSO before or alongside MitID; need to verify how the broker redirect chain differs across institutions.
- **KMD Schema Drift:** Studica's internal JSON endpoints are undocumented and unversioned—all DTOs must use defensive deserialization (`#[serde(default)]`) and offline fixture tests.