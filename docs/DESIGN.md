# Lectica — UI & Visual Design Spec

> **Status:** Draft — defines visual language, theme engine, configurable dashboard architecture, shareable configs, and interaction patterns for the Rune desktop client.
>
> **Scope:** [`IDEA.md`](IDEA.md) owns the roadmap. v1.0 ships the semantic theme tokens (Dark and Light Mode, following the system by default), the fixed Dashboard and the Schedule, Assignments, Homework, Changes, Absence and Grades views, the login view, and the tray. The density toggle, community themes, hot-reload, the configurable dashboard, the absence "What-If" simulator and shareable configs are **v1.1+**, and are marked as such below.

## 1. Design Philosophy

Lectica is built for **high-density, glanceable clarity** paired with **deep personalization**. Students open their schedule dozens of times a day between classes; the UI should answer *"Where do I need to be next, and did anything change?"* in under a second, while letting every student tailor their workspace to how they actually study.

- **Lectio Density, Modern Polish:** Compact information layout without cramped typography or wasted whitespace.
- **Instant Visual Diffs:** Cancelled lessons, room changes, and moved modules must be unmistakable at a glance—never buried behind a click.
- **Data-Driven Customization:** Themes and dashboard layouts live in declarative TOML configs, never hardcoded into Rust views.
- **Keyboard-First, Mouse-Friendly:** Every primary view and week navigation action is reachable via keyboard shortcuts.
- **Zero Chrome Bloat:** Minimalist sidebar, clean borders, no heavy drop shadows or unnecessary animations.

---

## 2. Color System & Community Theme Engine

All colors, radii, and density values are resolved through semantic tokens in `crates/lectica/src/ui/theme.rs` so Dark Mode (default), Light Mode, and community themes switch cleanly without hardcoded hex values in views.

### Semantic Token Baseline (v1.0)

