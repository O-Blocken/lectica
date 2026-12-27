# Changelog

Entries are maintained for user-visible changes and contributor-relevant improvements as they land. Group related commits into concise notes here; list the source commit hashes in the pull request for traceability.

## Unreleased

### Added

- `lectica-mcp`, a read-only MCP server that lets an AI assistant on your own computer read the cached schedule, changes, exams, assignments and homework. It is off until you turn it on under Settings > AI assistants, with separate switches for absence and grades. It is not in the installers yet (see `docs/MCP.md`).
- Nightly builds: every push to the `nightly` branch publishes a GitHub pre-release with Linux AppImages (x86_64, aarch64), the Windows installer and portable zip, and Android APKs (arm64-v8a, x86_64), built on the project's self-hosted runners. The Windows exe can now be cross-compiled from Linux (`nix develop .#windows`) with its icon and version resource.
- A desktop **Use software rendering** switch under Settings → Graphics keeps the window on the CPU renderer instead of the graphics card, for machines whose GPU driver flickers, shows a blank window or crashes. It applies from the next start; `RUNE_CPU_FIRST` still overrides it for one run.
- Desktop Calendar settings can now save open assignment and homework deadlines to a separate .ics file with events marked private. Export counts reflect the events written after duplicate lessons are removed.
- Greenlandic (Kalaallisut) and Faroese interface languages, as machine-assisted drafts awaiting fluent-speaker review (like the other community translations).
- Sign in through the Studica MitID route and sync the real schedule, with school selection, refresh handling, and offline replay coverage.
- Danish and English interface catalogs, system-language selection, and a language preference in Settings.
- Arabic, Ukrainian, Turkish, Polish, Somali, Urdu and Persian interface languages. Arabic, Urdu and Persian mirror the whole layout right to left. The translations are machine-assisted and await review by native speakers.
- Keyboard and screen-reader support across the main views, including focus management, live regions, and layouts for narrow windows.
- Browse any schedule week or day with a localized calendar picker; weeks outside the regular polling window load from the local cache first and fetch only their missing date ranges without creating historical change notifications.
- Assignments and homework: a unified list of hand-ins and homework grouped by urgency (overdue, due today, this week, upcoming, done) with filters, due dates, status and attachment marks, in English and Danish. A second sign-in with the school Microsoft account (device code, shown large with a copy button, a countdown and a clear message for every failure, such as a school policy blocking it) connects it; Settings shows the connection and can disconnect it, and lessons list their homework in the detail panel.
- Absence & grades view (key `5`, English and Danish): the total absence with a neutral 10% line, a per-subject table (percentage, hours, registrations) sorted by absence, and per-subject grades on the Danish 7-step scale with the latest grade large, the earlier ones, kind, date, comment and a clearly labelled simple average. Published exams show on the same page, without the Microsoft sign-in, and mark their days in the schedule. The Microsoft connect prompt and Disconnect now cover absence and grades too.
- Absence & grades charts and a "What if I miss lessons?" calculator: per-subject absence as bars against the neutral 10% line, a small grade trend per subject on the 7-step scale, and a local calculator where you mark coming lessons from the cached schedule to see an estimate of your total and per-subject absence next to the current figures, updating as you mark. The estimate states its assumptions, nothing is saved or sent, and the marks reset when you leave the view. All nine interface languages; the charts mirror right to left, except the grade trend's time axis.
- A "What if I get…" grade calculator on Absence & grades: it shows the current average overall and per subject, lets you add hypothetical 7-step grades per subject (and remove each one) to see the new average and the change, and answers "what do I need?" with the least average the next grades must reach for a target, rounded up to a step, or says it is not possible. Studica sends no weights, so every grade counts once and the screen says so; results are labelled as estimates, update in a polite status region, are never saved and reset when you leave the view. All nine interface languages, right to left included.
- Android app (`nix develop .#android`, `scripts/android.sh`), built from the same Rune UI without Gradle: saved login in the Android Keystore, schedule-change notifications, background sync every 30 minutes while signed in, an optional fingerprint, face or screen-lock unlock, and a phone layout: a bottom tab bar instead of the sidebar, the schedule as a day or week agenda, a full-width lesson panel, Back that returns to the schedule before leaving, swiping between days or weeks, haptic ticks and a visible sync. The desktop layout is unchanged. Sign-in has an Open MitID app button on the phone.
- Export your schedule to a calendar app on the desktop: Settings > Calendar saves the next eight weeks (as far as they are cached) as an `.ics` file with lessons, exams and school events, cancelled lessons marked as cancelled, and stable event ids so importing a newer file updates events instead of duplicating them. The Android app has no export yet.
- Deadline reminders (the evening before and three hours before an open hand-in or homework, coalesced), new-grade notifications (the grade itself hidden unless a setting allows it; existing grades are recorded silently) and a Sunday-evening weekly preview, each with its own Settings toggle, in all nine languages, on desktop and Android. What was announced is stored in a new `announced` cache table, so nothing repeats; the desktop poller wakes for the next reminder.
- Android app (`nix develop .#android`, `scripts/android.sh`), built from the same Rune UI without Gradle: saved login in the Android Keystore, schedule-change notifications, background sync every 30 minutes while signed in, an optional fingerprint, face or screen-lock unlock, and a phone layout: a bottom tab bar instead of the sidebar, the schedule as a day or week agenda, a full-width lesson panel, Back that returns to the schedule before leaving, swiping between days or weeks, haptic ticks and a visible sync. The desktop layout is unchanged. Sign-in has an Open MitID app button on the phone. The calendar is a bottom sheet and the school Microsoft sign-in a full-screen dialog, with 48 dp touch targets; Back closes them.
- Light mode: Settings > Appearance offers System (follows the OS, and the device's dark mode on Android), Dark and Light, applied at once and remembered; both palettes meet WCAG AA contrast.
- `scripts/android.sh release` builds an optimised APK signed with your own keystore (see `docs/RELEASING.md`).
- Android home-screen widget: the lesson in progress or the next one with its room and times, the rest of today, cancelled, room-changed, moved and new lessons marked, a count of today's changes, and an "open the app" prompt when signed out or expired. It follows the system light or dark theme and the app's language (Arabic, Urdu and Persian mirror it), shows more lessons when resized taller, redraws after every sync and at lesson boundaries, and opens the app when tapped.
- Command palette: `Ctrl+K` (`Cmd+K` on macOS) opens a search over the views, the cached schedule's lessons (by subject, room or teacher code), assignments and homework, the subjects of grades and exams, and actions (sync now, today, Week / Day, the calendar, switching language). Matching ignores case and accents in every language (`o` finds `ø`, `ae` finds `æ`, Arabic vowel marks and letter variants are folded), ranks prefixes above word starts above substrings, and keeps the best result highlighted as you type. Arrow keys move, Enter runs, Escape closes and returns focus; a lesson opens on its day with its detail panel. It is a combobox with a listbox for screen readers and announces the result count. On Android's phone layout a search button in the top bar opens it full screen.
- Windows installer and portable package, application and tray icons, and a release checklist.
- Persisted Studica lookups and bounded cache retention, with maintenance scheduled after successful syncs.
- Property-based tests for schedule diffing, notification coalescing, and SRP encoding, plus schema-drift tests for API models.
- Offline HAR sanitizing, verification, endpoint inventory, and anonymized fixture extraction tools.
- Developer tooling: `cargo nextest run --workspace` (with a slow-test timeout config), `divan` benchmarks for the schedule diff, notification coalescing and the cache (`cargo bench -p studica-core`), `insta` snapshots of the accessibility tree of key scenes in English and Arabic (`cargo insta review`), and `cargo-machete` and `cargo-bloat` in the Nix dev shell; see `docs/DEVELOPING.md`.

### Changed

- Navigation restructure. The app opens on a new Dashboard (key `1`): the lesson now and next, the rest of today, upcoming deadlines, recent high-priority changes, upcoming tests and exams and the sync state, each card linking to its full view. Hand-ins and homework are two separate views (Assignments, Homework) instead of one mixed list with a filter. Grades move out of Absence into their own Grades view with a wider grade trend (now with a date axis), the grade calculator and the upcoming tests and exams (with each slot's activity). The views are numbered in sidebar order: 1 Dashboard, 2 Schedule, 3 Assignments, 4 Homework, 5 Changes, 6 Absence, 7 Grades, for the number keys, the command palette and the phone tabs. The sidebar puts Settings under the views and a footer below a separator with the sync state and a Log out button that asks before signing out (the session chip is gone). On the phone the tab bar shows four views and More, a sheet with the rest that Back closes; Back from a view now returns to the Dashboard. The Changes feed is centred with a maximum width. Times inside right-to-left text (Arabic, Urdu, Persian) now read left to right in the Changes feed, the exam lists and the dashboard. All nine interface languages.
- Refresh-token storage now handles Windows credential-size limits, while sign-out clears cached user data and prevents silent refresh if credential deletion fails.
- Login screens now explain distinct failure states, support Escape in the school picker, and present the MitID approval flow more clearly.
- Optional API fields accept explicit `null`, and Studica session normalization accepts numeric values.
- The first schedule snapshot is treated as a baseline, so initial sync does not report existing lessons as changes; poller pause and resume controls live in `studica-core`.
- Schedule notifications are structured in the core and rendered in the selected interface language.
- Teams work syncs reuse one HTTP client and function-key cache per school instead of rediscovering them on every poll; bounded response reads reserve only an announced length that already fits their cap.
- Build and contributor guidance now covers the full workspace, offline HAR tests, Ubuntu setup, and dependency auditing.

### Performance

- Closing the window to the tray now releases the renderer, GPU device and surface instead of keeping them for an instant reopen.
- A background poll that finds the schedule unchanged no longer diffs it or rewrites the cache: it compares one digest of the fetched window against the stored one and stops there (the view's own snapshot read from the cache is unchanged). One unchanged poll of a ten-school-day window went from 866 allocations (78 KB) to 9 (0.4 KB).
- Localized strings are formatted without a per-call argument list allocation; a week-view rebuild allocates about 7% less.
- Allocation budgets (`dhat`) guard the unchanged poll cycle and the week-view rebuild, and `docs/DEVELOPING.md` describes how to measure memory.

### Fixed

- Right-to-left languages: the calendar's arrow keys follow the mirrored grid, the period buttons name the arrow that really steps them, and the MitID sign-in screens stay left to right while the lock screen still mirrors.
- Light-mode sign-in: the username field's border and placeholder meet their promised contrast, and the QR tile has an edge instead of sitting white on white.
- The phone calendar sheet is height-capped and scrolls its grid, so its month header stays on screen in landscape windows and at larger text sizes.
- Command palette: opening it replaces the lesson detail and the calendar (one dialog at a time), it closes on sign-in, sign-out and expiry, choosing Settings returns to the view it was opened from, the card keeps its field and footer on screen in short and zoomed windows, and its result list is built once per open instead of rebuilt every frame.
- `Lectica.exe` now carries the application icon (Explorer, taskbar, Alt+Tab and the window title bar) and a version resource with the product name and file version.
- Absence what-if: the lesson chips are one Tab stop (arrows move between them, Space or Enter toggles), only lessons that have not started can be marked, and per-subject estimates show even when no total can be derived; the total follows Studica's reported total absence hours when present.
- Grades what-if: the subject picker matches the projection's subject grouping, "Add grade" is disabled with a reason at the twelve-grade cap or without a subject, and the change figure is rounded like the figures shown.
- Small absence bars and the gauge keep their exact share of the track, so they line up with the 10 % tick.
- The calendar export emits one event per lesson id, keeps an exam slot's id when its day's slots are reordered, and clears a stale outcome when the save dialog is opened or cancelled; the save dialog's file-type filter is translated.
- Unpausing notifications syncs at once instead of waiting for the next scheduled poll.
- The Windows installer uses the packaged icon for the Start Menu and desktop shortcuts and the Windows Settings entry, and removes it on uninstall.
- Deadline reminders and the weekly preview that come due while notifications are paused are no longer silently used up: after unpausing, the ones still relevant are delivered. Two identical-looking grades on the same day are now both announced, and reminder wake-ups stay on time across daylight-saving changes.
- Show published exams up to 12 months ahead in Absence & grades, including when you reopen the app offline.
- Keep sign-in responsive when MitID returns oversized QR or SRP values, and limit how much oversized homework HTML is processed. Script and style content stays hidden even when the opening tag ends with a slash.
- Linux: the AppImage documentation lists `fuse3` (needed by the AppImage runtime on Ubuntu 24.04) instead of `libfuse2t64`, and the desktop entry sets `StartupWMClass` so docks and launchers match the window.
- Android rejects certificate-path validation failures except an undetermined revocation status. Scheduled sync resumes after the app's worker exits, and the home-screen widget hides schedule details while biometric lock is enabled. The widget shows upcoming lessons at its default size, counts every hidden lesson and refreshes when a schedule window finishes loading.
- Match the MitID initialization and SRP request shapes, and tolerate protocol error responses while replaying the login chain.
- Distinguish login failures after MitID approval and improve sync-error diagnostics.
- Center the username input vertically in the sign-in flow.
- Render homework HTML descriptions as readable plain text instead of showing raw markup under lessons.
- Keep notification ordering deterministic when lesson IDs, times and event kinds tie.
- Close sanitization and verification gaps found during HAR review, including whole-name pseudonymization and JWT-header validation.

### Security

- Harden login transport with bounded responses, timeouts, origin restrictions, same-ticket retries, constant-time state validation, and value-free diagnostics.
- Redact and zeroize sensitive token data, store long refresh tokens in checksummed credential chunks, and separate demo cache data from real data.
- Update `serde_json` to address two advisories, including a deeply nested JSON stack-overflow risk.
- Improve HAR capture sanitization for secrets, personal data, hidden HTML inputs, inline scripts, and private metadata; add residual-data verification.

### Documentation

- Document the mapped Studica API and login chain, Ubuntu setup and verification, the bilingual UI, accessibility work, bounded storage, packaging, fuzz and property tests, and dependency audit findings.
- Add contributor guidance for AI coding agents and record HAR review fixes in the architecture map.