Dark and Light ship as built-in palettes. Settings > Appearance picks System (follow the OS appearance, which on Android is the device's dark mode), Dark or Light; the default is System. The status colours darken in Light so the amber and its `*_text` siblings keep 4.5:1 on white and on the pale tinted lesson fills (the contrast tests in `theme.rs` cover both palettes); community themes remain v1.1+.

| Token | Role | Dark Mode (Default) | Light Mode |
| :--- | :--- | :--- | :--- |
| `bg_base` | Main window background | `#0F1115` | `#F8F9FA` |
| `bg_surface` | Cards, sidebar, schedule grid | `#161920` | `#FFFFFF` |
| `bg_elevated` | Modals, popovers, hover states | `#1F242E` | `#F1F3F5` |
| `border_subtle` | Grid lines, dividers | `#262B36` | `#E2E6EC` |
| `text_primary` | Titles, subject names, times | `#F3F4F6` | `#111827` |
| `text_secondary` | Rooms, teachers, metadata | `#AEB4C0` | `#4B5563` |
| `accent_primary` | Active nav, current time indicator, primary CTA | `#3B82F6` | `#2563EB` |

### Status & Schedule Diff Tokens

| State | Visual Treatment | Dark Mode (Default) | Light Mode |
| :--- | :--- | :--- | :--- |
| **Normal Lesson** | Neutral surface card with subtle left subject strip | `border_subtle` (`#262B36`) / subject hue | `border_subtle` (`#E2E6EC`) / subject hue |
| **Current Lesson** | Highlighted border + live horizontal "now" line across the grid | `accent_primary` (`#3B82F6`) | `accent_primary` (`#2563EB`) |
| **Cancelled (`LessonCancelled`)** | Muted opacity (`50%`), strikethrough title, red status pill/border | `status_cancelled` (`#EF4444`) | `status_cancelled` (`#DC2626`) |
| **Changed (`RoomChanged` / `TimeShifted`)** | Amber left accent bar + inline delta badge (e.g., `B12 -> C04`) | `status_changed` (`#F59E0B`) | `status_changed` (`#A04A0B`) |
| **Added (`LessonAdded`)** | Green left accent bar + `NEW` badge | `status_added` (`#10B981`) | `status_added` (`#059669`) |
| **Minor change (`TeacherChanged` / `NoteUpdated`)** | No accent bar; small muted inline badge (e.g., `Teacher: ABC -> DEF`, `Note updated`) in the bottom row | `text_secondary` (`#AEB4C0`) | `text_secondary` (`#4B5563`) |
| **Homework / Note Attached** | Small corner indicator dot or paperclip/book icon | `homework` (`#8B5CF6`) | `homework` (`#7C3AED`) |

Every value above is the token in `crates/lectica/src/ui/theme.rs`, never a hex literal in a view. The
subject hue is generated per subject: `oklch(0.68 0.09 <hue>)` in Dark and a deeper `oklch(0.58 0.10 <hue>)`
in Light so the strip and dots stay visible on white. Pill and badge text uses the `*_text` siblings, which
flip from pastel in Dark to deep in Light: `status_cancelled_text` (`#FECACA` / `#B91C1C`),
`status_changed_text` (`#FDE68A` / `#92400E`), `status_added_text` (`#A7F3D0` / `#065F46`) and
`homework_text` (`#C4B5FD` / `#6D28D9`).

### Community Themes (`themes/*.toml`) — v1.1+

- **Built-in Starter Pack:** Ship 4 defaults out of the box — *Lectica Dark*, *Lectica Light*, *High Contrast*, and *Lectio Classic*.
- **Drop-In Directory:** Custom themes are loaded from the user's config directory (e.g., `%APPDATA%\lectica\themes\` on Windows, `~/.config/lectica/themes/` on Linux/macOS).
- **Safe Fallback Inheritance:** Every theme specifies `base = "dark"` or `base = "light"`. Any omitted token automatically inherits from the base theme so partial or outdated community themes never break the UI.
- **Live Hot-Reload:** Watching the `themes/` directory allows theme authors to edit `.toml` files and see live updates in Rune without restarting.

---

## 2a. Language

- All UI text, tray labels and notification text come from message catalogs via `rune-i18n` (one JSON catalog per language under `crates/lectica/i18n/`, keys checked at compile time, CLDR plurals). No user-facing string is hard-coded in a view.
- Languages: English (`en`, the source), Danish (`da`), and the languages most used in Denmark after them: Arabic (`ar`), Ukrainian (`uk`), Turkish (`tr`), Polish (`pl`), Somali (`so`), Urdu (`ur`) and Persian (`fa`). The app follows the OS's preferred languages and falls back to English; Settings has a Language selector (System, then each language in its own name) that applies immediately, without a restart. A language is added as a catalog file (`<id>.json` in `crates/lectica/i18n/app/`), an entry in `crates/lectica/i18n/locales.json`, and a `LanguagePref` variant.
- Arabic, Urdu and Persian lay the whole window out right to left: sidebar and tab bar order, alignment, padding and directional icons mirror, and time runs with the reading direction (swipes, the Left/Right keys). Times, room codes and subject names stay left to right inside it. Digits stay Western (0–9).
- The app name never appears inside a catalog message: messages say `{{app}}` and one constant fills it in, so renaming the product touches exactly one place.
- `studica-core` stays Rune-free and language-free: notifications arrive as structured data (what changed, lesson subject/time/rooms, counts per kind, day relation) and the app renders DESIGN §7's wording from the catalogs.
- Lay views out for text that is longer than English (Danish and German often are): no fixed-width labels that clip, and truncate with a tooltip where space is tight. Headless renders can force a language with `LECTICA_LANG=da` (or `en`); default scenes stay English so snapshot comparisons keep their meaning.
- Dates, weekday names and week labels follow the selected language and its date order (e.g. "Uge 50 · dec. 2026" / "Week 50 · Dec 2026", "onsdag 9. dec." / "Wednesday, Dec 9"); times stay 24-hour.

## 3. Typography & Spacing

- **UI Font:** System sans-serif (`Segoe UI` / `SF Pro` / bundled `Inter` fallback); overridable via theme config.
- **Monospace / Tabular Numbers:** Use tabular figures (`tnum`, `ty::tabular`) for timestamps (`08:15–09:45`), grade values, absence percentages and counts, date numbers and live counters, so columns align vertically and changing figures do not shift. Everything else, including names, room codes and running text, keeps proportional figures: Inter's tabular set also widens the hyphen to a digit's width, which opens visible gaps in words such as `A-level` and rooms such as `CAR-K204`.
- **Scale:**
  - `xs` (`11px`): Timestamps, badges, grid hour markers
  - `sm` (`13px`): Room numbers, teacher initials, secondary metadata
  - `base` (`14px`): Subject names, body copy, list items
  - `lg` (`18px`): View headers (e.g., *"Week 49 · Dec 2026"*)
- **Spacing Grid:** Strict `4px` base unit (`4, 8, 12, 16, 24`).

---

## 4. Configurable Dashboard ("Your Space") — v1.1+

The home screen is a **data-driven bento grid** powered by a `dashboard.toml` in the user's config directory (next to `themes/`, e.g. `%APPDATA%\lectica\dashboard.toml`), allowing students to arrange their school overview however they want. The file is parsed and clamped by the `crates/lectica/src/config/` module (see §9). Until it ships, v1.0 opens on the fixed Dashboard (§6.0), which this configurable Space will extend rather than replace.

### Grid Mechanics
- **12-Column Snap Grid:** Widgets snap to integer grid coordinates (`x`, `y`, `w`, `h`) and reflow cleanly when the window is resized below desktop width.
- **Built-in Presets:** Ship ready-to-use layouts (*Minimalist*, *Lectio Dense*, *Exam Prep*) so new users get a polished start immediately.
- **Rollout Scope:**
  - **v1.1:** Full widget registry, preset switcher, and `dashboard.toml` hot-reload.
  - **After the dashboard lands (v1.1+):** Interactive **Edit Mode** with drag-and-drop repositioning, corner resize handles, and an *"Add Widget"* drawer writing directly to the same `dashboard.toml` schema.

### Modular Widget Registry

Every widget is a self-contained Rune component declaring its minimum and default grid dimensions:

| Widget ID | Default Size | Purpose | Target |
| :--- | :--- | :--- | :--- |
| `next_class` | `4x2` | Live countdown to the next module, room code, and teacher | v1.1 |
| `today_timeline` | `4x6` | Vertical strip of today's lessons with live time marker | v1.1 |
| `week_grid` | `8x8` | Compact 5-day schedule overview | v1.1 |
| `upcoming_deadlines` | `4x4` | Next homework and hand-ins sorted by due date | v1.1 |
| `schedule_changes` | `4x4` | Live feed of recent `studica-core` schedule diffs | v1.1 |
| `quick_notes` | `4x3` | Local Markdown/text scratchpad (never exported in share configs) | v1.1 |
| `absence_meter` | `4x3` | Total and per-subject absence bars with warning thresholds | v1.1+ |

---

## 5. Shareable Configurations (Themes, Layouts & Spaces) — v1.1+

Themes and dashboard layouts share a unified `serde` schema so students can trade setups effortlessly across GitHub, Discord, and class chats.

### Two Sharing Formats, One Schema

1. **`.toml` Files (Power Users & GitHub):**
   - Export or import a standalone `theme.toml`, standalone `layout.toml`, or a combined **`space.toml`** (theme + dashboard layout).
   - Drag-and-drop any `.toml` file directly onto the Lectica window to trigger the import preview.
2. **Share Codes (Discord / Class Chats):**
   - Serialize the config to compact JSON, compress with raw deflate (`flate2`), and Base64url-encode (no padding) with a version prefix. The `v1` format is fixed to exactly this pipeline; any change to it requires a new prefix (`v2`):
     `lectica:v1:eJyLV...`
   - One-click **"Copy Share Code"** and **"Import Share Code"** in Settings.

```toml
schema_version = 1

[meta]
name = "Lectio Compact Dark"
author = "exp"
kind = "space" # "theme" | "layout" | "space"

[theme]
base = "dark"
accent_primary = "#3B82F6"
status_cancelled = "#EF4444"
density = "compact"
radius_md = 6

[dashboard]
columns = 12

[[dashboard.widgets]]
type = "next_class"
x = 0
y = 0
w = 4
h = 2

[[dashboard.widgets]]
type = "week_grid"
x = 0
y = 2
w = 8
h = 8

[[dashboard.widgets]]
type = "upcoming_deadlines"
x = 8
y = 0
w = 4
h = 5

[[dashboard.widgets]]
type = "schedule_changes"
x = 8
y = 5
w = 4
h = 5
```

### Safety, Privacy & Resilience Guarantees

- **Zero PII Export:** Exported configs serialize *only* visual tokens, widget types, grid coordinates, and generic display flags (e.g., `show_weekends = false`). Personal content—such as text inside `quick_notes`, student name, school ID, or session tokens—is **never** included.
- **Purely Declarative (No Code Execution):** Configs are strictly data. On import, all numeric fields are clamped to safe ranges (e.g., font scale `0.8..=1.5`, border radius `0..=24`, grid bounds within `12` columns) so malformed or trolling share codes cannot crash or soft-lock the Rune layout engine.
- **Forward Compatibility (`schema_version`):** Unknown widget types (e.g., importing a v1.2 layout into v1.0) render as a safe *"Update Lectica to view widget"* placeholder instead of failing the import.
- **Preview Before Apply:** Importing a file or share code opens a preview modal showing author metadata, color swatches, and the widget list with **"Apply"** or **"Save as Preset"**—never silently overwriting the active setup.

---

## 6. Core Views & Layout

### App Shell
- **Left Sidebar (`200px` fixed, collapsible to `56px` icon rail):**
  - Navigation, numbered in sidebar order: **Dashboard** (`1`), **Schedule** (`2`), **Assignments** (`3`), **Homework** (`4`), **Changes** (`5`), **Absence** (`6`), **Grades** (`7`). The same order drives the number keys, the command palette's view list and the phone's tab bar.
  - **Settings** sits on its own under the views, after a rule, with no number.
  - **Footer** on a slightly darker layer with a top border, set apart from the navigation: the sync row (a state glyph, *Synced 10:12* / *Syncing…* / *Sync paused*, and the manual refresh button; no dot and no button shape, so it does not read like the session) and below it a **Log out** outline button. Log out asks first (an `alertdialog`: *Log out of Lectica?*, Cancel focused, Log out primary; Escape or Cancel return focus to the button) and then runs the regular sign-out (credentials and cached schedule removed, sign-in screen). When the session has expired or is signed out the button is replaced by the amber *Session expired* / *Signed out* row that opens sign-in. Settings' own Sign out button keeps working without the extra question. The Theme/Space quick-switcher (v1.1+) joins the footer later.
- **Top Context Bar (`48px` height):**
  - View title, context controls (e.g., `Week` / `Day` toggle and period selector `<` · `Today` · `>` on Schedule, today's date on the Dashboard, or Preset/Edit controls on Space), and density toggle (v1.1+).
- **Phone layout** (Android, shorter side under 600 pt): a bottom tab bar with the first four views (Dashboard, Schedule, Assignments, Homework) and **More**, a bottom sheet listing Changes, Absence, Grades and Settings (52 pt rows). More reads as the current tab while one of those views is open, carries their amber dot (unread changes, a session to renew) and says so in its accessible name. Back closes the sheet first (focus returns to More), as it does for the other sheets; from any other view Back returns to the Dashboard, and on the Dashboard it leaves the app.

### 6.0 Dashboard (`1`, start view)
A fixed overview (no customising; the configurable Space of §4 is v1.1+). Six cards, each a named group with a level-2 heading and a link that opens its full view (focus moves to that view's navigation item):
- **Now and next:** the lesson running now (*Now · until 11:35*) and the next one, large, with time, room, teacher and the change badges; a press opens the lesson slide-over. Links to Schedule (today).
- **Rest of today:** the remaining lessons of the day after those two, with time, subject and room (`+N more` past five). The subject takes the row's width (at most two lines) and the room and change marks sit on a muted line under it, like the deadlines' class line, so a long room never squeezes a long subject. Links to Schedule.
- **Upcoming deadlines:** open hand-ins, soonest first (up to four), with the due date tinted by urgency; a press opens Assignments on that row. Without the school Microsoft account it says how to connect instead. Links to Assignments.
- **Recent changes:** the three newest high-priority changes, an unread dot on the unseen ones, and `+N more`. Links to Changes.
- **Upcoming tests and exams:** up to three: subject, exam or internal test, written or oral, the next slot and how far off it is. Links to Grades.
- **Sync:** last sync (or the error), the Studica session and the school Microsoft account, and a Sync now button. Links to Settings.

Two columns (lessons, today and sync on the left; deadlines, changes and exams on the right) from about 700 px of content width; one column in order of urgency on narrow windows and the phone. Each card keeps loading, unavailable (not connected) and empty states apart.

### 6.1 Login View (Native MitID QR)
- Centered single-column card (`380px` max width).
- **Step 1:** MitID username input + *"Continue"* button. Helper note: *"Lectica never asks for your password."*
- **Step 2:** Crisp, high-contrast **alternating QR code** rendered directly on a Rune canvas with a subtle pulsing border and *"Scan with MitID app"* prompt.
- **Error State (STIL Bot Check):** Dedicated inline banner if `security-check.stil.dk` triggers, instructing the user to disable VPN/proxy and retry.

### 6.2 Full Schedule View
- **Week / Day Toggle:** A segmented `Week` | `Day` control in the top context bar switches modes; the `<` / `>` selector then steps by week or by day. The chosen mode is remembered between launches.
- **Week Grid (Default on desktop):** 5-column Mon–Fri time grid (`08:00–16:00`, auto-expanding if early/late modules exist).
- **Day View:** A single full-width column for one day, using the same time axis, with each lesson block expanded to show teacher name, full notes and attached homework inline.
- **Lesson Block Anatomy:**
  1. Top row: Subject name (bold) + right-aligned room code.
  2. Second row: Teacher initials + time range (if non-standard).
  3. Bottom/badge row: Change delta (`Room: 2.14`) or homework indicator.
- **Detail Slide-Over:** Clicking any lesson opens a lightweight side panel showing full notes, attached homework, teacher name, and change history without leaving the week grid.

### 6.3 Assignments (`3`) and Homework (`4`) Views
- Two separate views with the same layout: **Assignments** lists the hand-ins, **Homework** the homework (mostly reading for a lesson). There is no mixed list.
- Each list is grouped by urgency: **Overdue**, **Due Today**, **This Week**, **Upcoming**, **Earlier**, **Done** (a group without items is left out). Earlier holds homework whose lesson has passed without being ticked off: homework is reading for a lesson, few students tick it, and calling it overdue would fill the list with red all year. Hand-ins are never Earlier. Earlier and Done list the newest first and show the first eight behind a *Show N earlier* button.
- A *Hide finished work* switch (shared by both views) sits above the list.
- Each row shows due date/time, subject badge, title, and completion/submission status.

### 6.4 Change Log View
- Reverse-chronological feed of all diffs detected by `studica-core`: high priority (`LessonCancelled`, `RoomChanged`, `TimeShifted`, `LessonAdded`) and low priority (`TeacherChanged`, `NoteUpdated`, shown with the muted treatment from §2).
- Ensures students can review every change even after dismissing an OS toast notification.
- The feed is centred with a 900 px maximum width, like the other views, so it does not stretch across a wide window.

### 6.5 Absence View (`6`) and 6.6 Grades View (`7`)
- Two views rendering the app state's `absence` (Absence) and `grades` (Grades), fetched from Studica's Teams statistics; field meanings and assumptions in [`docs/research/STUDICA_API.md`](research/STUDICA_API.md). Absence keeps the absence figures, the absence chart and the absence calculator; Grades holds the upcoming tests and exams, the grades with their trend charts and the grade calculator. When only one of the two has synced, the other view names what is missing.
- **Upcoming tests and exams (Grades):** published exams (`snapshot.exams`, from the Studica schedule, so they show without the Microsoft sign-in) come first on the Grades page, soonest first: subject, exam or internal test, oral or written, every slot's date, time and activity (exam or other), exam and preparation rooms, and how far off the next slot is. An exam drops off when its last slot has ended. The dashboard shows them too. The day heading of the schedule carries a small exam mark (tooltip and accessible name list the subjects). Exams sit with the grades because they are time-bound events tied to grades, not hand-ins, and Assignments is empty without the Microsoft sign-in.
- **Absence overview:** the total absence percentage large, a gauge from 0 to 30 % with a line at the fixed 10 % mark, and the full/partial registration counts (a total in hours only when the data has one), then a per-subject table (subject, percent, hours, registrations, partial registrations) sorted by percentage, highest first, with tabular figures (§3); missing values show as a dash. A small "Above 10 %" badge marks subjects (and the total) at or above the mark. v1.0 ships the one fixed mark, presented as a guide and never as a school rule; configurability follows the dashboard in v1.1+. In a narrow window the table stacks into one block per subject.
- **Grades section:** grades grouped per subject (subjects alphabetical), newest first: the latest grade large on the Danish 7-step scale (`12`/`10`/`7`/`4`/`02`/`00`/`-3`, tabular figures) with its kind badge (term / annual / exam), date and teacher comment, then the earlier grades of that subject as a compact history. Unknown grade kinds render as their raw code instead of a guessed label, and an entry with an empty label shows a dash. When at least two subjects have a grade on the 7-step scale, the estimated exam average is shown (weighted by level as the exam result is, A 2 / B 1.5 / C 1, from each subject's newest standing grade and its exam grades), labelled as an estimate and not the official result.
- Empty state: explains that absence and grades need a Microsoft (Teams) sign-in (same states and connect sheet as §6.3: connect, session expired, sign-in pending) and stay empty until the first statistics sync; when earlier figures exist and the session expired, they stay on screen under a notice. §4's `absence_meter` dashboard widget is v1.1+.
- **Charts:** (1) *Absence against the 10 % line*: one horizontal bar per subject (highest first) on a shared 0 to 20 % axis (it grows in steps of 5 % when a subject needs more), the neutral 10 % line ticked across every bar, the figure beside each bar, and the table below keeping hours and registrations. Bars mirror in right-to-left languages (zero on the right). (2) *Grade trend*: for a subject with at least two dated grades on the 7-step scale, a small dot-and-line plot (time proportional, newest dot larger, the scale's ends labelled `12` and `-3`) next to a sentence ("Up from 7 to 10", "Steady at 7"). Its time axis stays left to right in every language, deliberately. Each chart is one accessible group whose name and description carry the numbers; colour is never the only cue (figures, tick, outlined estimate bar, sentence). No absence-over-time chart: Studica's statistics carry no dated absence registrations, so none is invented.
- **What if I miss lessons? (calculator):** below the absence figures, when the cached schedule has coming lessons. Coming (not started, not cancelled) lessons of the scheduled window are grouped per day as checkbox chips (tick plus fill when marked; a lesson already under way cannot be marked — the projection counts a missed lesson in full). The chips are one Tab stop: the arrows rove between them and Space or Enter toggles the focused one. Beside them (above them on narrow windows) the results card, labelled *Estimate*, shows how many lessons and hours are marked, the total now and with the marked lessons (with the Above/Below 10 % badge and the change in percentage points), the estimate for attending everything until the window's last day, and per-subject bars (solid now, outlined estimate) for the subjects whose figure can be derived. Nothing marked shows a hint instead; no derivable total says so in place of the total block and the per-subject bars still show whenever a subject has an estimate. Marks live only in memory, update the result live (a polite status message) and are cleared by leaving the view (`Clear marks` empties them at once). The assumptions (percentage is absent time over lesson time held so far, held time derived from hours and percentage, the whole window counts as held, a missed lesson counts in full, subjects matched by name) are in `studica_core::whatif` and summarised on screen.
- **What if I get… (grade calculator):** below the grade list. Two cards side by side on wide windows (builder and "What do I need?" on the left, the *Estimate* results card on the right) and stacked on narrow windows and the phone. The builder uses the segmented radio groups (subject chips wrap — one entry per subject exactly as the projection groups them, so case and spacing never split one; the seven 7-step values, always left to right), a primary Add grade button and a removable list; the Add grade button is disabled with a reason at the twelve-grade cap or when no subject exists (the subject picker is then omitted rather than rendered empty). The results card shows now and with-added figures large, the change in words (never colour alone, and rounded as the two figures are shown), per-subject rows and a footnote on the level weighting (A 2, B 1.5, C 1). The overall figures and the inverse's sentence are polite `status` regions. Steppers are ghost buttons labelled for assistive technology (lower or raise the target by 1 or 0.1, one more or fewer grade).
- **Charts:** (1) *Absence against the 10 % line*: one horizontal bar per subject (highest first) on a shared 0 to 20 % axis (it grows in steps of 5 % when a subject needs more), the neutral 10 % line ticked across every bar, the figure beside each bar, and the table below keeping hours and registrations. Bars mirror in right-to-left languages (zero on the right). (2) *Grade trend* (Grades): for a subject with at least two dated grades on the 7-step scale, a dot-and-line plot spanning the subject card (sentence beside it on wide windows, below it on narrow ones and the phone; first and last date under the axis) (time proportional, newest dot larger, the scale's ends labelled `12` and `-3`) next to a sentence ("Up from 7 to 10", "Steady at 7"). Its time axis stays left to right in every language, deliberately. Each chart is one accessible group whose name and description carry the numbers; colour is never the only cue (figures, tick, outlined estimate bar, sentence). No absence-over-time chart: Studica's statistics carry no dated absence registrations, so none is invented.
- **What if I miss lessons? (calculator):** below the absence figures, when the cached schedule has coming lessons. Coming (not ended, not cancelled) lessons of the scheduled window are grouped per day as checkbox chips (tick plus fill when marked). Beside them (above them on narrow windows) the results card, labelled *Estimate*, shows how many lessons and hours are marked, the total now and with the marked lessons (with the Above/Below 10 % badge and the change in percentage points), the estimate for attending everything until the window's last day, and per-subject bars (solid now, outlined estimate) for the subjects whose figure can be derived. Nothing marked shows a hint instead; no derivable figure (no absence registered yet) says so and still counts the marked lessons. Marks live only in memory, update the result live (a polite status message) and are cleared by leaving the view (`Clear marks` empties them at once). The assumptions (percentage is absent time over lesson time held so far, held time derived from hours and percentage, the whole window counts as held, a missed lesson counts in full, subjects matched by name) are in `studica_core::whatif` and summarised on screen.
- **What if I get… (grade calculator):** below the grade list. Two cards side by side on wide windows (builder and "What do I need?" on the left, the *Estimate* results card on the right) and stacked on narrow windows and the phone. The builder uses the segmented radio groups (subject chips wrap; the seven 7-step values, always left to right), a primary Add grade button and a removable list; the results card shows now and with-added figures large, the change in words (never colour alone), per-subject rows and a footnote on the level weighting (A 2, B 1.5, C 1). The overall figures and the inverse's sentence are polite `status` regions. Steppers are ghost buttons labelled for assistive technology (lower or raise the target by 1 or 0.1, one more or fewer grade).

---

## 7. System Tray & Notifications

### Tray Menu
- **Header (non-clickable):** Next class summary — e.g., `Next: Matematik A · 10:05 · Lok. 214` (or `No more classes today`).
- **Actions:** `Open Lectica`, `Sync Now`, `Pause Notifications`, `Quit`.
- **Icon States:**
  - `tray-idle`: Monochrome/standard app icon.
  - `tray-alert`: Red/amber dot badge when a session expires (`401`) or an unread high-priority change occurs.

### Notification Formatting

Rendered from the message catalogs in the interface language (§2a), from the structured notification the core produces:

- **Single Change:**
  - Title: `Matematik A — Cancelled` / `Matematik A — Aflyst`
  - Body: `Today 08:15–09:45 (originally Lok. 214)` / `I dag 08:15–09:45 (oprindeligt Lok. 214)`
- **Coalesced Changes:**
  - Title: `3 schedule changes today` / `3 ændringer i skemaet i dag`
  - Body: `2 lessons cancelled, 1 room change (Fysik B -> Lab 2)` / `2 lektioner aflyst, 1 lokaleændring (Fysik B → Lab 2)`

### Reminders, new grades and the weekly preview

Three further notifications, each with its own toggle in Settings and all silenced by Pause notifications. Each is announced at most once; what was announced is stored in the local cache.

- **Deadline reminders** (default on): for a hand-in not yet handed in or homework not done, at 18:00 the evening before and, if still open, three hours before the deadline (never earlier than 07:00 on the deadline day, and skipped when it would lead by under 30 minutes). Several due items are one notification; handed-in, done and passed items never remind, and a moved deadline reminds again. Title `Deadline: Opgave 2 (Matematik A)` or `3 deadlines coming up`, body `Due tomorrow at 08:00` or one line per item (four at most, then `+2 more`). Homework text is never shown.
- **New grades** (default on): `New grade in Matematik`. The grade itself appears only when **Show the grade in the notification** is on (default off, so a locked screen never shows it); otherwise the body says to open the app. Several grades in one sync are one notification. The first sync after sign-in, after reconnecting the school Microsoft account or after the toggle was off records the existing grades silently, so there is no flood.
- **Weekly preview** (default on): Sunday from 19:00, one notification `The week ahead` with the counts of schedule changes already known (not counting cancellations), cancelled lessons, open deadlines and exams in the coming Monday-to-Sunday week; nothing is sent when all are zero. It stays due until Monday 07:00 in case the device was off. Tapping a notification opens the app on the schedule as usual; it does not jump to the next week.

The desktop poller wakes for the next reminder or Sunday 19:00 instead of waiting out its adaptive interval; the Android sync job (every 30 minutes) delivers them on its next run, so they can arrive up to that much late.

---

## 8. Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `1` – `7` | Switch primary views in sidebar order (Dashboard, Schedule, Assignments, Homework, Changes, Absence, Grades) |
| `Left` / `Right` | Previous / next week or day (in Schedule view, following the Week / Day toggle) |
| `T` | Jump to today / current week |
| `R` | Force background sync |
| `Escape` | Close detail panel / modal (the command palette, the calendar, the Microsoft sheet, the Log out question, the phone's More sheet) |
| `Ctrl+K` (`Cmd+K` on macOS) | Open (or close) the command palette: type to find a view, lesson (by subject, room or teacher code), assignment, homework, grade or exam subject, or an action (sync, today, Week / Day, calendar, language). `Up` / `Down` move, `Enter` runs, `Escape` closes. On the phone layout the top bar's search button opens it instead |

---

## 9. Rune Implementation Notes

- **Renderer:** Hardware `wgpu` by default; automatic fallback to Rune's software renderer on older school laptops.
- **Theme Tokens (v1.0):** Semantic tokens live in `crates/lectica/src/ui/theme.rs`.
- **Config Module (v1.1+):** Keep `ThemeConfig`, `DashboardConfig`, and `ShareBundle` deserialization/clamping isolated in `crates/lectica/src/config/` with unit tests covering malformed TOML, out-of-bounds grid widgets, and unknown `schema_version` / widget IDs.
- **Visual Regression:** Capture headless PNG snapshots of the Week Grid and Day View (normal, cancelled, room-changed and minor-change states) and the MitID QR screen in `crates/lectica` tests to catch layout regressions early; add the Space Dashboard once it lands in v1.1.