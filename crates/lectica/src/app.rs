//! Application state and the messages that mutate it. Views read `App`; handlers call its
//! methods. Nothing here touches Rune's element tree, so navigation and keyboard rules are unit
//! tested directly.

use crate::backend::{
    BackendCommand, BackendConnection, BackendEvent, CalendarExportError, CalendarKind,
    SnapshotData, WindowData, WindowState,
};
use crate::demo;
use crate::i18n::{self, I18n};
use crate::microsoft::MicrosoftSignInError;
use crate::palette::Palette;
use crate::platform::notify::NotificationDispatcher;
use crate::platform::tray::TrayController;
use crate::settings::{LanguagePref, Settings, ThemePref};
use crate::timeline;
use crate::ui::date_picker::Picker;
pub use crate::ui::login_flow::{Login, LoginStep};
use crate::ui::ms_connect::{self, MsPanel, Phase};
use jiff::civil::{Date, DateTime};
use rune::{Key, KeyEvent, Mods, Tx};
use std::collections::BTreeSet;
use std::time::Duration;
use studica_core::model::{
    AbsenceSummary, Assignment, Grade, Homework, Lesson, LessonId, Priority, ScheduleEvent,
    ScheduleSnapshot,
};

/// Top-level screen: the app shell, or the sign-in flow that replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Main,
    Login,
}

/// Primary views in the sidebar, numbered `1`-`7` in sidebar order (DESIGN §6, §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The start view: the next lesson, today, deadlines, changes, exams and the sync state.
    Dashboard,
    Schedule,
    /// Hand-ins only.
    Assignments,
    /// Homework only (mostly reading for a lesson), apart from the hand-ins.
    Homework,
    Changes,
    /// Absence figures, the absence chart and the absence "what if".
    Absence,
    /// Grades, their trends, the grade "what if" and the upcoming tests and exams.
    Grades,
    /// Reached from the sidebar's Settings button; has no shortcut number.
    Settings,
}

impl View {
    /// The numbered primary views in sidebar order (Settings sits apart from them).
    pub const ALL: [View; 7] = [
        View::Dashboard,
        View::Schedule,
        View::Assignments,
        View::Homework,
        View::Changes,
        View::Absence,
        View::Grades,
    ];

    pub fn title_key(self) -> crate::i18n::Key {
        match self {
            View::Dashboard => i18n::k::VIEW_DASHBOARD,
            View::Schedule => i18n::k::VIEW_SCHEDULE,
            View::Assignments => i18n::k::VIEW_ASSIGNMENTS,
            View::Homework => i18n::k::VIEW_HOMEWORK,
            View::Changes => i18n::k::VIEW_CHANGES,
            View::Absence => i18n::k::VIEW_ABSENCE,
            View::Grades => i18n::k::VIEW_GRADES,
            View::Settings => i18n::k::VIEW_SETTINGS,
        }
    }

    /// The sidebar's and tab bar's visible label; every view's name is short enough to show
    /// in full.
    pub fn nav_key(self) -> crate::i18n::Key {
        self.title_key()
    }

    pub fn shortcut(self) -> Option<char> {
        match self {
            View::Dashboard => Some('1'),
            View::Schedule => Some('2'),
            View::Assignments => Some('3'),
            View::Homework => Some('4'),
            View::Changes => Some('5'),
            View::Absence => Some('6'),
            View::Grades => Some('7'),
            View::Settings => None,
        }
    }

    pub fn from_shortcut(c: char) -> Option<View> {
        View::ALL.into_iter().find(|v| v.shortcut() == Some(c))
    }

    pub fn key(self) -> &'static str {
        match self {
            View::Dashboard => "nav/dashboard",
            View::Schedule => "nav/schedule",
            View::Assignments => "nav/assignments",
            View::Homework => "nav/homework",
            View::Changes => "nav/changes",
            View::Absence => "nav/absence",
            View::Grades => "nav/grades",
            View::Settings => "settings",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Week,
    Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Active,
    Expired,
    /// The user chose Sign out; the backend drops the stored credentials.
    SignedOut,
}

/// The Microsoft (Teams) side of the session, for the assignments/homework data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicrosoftStatus {
    /// No Microsoft session; assignments and homework stay empty.
    SignedOut,
    /// A device code is waiting for the user: show `user_code` at `verification_uri` before
    /// `expires_at` (Danish wall-clock).
    AwaitingCode {
        user_code: String,
        verification_uri: String,
        expires_at: DateTime,
    },
    /// Signed in; assignments/homework sync on the regular poll schedule.
    SignedIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStatus {
    Idle,
    Syncing,
    Paused,
    Failed,
}

/// The outcome of the last "Export to calendar" (Settings shows it under the button).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarExport {
    Idle,
    /// The file was written; the number is how many events it holds.
    Saved(usize),
    /// Nothing is cached for the export range yet.
    Empty,
    Failed,
}

/// One detected change with the moment the poller noticed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeEntry {
    pub detected_at: DateTime,
    pub event: ScheduleEvent,
    /// Whether the user has seen it in the Changes feed; drives the sidebar dot.
    pub seen: bool,
}

/// Where "now" comes from: a fixed demo instant (snapshots, tests) or the system clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    Fixed,
    System,
}

/// A schedule window the backend served for navigation, kept so that going back to a week
/// shows what was loaded last time while the backend revalidates it.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowsedWindow {
    pub snapshot: ScheduleSnapshot,
    pub state: WindowState,
}

/// How many navigated-to windows the app keeps in memory (the cache holds the rest).
const BROWSED_KEPT: usize = 8;

/// The "What if I get…" grade calculator's inputs. In memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradeWhatIf {
    /// Hypothetical grades as (subject, 7-step value), in the order they were added.
    pub added: Vec<(String, i32)>,
    /// The subject the next grade is added to; `None` means the first subject listed.
    pub subject: Option<String>,
    /// The 7-step value the next grade is added with.
    pub value: i32,
    /// Target average of the "what do I need" inverse, in tenths (`80` is 8.0).
    pub target_tenths: i32,
    /// How many more grades the inverse assumes.
    pub count: u32,
}

impl GradeWhatIf {
    /// The most hypothetical grades at once.
    pub const MAX_ADDED: usize = 12;
    /// The most grades the inverse can assume.
    pub const MAX_COUNT: u32 = 12;

    /// Moves the target by `tenths`, keeping it on the scale.
    pub fn nudge_target(&mut self, tenths: i32) {
        self.target_tenths = (self.target_tenths + tenths).clamp(-30, 120);
    }

    /// Changes the number of grades by `by`, within `1..=MAX_COUNT`.
    pub fn nudge_count(&mut self, by: i32) {
        let next = i64::from(self.count) + i64::from(by);
        self.count = u32::try_from(next.clamp(1, i64::from(Self::MAX_COUNT))).unwrap_or(1);
    }

    /// Adds a hypothetical grade (ignored when the list is full).
    pub fn add(&mut self, subject: String, value: i32) {
        if self.added.len() < Self::MAX_ADDED {
            self.added.push((subject, value));
        }
    }

    /// Takes the `index`th hypothetical grade out again.
    pub fn remove(&mut self, index: usize) {
        if index < self.added.len() {
            self.added.remove(index);
        }
    }
}

impl Default for GradeWhatIf {
    fn default() -> Self {
        Self {
            added: Vec::new(),
            subject: None,
            value: 7,
            target_tenths: 80,
            count: 2,
        }
    }
}

pub struct App {
    pub screen: Screen,
    pub view: View,
    pub mode: Mode,
    /// Any date inside the shown week (week mode) or the shown day (day mode).
    pub anchor: Date,
    pub clock: Clock,
    pub now: DateTime,
    /// The scheduled window (this week and the next): what the poller syncs and what the tray,
    /// the exam list and the change notifications read. Weeks outside it live in `browsed`;
    /// read the schedule through [`App::view_snapshot`].
    pub snapshot: ScheduleSnapshot,
    /// Weeks outside the scheduled window the user navigated to, oldest first.
    pub browsed: Vec<BrowsedWindow>,
    /// The calendar popover of the Schedule's period control.
    pub picker: Picker,
    /// The command palette (`Ctrl+K`, or the phone's search button).
    pub palette: Palette,
    /// The window last asked of the backend, so a window is requested once per visit.
    requested_window: Option<(Date, Date)>,
    /// Newest first.
    pub changes: Vec<ChangeEntry>,
    pub selected: Option<LessonId>,
    pub last_sync: Option<DateTime>,
    pub session: Session,
    /// Assignments from the Teams surface (empty until a Microsoft session syncs).
    pub assignments: Vec<Assignment>,
    /// Homework from the Teams surface (empty until a Microsoft session syncs).
    pub homework: Vec<Homework>,
    /// Absence summary from the Teams statistics call (`None` until it has synced).
    pub absence: Option<AbsenceSummary>,
    /// Grades from the Teams statistics call (empty until it has synced).
    pub grades: Vec<Grade>,
    /// The Microsoft (Teams) session state behind `assignments`/`homework`.
    pub microsoft: MicrosoftStatus,
    /// The category of the last failed Microsoft sign-in; cleared on a new attempt or success.
    pub microsoft_error: Option<MicrosoftSignInError>,
    /// The Microsoft session ran out after having been signed in (as opposed to never being
    /// connected): the Assignments view then says "reconnect" instead of "connect". Cleared by
    /// the next successful sign-in or an explicit disconnect.
    pub microsoft_expired: bool,
    /// The "Connect your school Microsoft account" sheet (open state, copy feedback, countdown).
    pub ms: MsPanel,
    /// Assignments and Homework views: finished work is left out (one switch for both lists).
    pub hide_done: bool,
    /// Assignments and Homework views: the Done group lists every finished item, not just the
    /// newest few.
    pub assignments_done_expanded: bool,
    /// The Homework view lists every item of its Earlier group, not only the newest.
    pub assignments_earlier_expanded: bool,
    /// The phone layout's "More" sheet (the views the tab bar has no room for) is open.
    pub more_open: bool,
    /// The sidebar's "Log out?" confirmation is open.
    pub logout_confirm: bool,
    /// Absence view: the coming lessons the student marked as missed in the "what if"
    /// calculator. Purely local and never stored: any navigation away from the view clears it.
    pub whatif_missed: BTreeSet<LessonId>,
    /// Grades view: the hypothetical grades and picker state of the "What if I get…" calculator.
    /// Purely local and never stored; cleared together with `whatif_missed`.
    pub grade_whatif: GradeWhatIf,
    pub login: Login,
    pub settings: Settings,
    /// The message catalogs and the current locale. Owned per `App` so tests can render any
    /// language in parallel.
    i18n: I18n,
    /// The view Settings returns to on Escape or Back.
    pub settings_from: View,
    pub sync_status: SyncStatus,
    pub last_error: Option<String>,
    /// The result of the last calendar export.
    pub calendar_export: CalendarExport,
    pub(crate) backend: Option<BackendConnection>,
    tray: Option<TrayController>,
    pub(crate) notifications: NotificationDispatcher,
    applied_settings: Settings,
    unseen_change_ids: Vec<i64>,
    pub(crate) sign_out_sent: bool,
    pub(crate) resume_needed: bool,
    pub(crate) demo_mode: bool,
    pub(crate) login_attempt: u64,
    pub(crate) microsoft_attempt: u64,
    /// The biometric app lock (Android; see `crate::lock`).
    pub lock: crate::lock::Lock,
    /// The phone layout (bottom tab bar, agenda schedule) is allowed: on for the Android build,
    /// never on desktop. Phone scenes set it to render the phone layout headless. It is used
    /// only while the window is phone-sized (`ui::phone::active`).
    pub phone: bool,
    /// The session state the platform hooks last saw (Android schedules or cancels its
    /// background sync job and asks for the notification permission on changes).
    platform_session: Option<Session>,
}

impl Default for App {
    fn default() -> Self {
        App::fixed_demo()
    }
}

impl App {
    /// Deterministic demo state: fixed "now", fixed week, English. Used by every headless
    /// scene (scenes may force another locale through `scenes::base`).
    pub fn fixed_demo() -> App {
        App::from_demo(Clock::Fixed, demo::fixed_now())
    }

    /// Demo data re-based onto the current week, with "now" following the system clock and the
    /// language negotiated from the OS's preferred languages.
    pub fn live_demo() -> App {
        let mut app = App::from_demo(Clock::System, system_now());
        app.set_language(LanguagePref::System);
        app
    }

    fn from_demo(clock: Clock, now: DateTime) -> App {
        let anchor = timeline::school_day(now.date());
        let monday = timeline::week_start(anchor);
        let data = demo::build(monday, now);
        App {
            screen: Screen::Main,
            // The dashboard is the start view (DESIGN §6.0).
            view: View::Dashboard,
            mode: Mode::Week,
            anchor,
            clock,
            now,
            snapshot: data.snapshot,
            browsed: Vec::new(),
            picker: Picker::closed(now.date()),
            palette: Palette::default(),
            requested_window: None,
            changes: data.changes,
            selected: None,
            last_sync: timeline::add_minutes(now, -8),
            session: Session::Active,
            assignments: Vec::new(),
            homework: Vec::new(),
            absence: None,
            grades: Vec::new(),
            microsoft: MicrosoftStatus::SignedOut,
            microsoft_error: None,
            microsoft_expired: false,
            // Fixed-clock scenes render the same frame every time: no ticking countdown.
            ms: MsPanel::new(clock == Clock::System),
            hide_done: false,
            assignments_done_expanded: false,
            assignments_earlier_expanded: false,
            more_open: false,
            logout_confirm: false,
            whatif_missed: BTreeSet::new(),
            grade_whatif: GradeWhatIf::default(),
            login: Login::new(),
            settings: Settings::default(),
            i18n: i18n::translator(),
            settings_from: View::Dashboard,
            sync_status: SyncStatus::Idle,
            last_error: None,
            calendar_export: CalendarExport::Idle,
            backend: None,
            tray: None,
            notifications: NotificationDispatcher::default(),
            applied_settings: Settings::default(),
            unseen_change_ids: Vec::new(),
            sign_out_sent: false,
            resume_needed: false,
            demo_mode: true,
            login_attempt: 0,
            microsoft_attempt: 0,
            lock: crate::lock::Lock::default(),
            phone: cfg!(target_os = "android"),
            platform_session: None,
        }
    }

    /// Build live UI state from the cache before the worker's first fetch.
    #[allow(clippy::too_many_arguments)]
    pub fn with_backend(
        initial: SnapshotData,
        settings: Settings,
        connection: BackendConnection,
        tray: Option<TrayController>,
        notifications: NotificationDispatcher,
        demo_mode: bool,
        startup_session: Session,
        startup_microsoft: MicrosoftStatus,
    ) -> App {
        let mut app = App::live_demo();
        app.demo_mode = demo_mode;
        app.login = if demo_mode {
            Login::new()
        } else {
            Login::real()
        };
        app.apply_settings(settings.clone());
        app.applied_settings = settings;
        app.backend = Some(connection);
        app.tray = tray;
        app.notifications = notifications;
        // The demo source serves its own assignments and homework: it counts as connected.
        app.microsoft = if demo_mode {
            MicrosoftStatus::SignedIn
        } else {
            startup_microsoft
        };
        app.apply_snapshot(initial);
        app.session = startup_session;
        app.screen = if startup_session == Session::Active {
            Screen::Main
        } else {
            Screen::Login
        };
        app.sign_out_sent = startup_session == Session::SignedOut;
        app.resume_needed = startup_session == Session::Expired;
        if startup_session == Session::Expired {
            app.notifications.session_expired(&app.i18n);
        }
        app.lock_on_start();
        app
    }

    /// The message catalogs at the current locale: every user-facing string goes through here.
    pub fn tr(&self) -> &I18n {
        &self.i18n
    }

    /// Switches the interface language at once (Settings: System, or any language the catalogs
    /// are translated into). The next frame renders in the new language; the preference is
    /// persisted like any other setting.
    pub fn set_language(&mut self, language: LanguagePref) {
        self.settings.language = language;
        self.i18n.set_locale(i18n::locale_for(language, &self.i18n));
    }

    /// Switches between the system-following, dark and light palettes at once; persisted like
    /// any other setting.
    pub fn set_theme(&mut self, theme: ThemePref) {
        self.settings.theme = theme;
    }

    /// Adopts loaded preferences: the remembered Week/Day mode and language apply at once.
    pub fn apply_settings(&mut self, settings: Settings) {
        self.mode = if settings.week_view {
            Mode::Week
        } else {
            Mode::Day
        };
        self.i18n
            .set_locale(i18n::locale_for(settings.language, &self.i18n));
        self.settings = settings;
    }

    // --- Navigation -------------------------------------------------------------------

    pub fn set_view(&mut self, view: View) {
        if self.view != view {
            self.clear_whatif();
        }
        self.view = view;
        self.selected = None;
        self.picker.close();
        self.more_open = false;
    }

    /// Opens or closes the phone's "More" sheet.
    pub fn toggle_more(&mut self) {
        self.more_open = !self.more_open;
        if self.more_open {
            self.picker.close();
        }
    }

    /// Asks before logging out (the sidebar's Log out); Settings' Sign out does not ask.
    pub fn ask_logout(&mut self) {
        self.picker.close();
        self.logout_confirm = true;
    }

    /// Cancels the "Log out?" confirmation.
    pub fn cancel_logout(&mut self) {
        self.logout_confirm = false;
    }

    /// Confirms it: the regular sign-out flow (credentials dropped, sign-in screen).
    pub fn confirm_logout(&mut self) {
        self.logout_confirm = false;
        self.sign_out();
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            if mode == Mode::Day {
                self.anchor = timeline::school_day(self.anchor);
            }
        }
        self.ensure_window();
        // The toggle is the remembered preference too, so the backend persists it.
        self.settings.week_view = mode == Mode::Week;
    }

    /// Opens Settings, remembering where Escape returns to.
    pub fn open_settings(&mut self) {
        if self.view != View::Settings {
            self.settings_from = self.view;
        }
        self.view = View::Settings;
        self.clear_whatif();
        self.selected = None;
        self.picker.close();
        self.more_open = false;
    }

    /// Forgets every "what if" input (marked lessons and hypothetical grades).
    pub fn clear_whatif(&mut self) {
        self.whatif_missed.clear();
        self.grade_whatif = GradeWhatIf::default();
    }

    /// Marks a coming lesson as missed in the absence calculator, or takes the mark off.
    pub fn toggle_whatif(&mut self, id: LessonId) {
        if !self.whatif_missed.remove(&id) {
            self.whatif_missed.insert(id);
        }
    }

    /// Leaves Settings for the view it was opened from.
    pub fn close_settings(&mut self) {
        if self.view == View::Settings {
            self.view = self.settings_from;
        }
    }

    pub fn toggle_sidebar(&mut self) {
        self.settings.sidebar_collapsed = !self.settings.sidebar_collapsed;
    }

    /// Previous (`-1`) or next (`1`) week or day, following the Week | Day toggle.
    pub fn step(&mut self, dir: i32) {
        self.anchor = match self.mode {
            Mode::Week => timeline::add_days(self.anchor, 7 * dir.signum()),
            Mode::Day => timeline::step_school_day(self.anchor, dir),
        };
        self.ensure_window();
    }

    /// The Monday-to-Sunday window that contains the anchor: what the backend is asked for.
    pub fn wanted_window(&self) -> (Date, Date) {
        let monday = timeline::week_start(self.anchor);
        (monday, timeline::add_days(monday, 6))
    }

    /// Whether the scheduled window holds every school day of the anchor's week.
    fn scheduled_holds_anchor_week(&self) -> bool {
        let (monday, _) = self.wanted_window();
        self.snapshot.from <= monday && timeline::add_days(monday, 4) <= self.snapshot.to
    }

    /// The snapshot the Schedule view draws: the scheduled window while it holds the shown
    /// days, otherwise the window the backend served for the anchor's week. Until that answer
    /// arrives nothing of the new week is known, so the grid is empty rather than wrong.
    pub fn view_snapshot(&self) -> &ScheduleSnapshot {
        if self.scheduled_holds_anchor_week() {
            return &self.snapshot;
        }
        let wanted = self.wanted_window();
        self.browsed
            .iter()
            .find(|window| (window.snapshot.from, window.snapshot.to) == wanted)
            .map_or(&self.snapshot, |window| &window.snapshot)
    }

    /// How complete the shown week is: `None` while the scheduled window holds it (the
    /// regular poll keeps it fresh) or when no backend serves windows.
    pub fn window_state(&self) -> Option<WindowState> {
        if self.backend.is_none() || self.scheduled_holds_anchor_week() {
            return None;
        }
        let wanted = self.wanted_window();
        Some(
            self.browsed
                .iter()
                .find(|window| (window.snapshot.from, window.snapshot.to) == wanted)
                .map_or(WindowState::Loading, |window| window.state),
        )
    }

    /// Asks the backend for the anchor's week when the scheduled window does not hold it: once
    /// per visit, cache first. A week the scheduled window holds needs no request, and no
    /// schedule is requested after a sign-out.
    pub fn ensure_window(&mut self) {
        if self.scheduled_holds_anchor_week() {
            self.requested_window = None;
            return;
        }
        let wanted = self.wanted_window();
        if self.requested_window == Some(wanted) || self.session == Session::SignedOut {
            return;
        }
        let Some(backend) = self.backend.as_ref() else {
            return;
        };
        if backend.send(BackendCommand::LoadWindow {
            from: wanted.0,
            to: wanted.1,
        }) {
            self.requested_window = Some(wanted);
        }
    }

    /// Retries the shown week after a failed browse without changing its cached days.
    pub fn retry_window(&mut self) {
        self.requested_window = None;
        self.ensure_window();
    }

    /// Keeps a served window for its week. Only the window the user is on is drawn; an answer
    /// for any other week (the user moved on) is kept for a later visit and changes nothing on
    /// screen. Returns whether the shown week changed.
    fn apply_window(&mut self, data: WindowData) -> bool {
        let key = (data.snapshot.from, data.snapshot.to);
        self.browsed
            .retain(|window| (window.snapshot.from, window.snapshot.to) != key);
        self.browsed.push(BrowsedWindow {
            snapshot: data.snapshot,
            state: data.state,
        });
        if self.browsed.len() > BROWSED_KEPT {
            let excess = self.browsed.len() - BROWSED_KEPT;
            self.browsed.drain(..excess);
        }
        key == self.wanted_window() && !self.scheduled_holds_anchor_week()
    }

    // --- Date picker -----------------------------------------------------------------------

    /// Opens the calendar on the shown week or day, or closes it when it is open.
    pub fn toggle_picker(&mut self) {
        if self.picker.open {
            self.close_picker();
        } else {
            self.picker.open_on(self.anchor);
        }
    }

    pub fn close_picker(&mut self) {
        self.picker.close();
    }

    /// The previous (`-1`) or next (`1`) month of the calendar.
    pub fn picker_show_month(&mut self, dir: i32) {
        self.picker.move_months(dir);
    }

    /// Jumps the schedule to `date` and closes the calendar: Week mode shows the week that
    /// contains it, Day mode the school day (a weekend maps to the Monday after, as stepping
    /// does).
    pub fn pick_date(&mut self, date: Date) {
        self.anchor = match self.mode {
            Mode::Week => timeline::week_start(date),
            Mode::Day => timeline::school_day(date),
        };
        self.picker.close();
        self.ensure_window();
    }

    pub fn go_today(&mut self) {
        self.anchor = timeline::school_day(self.now.date());
        self.ensure_window();
    }

    pub fn is_on_today(&self) -> bool {
        match self.mode {
            Mode::Week => {
                timeline::week_start(self.anchor)
                    == timeline::week_start(timeline::school_day(self.now.date()))
            }
            Mode::Day => self.anchor == timeline::school_day(self.now.date()),
        }
    }

    // --- Selection (detail slide-over) -------------------------------------------------

    pub fn select(&mut self, id: LessonId) {
        self.selected = Some(id);
    }

    /// Closes the slide-over; `true` when one was open.
    pub fn close_detail(&mut self) -> bool {
        self.selected.take().is_some()
    }

    pub fn selected_lesson(&self) -> Option<&Lesson> {
        let id = self.selected.as_ref()?;
        self.view_snapshot()
            .lessons
            .iter()
            .chain(self.snapshot.lessons.iter())
            .find(|l| &l.id == id)
            .or_else(|| {
                self.changes
                    .iter()
                    .map(|c| c.event.lesson())
                    .find(|l| &l.id == id)
            })
    }

    /// Change history of one lesson, newest first.
    pub fn history(&self, id: &LessonId) -> Vec<&ChangeEntry> {
        self.changes
            .iter()
            .filter(|c| &c.event.lesson().id == id)
            .collect()
    }

    /// Events for [`timeline::Marks`] (clones are cheap enough at demo scale; the real cache
    /// will hand out a borrowed slice).
    pub fn events(&self) -> Vec<ScheduleEvent> {
        self.changes.iter().map(|c| c.event.clone()).collect()
    }

    pub fn high_priority_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| c.event.priority() == Priority::High)
            .count()
    }

    /// Unread high-priority changes: the sidebar dot and the tray's alert state agree on this.
    pub fn unseen_high_priority_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| !c.seen && c.event.priority() == Priority::High)
            .count()
    }

    // --- Background sync and OS state ------------------------------------------------------

    /// Ask the worker for an immediate sync. Fixed demo scenes retain their local stand-in.
    pub fn request_sync(&mut self) {
        let Some(backend) = self.backend.as_ref() else {
            self.last_sync = Some(self.now);
            return;
        };
        if self.session != Session::Active {
            return;
        }
        if backend.send(BackendCommand::SyncNow) {
            self.sync_status = SyncStatus::Syncing;
            self.last_error = None;
        }
    }

    #[cfg_attr(target_os = "android", allow(dead_code))] // tray-only; Android has no tray
    pub fn set_notifications_paused(&mut self, paused: bool) {
        self.settings.notifications_paused = paused;
        self.applied_settings = self.settings.clone();
        if let Some(backend) = &self.backend {
            backend.send(BackendCommand::SetNotificationsPaused(paused));
            if !paused {
                // Deliver the reminders that came due while paused now, not at the next poll.
                backend.send(BackendCommand::SyncNow);
            }
        }
    }

    /// Starts the Microsoft (Teams) device-code sign-in. The backend answers with
    /// `BackendEvent::MicrosoftSignInCode`, then `MicrosoftSignedIn` or
    /// `MicrosoftSignInFailed { error }` (categories in `microsoft::MicrosoftSignInError`).
    pub fn request_microsoft_sign_in(&mut self) {
        self.microsoft_error = None;
        self.microsoft_attempt = self.microsoft_attempt.wrapping_add(1);
        self.microsoft = MicrosoftStatus::SignedOut;
        if let Some(backend) = &self.backend {
            backend.send(BackendCommand::StartMicrosoftSignIn {
                attempt: self.microsoft_attempt,
            });
        }
    }

    /// Cancels a pending Microsoft sign-in (drops the device-code flow without a failure event).
    pub fn cancel_microsoft_sign_in(&mut self) {
        if let Some(backend) = &self.backend {
            backend.cancel_microsoft_sign_in(self.microsoft_attempt);
        }
        if matches!(self.microsoft, MicrosoftStatus::AwaitingCode { .. }) {
            self.microsoft = MicrosoftStatus::SignedOut;
        }
    }

    // --- The Microsoft connect sheet ----------------------------------------------------------

    /// What the Microsoft sheet shows, or `None` while it is closed. Derived from the session
    /// state: a code on screen, a category of failure, success, or waiting for the code.
    pub fn ms_phase(&self) -> Option<Phase> {
        if !self.ms.open {
            return None;
        }
        Some(match (&self.microsoft, self.microsoft_error) {
            (MicrosoftStatus::AwaitingCode { .. }, _) => Phase::Code,
            (MicrosoftStatus::SignedIn, _) => Phase::Connected,
            (MicrosoftStatus::SignedOut, Some(error)) => Phase::Failed(error),
            (MicrosoftStatus::SignedOut, None) => Phase::Starting,
        })
    }

    /// Connect (or reconnect): opens the sheet and asks Microsoft for a device code. The demo
    /// source has no Microsoft behind it, so there it connects at once.
    pub fn connect_microsoft(&mut self) {
        self.ms.open = true;
        self.ms.copied = false;
        self.ms.open_failed = false;
        if self.demo_mode && self.backend.is_some() {
            self.microsoft = MicrosoftStatus::SignedIn;
            self.microsoft_error = None;
            self.microsoft_expired = false;
            return;
        }
        self.request_microsoft_sign_in();
    }

    /// Brings the sheet back for a sign-in that is still waiting for its code to be entered.
    pub fn show_microsoft_code(&mut self) {
        if matches!(self.microsoft, MicrosoftStatus::AwaitingCode { .. }) {
            self.ms.open = true;
            self.ms.copied = false;
            self.restart_countdown();
        } else {
            self.connect_microsoft();
        }
    }

    /// Closes the sheet without ending a pending sign-in (Escape, the close button, Done). A
    /// failure the student has read is cleared so Settings and the empty state start fresh.
    pub fn dismiss_microsoft_panel(&mut self) {
        self.ms.open = false;
        if self.microsoft == MicrosoftStatus::SignedOut {
            self.microsoft_error = None;
        }
    }

    /// The sheet's Cancel: ends the sign-in and closes the sheet.
    pub fn cancel_microsoft_panel(&mut self) {
        self.cancel_microsoft_sign_in();
        self.microsoft_error = None;
        self.ms.open = false;
    }

    /// Asks where to save the schedule as an `.ics` file, then writes it: the backend reads the
    /// local cache (this week and the weeks after it, [`crate::backend::EXPORT_WEEKS`] in all);
    /// without a backend the schedule on screen is exported instead. The dialog is the
    /// desktop's; the Android build offers no export.
    ///
    /// The outcome of the previous export is cleared as the dialog opens: the status line under
    /// the button never shows a stale "Saved N events" while the dialog is up, and a cancelled
    /// dialog leaves it cleared instead of repeating the old result.
    pub fn export_calendar(&mut self, tx: &mut Tx, kind: CalendarKind) {
        self.calendar_export = CalendarExport::Idle;
        let mut options = rune::FileDialogOptions::new().filter(
            i18n::t(&self.i18n, i18n::k::SETTINGS_CALENDAR_FILE_TYPE),
            &["ics"],
        );
        let (title, filename) = match kind {
            CalendarKind::Schedule => (i18n::k::SETTINGS_CALENDAR_EXPORT, "lectica-schedule.ics"),
            CalendarKind::Deadlines => (
                i18n::k::SETTINGS_CALENDAR_DEADLINES,
                "lectica-deadlines.ics",
            ),
        };
        options.title = i18n::t(&self.i18n, title);
        options.file_name = Some(filename.to_owned());
        tx.save_file(options, move |s: &mut App, result, _| match result {
            Ok(Some(path)) => s.write_calendar(path, kind),
            Ok(None) => s.calendar_export = CalendarExport::Idle,
            Err(_) => s.calendar_export = CalendarExport::Failed,
        });
    }

    pub(crate) fn write_calendar(&mut self, path: std::path::PathBuf, kind: CalendarKind) {
        let from = timeline::week_start(self.now.date());
        if let Some(backend) = &self.backend {
            if !backend.send(BackendCommand::ExportCalendar { kind, path, from }) {
                self.calendar_export = CalendarExport::Failed;
            }
            return;
        }
        let now = jiff::Timestamp::now();
        let text = match kind {
            CalendarKind::Schedule => studica_core::to_ical(&self.snapshot, &[], now),
            CalendarKind::Deadlines => studica_core::calendar::deadlines_to_ical(
                &self.assignments,
                &self.homework,
                from,
                timeline::add_days(from, crate::backend::EXPORT_WEEKS * 7 - 1),
                now,
            ),
        };
        self.calendar_export = match crate::backend::save_calendar(&path, &text) {
            Ok(count) => CalendarExport::Saved(count),
            Err(CalendarExportError::Empty) => CalendarExport::Empty,
            Err(CalendarExportError::Failed) => CalendarExport::Failed,
        };
    }

    /// Drops the Microsoft session: the stored credential and every cached Teams artefact
    /// (assignments, homework, absence, grades) go, and the schedule keeps syncing.
    pub fn disconnect_microsoft(&mut self) {
        if self.matches_pending_sign_in() {
            self.cancel_microsoft_sign_in();
        }
        self.microsoft = MicrosoftStatus::SignedOut;
        self.microsoft_error = None;
        self.microsoft_expired = false;
        self.ms.open = false;
        self.assignments.clear();
        self.homework.clear();
        self.absence = None;
        self.grades.clear();
        if !self.demo_mode
            && let Some(backend) = &self.backend
        {
            backend.send(BackendCommand::MicrosoftSignOut);
        }
    }

    fn matches_pending_sign_in(&self) -> bool {
        matches!(self.microsoft, MicrosoftStatus::AwaitingCode { .. })
    }

    /// Seconds left of the device code at the app clock, counted from `expires_at`.
    pub(crate) fn restart_countdown(&mut self) {
        let MicrosoftStatus::AwaitingCode { expires_at, .. } = &self.microsoft else {
            return;
        };
        let reference = if self.clock == Clock::System {
            system_now()
        } else {
            self.now
        };
        let left = reference
            .until((jiff::Unit::Second, *expires_at))
            .map_or(0, |span| span.get_seconds());
        self.ms.start_countdown(&self.i18n, left);
    }

    /// Copies the sign-in code to the clipboard and says so (the button, and a screen reader).
    pub fn ms_copy_code(&mut self, code: &str, tx: &mut Tx) {
        tx.copy_then(code.to_owned(), |s: &mut App, result, _| {
            s.ms.copied = result.is_ok();
        });
        self.ms.copied = true;
        tx.announce(
            i18n::t(&self.i18n, i18n::k::MS_COPIED_ANNOUNCE),
            rune::LiveRegion::Polite,
        );
    }

    /// Opens Microsoft's sign-in page in the browser. Only HTTPS addresses are ever opened; when
    /// the browser cannot be started the sheet falls back to the address it already shows.
    pub fn ms_open_page(&mut self, uri: &str, tx: &mut Tx) {
        let opened = uri.starts_with("https://") && tx.open_url(uri).is_ok();
        self.ms.open_failed = !opened;
    }

    /// Per-frame work of the sheet from `poll`: moves focus when the phase changes and rewrites
    /// the countdown line once a second. Rebuilds nothing.
    pub fn ms_tick(&mut self, t: f64, tx: &mut Tx) {
        let phase = self.ms_phase();
        if let Some(key) = self.ms.focus_for(phase) {
            tx.focus_when_shown(key, false);
        }
        if phase == Some(Phase::Code) && self.ms.tick {
            let next = self.ms.step(&self.i18n, t);
            tx.wake_after_key(ms_connect::WAKE, next);
        }
    }

    pub fn shutdown_backend(&mut self) {
        if let Some(backend) = &self.backend {
            if !self.demo_mode {
                backend.cancel_login(self.login_attempt);
            }
            backend.send(BackendCommand::Shutdown);
        }
    }

    fn queue_settings_save(&mut self) {
        self.applied_settings = self.settings.clone();
        if let Some(backend) = &self.backend {
            backend.send(BackendCommand::SettingsChanged(self.settings.clone()));
        }
    }

    fn apply_snapshot(&mut self, data: SnapshotData) {
        // A regular poll never moves the anchor. The browsed week, if any, is asked for again
        // (from the cache, without a fetch when it is complete) so homework markers and
        // retries follow the data this snapshot reflects.
        self.requested_window = None;
        self.unseen_change_ids = data.unseen_high_priority_ids();
        self.snapshot = data.snapshot;
        self.changes = data
            .changes
            .into_iter()
            .map(|entry| ChangeEntry {
                detected_at: entry.detected_at,
                event: entry.event,
                seen: entry.seen,
            })
            .collect();
        self.last_sync = data.last_sync;
        // A queued or stale snapshot cannot restore a disconnected account's private data.
        // An expired session still belongs to the student and can show its offline cache.
        if self.microsoft == MicrosoftStatus::SignedIn || self.microsoft_expired {
            self.assignments = data.assignments;
            self.homework = data.homework;
            self.absence = data.absence;
            self.grades = data.grades;
        } else {
            self.assignments.clear();
            self.homework.clear();
            self.absence = None;
            self.grades.clear();
            for lesson in &mut self.snapshot.lessons {
                lesson.has_homework = false;
            }
        }
        // A queued pre-sign-out snapshot must not undo the user's explicit transition.
        if self.session != Session::SignedOut {
            self.session = Session::Active;
            self.resume_needed = false;
            self.sign_out_sent = false;
            self.notifications.session_restored();
        }
        self.sync_status = SyncStatus::Idle;
        self.last_error = None;
    }

    fn drain_backend(&mut self) -> bool {
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(backend) = self.backend.as_mut() {
            loop {
                match backend.try_event() {
                    Ok(event) => events.push(event),
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let mut changed = false;
        for event in events {
            match event {
                BackendEvent::SyncStarted => {
                    self.sync_status = SyncStatus::Syncing;
                    changed = true;
                }
                BackendEvent::Snapshot(data) => {
                    self.apply_snapshot(data);
                    changed = true;
                }
                BackendEvent::Window(data) => {
                    changed |= self.apply_window(data);
                }
                BackendEvent::Notifications(notifications) => {
                    self.notifications.schedule(
                        &self.i18n,
                        &notifications,
                        self.settings.notifications_paused,
                    );
                }
                BackendEvent::Alerts(alerts) => {
                    self.notifications.alerts(
                        &self.i18n,
                        &alerts,
                        self.settings.notifications_paused,
                        self.settings.notify_grade_values,
                    );
                }
                BackendEvent::SyncFailed { error, retry_in } => {
                    self.sync_status = SyncStatus::Failed;
                    self.last_error = Some(i18n::count(
                        &self.i18n,
                        i18n::p::SYNC_RETRY,
                        retry_in.as_secs(),
                        &[("error", &error)],
                    ));
                    changed = true;
                }
                BackendEvent::SessionExpired => {
                    self.session = Session::Expired;
                    self.sync_status = SyncStatus::Paused;
                    self.resume_needed = true;
                    self.open_login();
                    self.notifications.session_expired(&self.i18n);
                    changed = true;
                }
                BackendEvent::SignedOut => {
                    self.browsed.clear();
                    self.requested_window = None;
                    self.session = Session::SignedOut;
                    self.sync_status = SyncStatus::Paused;
                    self.settings.clear_session_identity();
                    self.applied_settings.clear_session_identity();
                    self.open_login();
                    changed = true;
                }
                BackendEvent::LoginPending { attempt, pending } => {
                    if self.accept_login_attempt(attempt) {
                        self.login
                            .apply_poll(mitid_auth::PollOutcome::Pending(pending));
                        changed = true;
                    }
                }
                BackendEvent::LoginApproved { attempt } => {
                    if self.accept_login_attempt(attempt) {
                        self.login.signing_in();
                        changed = true;
                    }
                }
                BackendEvent::LoginReady { attempt } => {
                    if self.accept_login_attempt(attempt) {
                        self.finish_login();
                        changed = true;
                    }
                }
                BackendEvent::LoginFailed { attempt, error } => {
                    if self.accept_login_attempt(attempt) {
                        self.login.fail(error);
                        changed = true;
                    }
                }
                BackendEvent::SchoolSelection { attempt, schools } => {
                    if !self.demo_mode && self.login_attempt == attempt {
                        self.login.show_schools(schools);
                        self.screen = Screen::Login;
                        self.session = Session::Active;
                        self.sync_status = SyncStatus::Paused;
                        changed = true;
                    }
                }
                BackendEvent::MicrosoftSignInCode {
                    attempt,
                    user_code,
                    verification_uri,
                    expires_at,
                } => {
                    if !self.demo_mode && self.microsoft_attempt == attempt {
                        self.microsoft = MicrosoftStatus::AwaitingCode {
                            user_code,
                            verification_uri,
                            expires_at,
                        };
                        self.microsoft_error = None;
                        self.ms.copied = false;
                        self.ms.open_failed = false;
                        self.restart_countdown();
                        changed = true;
                    }
                }
                BackendEvent::MicrosoftSignedIn { attempt } => {
                    if !self.demo_mode && self.microsoft_attempt == attempt {
                        self.microsoft = MicrosoftStatus::SignedIn;
                        self.microsoft_error = None;
                        self.microsoft_expired = false;
                        changed = true;
                    }
                }
                BackendEvent::MicrosoftSignInFailed { attempt, error } => {
                    if !self.demo_mode && self.microsoft_attempt == attempt {
                        self.microsoft = MicrosoftStatus::SignedOut;
                        self.microsoft_error = Some(error);
                        changed = true;
                    }
                }
                BackendEvent::MicrosoftSessionExpired => {
                    // The poller reports this for a student who never connected as well; only
                    // a session that was signed in has "expired". A sign-in in progress is
                    // never interrupted by it.
                    if self.microsoft == MicrosoftStatus::SignedIn {
                        self.microsoft = MicrosoftStatus::SignedOut;
                        self.microsoft_expired = true;
                        changed = true;
                    }
                }
                BackendEvent::SettingsApplied(settings) => {
                    self.settings.school_code = settings.school_code.clone();
                    self.settings.student_entity_id = settings.student_entity_id.clone();
                    self.applied_settings = settings;
                }
                BackendEvent::CalendarExported(result) => {
                    self.calendar_export = match result {
                        Ok(count) => CalendarExport::Saved(count),
                        Err(CalendarExportError::Empty) => CalendarExport::Empty,
                        Err(CalendarExportError::Failed) => CalendarExport::Failed,
                    };
                    changed = true;
                }
                BackendEvent::Error(error) => {
                    self.sync_status = SyncStatus::Failed;
                    self.last_error = Some(error);
                    changed = true;
                }
            }
        }
        if disconnected {
            self.backend = None;
            self.sync_status = SyncStatus::Failed;
            self.last_error = Some(i18n::t(&self.i18n, i18n::k::ERROR_BACKEND_DISCONNECTED));
            changed = true;
        }
        changed
    }

    fn accept_login_attempt(&self, attempt: u64) -> bool {
        !self.demo_mode && self.screen == Screen::Login && self.login_attempt == attempt
    }

    fn sync_session_with_backend(&mut self) {
        match self.session {
            Session::SignedOut if !self.sign_out_sent => {
                if let Some(backend) = &self.backend {
                    backend.send(BackendCommand::SignOut);
                }
                self.sign_out_sent = true;
                self.resume_needed = true;
                self.sync_status = SyncStatus::Paused;
            }
            Session::Active if self.resume_needed => {
                if let Some(backend) = &self.backend
                    && backend.send(BackendCommand::Resume)
                {
                    self.sync_status = SyncStatus::Syncing;
                }
                self.resume_needed = false;
                self.sign_out_sent = false;
            }
            _ => {}
        }
    }

    fn mark_visible_changes_seen(&mut self) {
        if self.view != View::Changes {
            return;
        }
        let ids = std::mem::take(&mut self.unseen_change_ids);
        if !ids.is_empty() {
            let sent = self
                .backend
                .as_ref()
                .is_some_and(|backend| backend.send(BackendCommand::MarkSeen(ids.clone())));
            if !sent && self.backend.is_some() {
                self.unseen_change_ids = ids;
                return;
            }
        }
        // The viewed entries read as seen at once; the backend confirms on the next snapshot.
        // Without a backend (demo scenes) the local flip is all there is.
        for change in &mut self.changes {
            if change.event.priority() == Priority::High {
                change.seen = true;
            }
        }
    }

    fn update_tray(&mut self) {
        if let Some(tray) = self.tray.as_mut() {
            tray.update(
                &self.i18n,
                &self.snapshot,
                self.now,
                self.session,
                !self.unseen_change_ids.is_empty(),
                self.settings.notifications_paused,
            );
        }
    }

    // --- Keyboard (DESIGN §8) ---------------------------------------------------------------

    /// Window-level shortcuts: `1`-`7` views, `←`/`→` previous/next week or day, `T` today,
    /// `R` sync, `Esc` close the slide-over. Returns whether the key was consumed. Rune only
    /// offers keys here that no focused control (a text field, say) took first.
    pub fn handle_key(&mut self, ev: &KeyEvent) -> bool {
        if self.screen == Screen::Login {
            // Escape backs out of a pending challenge or error banner.
            let busy = self.login.kind().is_some()
                || self.login.error.is_some()
                || self.login.step == LoginStep::SigningIn
                || self.login.step == LoginStep::School;
            if ev.key == Key::Escape && busy {
                self.login_back();
                return true;
            }
            return false;
        }
        // The command palette is modal too. Ctrl+K (Cmd+K on macOS) opens it from anywhere and
        // closes it again; the phone layout has a search button instead of a shortcut.
        if self.palette.open {
            return match ev.key {
                Key::Escape => {
                    self.close_palette();
                    true
                }
                _ if is_palette_shortcut(ev) => {
                    self.close_palette();
                    true
                }
                _ => false,
            };
        }
        if is_palette_shortcut(ev) && !self.phone {
            self.open_palette();
            return self.palette.open;
        }
        // The "Log out?" confirmation is modal: Escape cancels it.
        if self.logout_confirm {
            if ev.key == Key::Escape {
                self.cancel_logout();
                return true;
            }
            return false;
        }
        // The phone's More sheet: Back (Escape) closes it like the other sheets.
        if self.more_open {
            if ev.key == Key::Escape {
                self.more_open = false;
                return true;
            }
            return false;
        }
        // An open Microsoft sheet is modal: Escape closes it and no shortcut reaches the view
        // behind it.
        if self.ms.open {
            if ev.key == Key::Escape {
                self.dismiss_microsoft_panel();
                return true;
            }
            return false;
        }
        // An open calendar is modal: Escape closes it and no shortcut reaches the view behind.
        if self.picker.open {
            if ev.key == Key::Escape {
                self.close_picker();
                return true;
            }
            return false;
        }
        let plain = ev.mods == Mods::default()
            || ev.mods
                == Mods {
                    shift: true,
                    ..Mods::default()
                };
        match &ev.key {
            Key::Escape => {
                if self.close_detail() {
                    return true;
                }
                if self.view == View::Settings {
                    self.close_settings();
                    return true;
                }
                // Android's Back (which arrives as Escape) steps out of a tab to the dashboard,
                // the start view, first, as tab bars there do, and only then leaves the app.
                if self.phone && self.view != View::Dashboard {
                    self.set_view(View::Dashboard);
                    return true;
                }
                false
            }
            Key::Left | Key::Right if ev.mods == Mods::default() => {
                if self.view != View::Schedule || self.selected.is_some() {
                    return false;
                }
                // Time runs with the reading direction: Left is the next period in Arabic.
                let back = (ev.key == Key::Left) != i18n::is_rtl(&self.i18n);
                self.step(if back { -1 } else { 1 });
                true
            }
            Key::Text(text) if plain => {
                let mut chars = text.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return false;
                };
                match c.to_ascii_lowercase() {
                    c if View::from_shortcut(c).is_some() => {
                        if let Some(view) = View::from_shortcut(c) {
                            self.set_view(view);
                        }
                        true
                    }
                    't' => {
                        self.go_today();
                        true
                    }
                    'r' => {
                        self.request_sync();
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Re-reads the system clock when it follows it. `true` when the minute changed.
    pub fn tick(&mut self) -> bool {
        if self.clock != Clock::System {
            return false;
        }
        let now = system_now();
        let changed = (now.date(), now.hour(), now.minute())
            != (self.now.date(), self.now.hour(), self.now.minute());
        if changed {
            self.now = now;
        }
        changed
    }
}

/// Cmd+K on macOS, Ctrl+K elsewhere (Rune sets `cmd` for the platform's primary modifier).
pub fn is_palette_shortcut(ev: &KeyEvent) -> bool {
    ev.mods.cmd
        && !ev.mods.alt
        && !ev.mods.shift
        && matches!(&ev.key, Key::Text(text) if text.eq_ignore_ascii_case("k"))
}

/// `AppSpec::on_key`: window-level shortcuts for keys no focused control consumed.
pub fn on_key(app: &mut App, ev: &KeyEvent, _: &mut Tx) -> bool {
    app.handle_key(ev)
}

/// `AppSpec::poll`: drains backend events and follows the system clock once a minute. The view
/// rebuilds only for actual state changes; OS tray updates are de-duplicated by TrayController.
pub fn poll(app: &mut App, t: f64, tx: &mut Tx) -> bool {
    let changed = app.tick() | app.login_tick(t, tx) | app.drain_backend() | app.lock_tick(tx);
    app.ms_tick(t, tx);
    app.platform_session_hooks();
    if app.settings != app.applied_settings {
        app.queue_settings_save();
    }
    app.sync_session_with_backend();
    app.ensure_window();
    app.mark_visible_changes_seen();
    app.update_tray();
    if app.clock == Clock::System {
        let secs = 60 - u64::from(system_now().second().unsigned_abs());
        tx.wake_after(Duration::from_secs(secs.clamp(1, 60)));
    }
    changed
}

impl App {
    /// Runs the platform side effects of a session change once per change: on Android the
    /// background sync job follows the session, and an active session asks for the notification
    /// permission (Android 13+). Nothing to do elsewhere.
    fn platform_session_hooks(&mut self) {
        if self.backend.is_none() || self.platform_session == Some(self.session) {
            return;
        }
        self.platform_session = Some(self.session);
        #[cfg(target_os = "android")]
        if !self.demo_mode {
            let active = self.session == Session::Active;
            crate::android::set_background_sync(active);
            if active {
                crate::android::request_notification_permission();
            }
        }
    }
}

pub fn system_now() -> DateTime {
    // Every schedule timestamp stored by `studica-core` and the backend is Danish wall-clock
    // time; following the OS timezone instead would shift the UI's "now" against the schedule.
    match jiff::tz::TimeZone::get("Europe/Copenhagen") {
        Ok(zone) => jiff::ZonedDateTime::now().with_time_zone(zone).datetime(),
        Err(_) => jiff::ZonedDateTime::now().datetime(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Span;
    use jiff::civil::date;

    fn key(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            mods: Mods::default(),
        }
    }

    fn text(s: &str) -> KeyEvent {
        key(Key::Text(s.to_owned()))
    }

    fn real_app_with_backend() -> (
        App,
        tokio::sync::mpsc::Receiver<BackendCommand>,
        tokio::sync::mpsc::Sender<BackendEvent>,
    ) {
        let (connection, commands, events) = BackendConnection::test_connection();
        let now = demo::fixed_now();
        let initial = SnapshotData {
            snapshot: demo::build(timeline::week_start(now.date()), now).snapshot,
            changes: Vec::new(),
            last_sync: None,
            assignments: Vec::new(),
            homework: Vec::new(),
            absence: None,
            grades: Vec::new(),
        };
        let app = App::with_backend(
            initial,
            Settings::default(),
            connection,
            None,
            NotificationDispatcher::dry_run(),
            false,
            Session::Active,
            MicrosoftStatus::SignedOut,
        );
        (app, commands, events)
    }

    #[test]
    fn number_keys_follow_the_sidebar_order_and_unused_numbers_do_nothing() {
        let mut app = App::fixed_demo();
        assert_eq!(app.view, View::Dashboard, "the dashboard is the start view");
        let order = [
            ("2", View::Schedule),
            ("3", View::Assignments),
            ("4", View::Homework),
            ("5", View::Changes),
            ("6", View::Absence),
            ("7", View::Grades),
            ("1", View::Dashboard),
        ];
        for (key, view) in order {
            assert!(app.handle_key(&text(key)), "{key}");
            assert_eq!(app.view, view, "{key}");
        }
        for unused in ["8", "9", "0"] {
            assert!(!app.handle_key(&text(unused)));
            assert_eq!(app.view, View::Dashboard);
        }
        let numbers: Vec<char> = View::ALL.iter().filter_map(|v| v.shortcut()).collect();
        assert_eq!(numbers, ['1', '2', '3', '4', '5', '6', '7']);
    }

    #[test]
    fn the_logout_confirmation_and_the_more_sheet_are_modal() {
        let mut app = App::fixed_demo();
        app.ask_logout();
        assert!(!app.handle_key(&text("2")), "no shortcut behind the dialog");
        assert_eq!(app.view, View::Dashboard);
        assert!(app.handle_key(&key(Key::Escape)));
        assert!(!app.logout_confirm);
        assert_eq!(app.session, Session::Active, "cancel keeps the session");
        app.ask_logout();
        app.confirm_logout();
        assert_eq!(app.session, Session::SignedOut);
        assert_eq!(app.screen, Screen::Login);

        let mut app = App::fixed_demo();
        app.phone = true;
        app.toggle_more();
        assert!(!app.handle_key(&text("2")));
        assert!(
            app.handle_key(&key(Key::Escape)),
            "Back closes the sheet first"
        );
        assert!(!app.more_open);
        app.toggle_more();
        app.set_view(View::Grades);
        assert!(!app.more_open, "choosing a view closes the sheet");
        assert!(app.handle_key(&key(Key::Escape)));
        assert_eq!(
            app.view,
            View::Dashboard,
            "Back from a view goes to the dashboard"
        );
        assert!(!app.handle_key(&key(Key::Escape)), "then leaves the app");
    }

    #[test]
    fn arrows_step_weeks_or_days_and_t_returns_to_today() {
        let mut app = App::fixed_demo();
        app.set_view(View::Schedule);
        assert_eq!(timeline::iso_week(app.anchor), 50);
        assert!(app.handle_key(&key(Key::Right)));
        assert_eq!(timeline::iso_week(app.anchor), 51);
        assert!(app.handle_key(&key(Key::Left)));
        assert!(app.handle_key(&key(Key::Left)));
        assert_eq!(timeline::iso_week(app.anchor), 49);
        assert!(!app.is_on_today());
        assert!(app.handle_key(&text("t")));
        assert!(app.is_on_today());
        assert_eq!(app.anchor, date(2026, 12, 9));

        app.set_mode(Mode::Day);
        app.anchor = date(2026, 12, 11);
        app.step(1);
        assert_eq!(app.anchor, date(2026, 12, 14), "Friday steps to Monday");
        app.step(-1);
        assert_eq!(app.anchor, date(2026, 12, 11));
    }

    /// A backed app pinned to the fixed demo week, so the dates in these tests never depend on
    /// the day they run.
    fn windowed_app() -> (
        App,
        tokio::sync::mpsc::Receiver<BackendCommand>,
        tokio::sync::mpsc::Sender<BackendEvent>,
    ) {
        let (mut app, commands, events) = real_app_with_backend();
        app.clock = Clock::Fixed;
        app.now = demo::fixed_now();
        app.anchor = date(2026, 12, 9);
        (app, commands, events)
    }

    fn window_event(
        from: Date,
        to: Date,
        lessons: Vec<Lesson>,
        state: WindowState,
    ) -> BackendEvent {
        BackendEvent::Window(WindowData {
            snapshot: ScheduleSnapshot {
                from,
                to,
                lessons,
                calendar_events: Vec::new(),
                exams: Vec::new(),
            },
            state,
        })
    }

    fn lesson_on(id: &str, day: Date) -> Lesson {
        use studica_core::model::{LessonStatus, TimeRange};
        Lesson {
            id: LessonId(id.to_owned()),
            subject: "Matematik A".to_owned(),
            time: TimeRange::new(day.at(8, 15, 0, 0), day.at(9, 45, 0, 0)),
            rooms: vec!["214".to_owned()],
            teachers: vec!["ABC".to_owned()],
            status: LessonStatus::Normal,
            note: None,
            has_homework: false,
        }
    }

    fn requested(commands: &mut tokio::sync::mpsc::Receiver<BackendCommand>) -> Vec<(Date, Date)> {
        let mut windows = Vec::new();
        while let Ok(command) = commands.try_recv() {
            if let BackendCommand::LoadWindow { from, to } = command {
                windows.push((from, to));
            }
        }
        windows
    }

    #[test]
    fn leaving_the_scheduled_window_requests_the_anchors_week_once() {
        let (mut app, mut commands, _events) = windowed_app();
        assert!(
            requested(&mut commands).is_empty(),
            "the current week is held"
        );

        app.step(1);
        app.ensure_window();
        assert_eq!(
            requested(&mut commands),
            [(date(2026, 12, 14), date(2026, 12, 20))],
            "the window is the Monday-to-Sunday week of the anchor"
        );
        app.ensure_window();
        assert!(requested(&mut commands).is_empty(), "asked once per visit");

        app.step(-1);
        assert!(requested(&mut commands).is_empty(), "the held week again");
        app.step(-1);
        assert_eq!(
            requested(&mut commands),
            [(date(2026, 11, 30), date(2026, 12, 6))],
            "going backwards is a request too"
        );
        app.step(1);
        app.step(1);
        assert_eq!(
            requested(&mut commands),
            [(date(2026, 12, 14), date(2026, 12, 20))],
            "a second visit revalidates"
        );
        app.go_today();
        assert!(
            requested(&mut commands).is_empty(),
            "the current week needs no request"
        );
    }

    #[test]
    fn day_navigation_requests_the_week_of_the_day() {
        let (mut app, mut commands, _events) = windowed_app();
        app.set_mode(Mode::Day);
        app.anchor = date(2026, 12, 11);
        app.step(1);
        assert_eq!(app.anchor, date(2026, 12, 14), "Friday steps to Monday");
        assert_eq!(
            requested(&mut commands),
            [(date(2026, 12, 14), date(2026, 12, 20))]
        );
        app.step(1);
        assert!(requested(&mut commands).is_empty(), "same week, no request");
        app.step(-1);
        app.step(-1);
        assert_eq!(app.anchor, date(2026, 12, 11));
        assert!(
            requested(&mut commands).is_empty(),
            "back in the held week there is nothing to ask"
        );
    }

    #[test]
    fn a_served_window_is_shown_and_the_fetched_answer_replaces_the_cached_one() {
        let (mut app, _commands, events) = windowed_app();
        let (from, to) = (date(2026, 12, 14), date(2026, 12, 20));
        app.step(1);
        assert!(
            app.view_snapshot()
                .lessons
                .iter()
                .all(|l| l.time.date() < from),
            "nothing of the next week is known yet"
        );

        assert_eq!(
            app.window_state(),
            Some(WindowState::Loading),
            "asked for, not answered yet"
        );
        events
            .try_send(window_event(from, to, vec![], WindowState::Loading))
            .unwrap();
        assert!(app.drain_backend());
        assert!(app.view_snapshot().lessons.is_empty());

        let lesson = lesson_on("next-1", date(2026, 12, 15));
        events
            .try_send(window_event(
                from,
                to,
                vec![lesson.clone()],
                WindowState::Ready,
            ))
            .unwrap();
        assert!(app.drain_backend());
        assert_eq!(app.view_snapshot().lessons, vec![lesson]);
        assert_eq!(app.window_state(), Some(WindowState::Ready));
        assert_eq!(app.browsed.len(), 1, "one entry per window");
    }

    #[test]
    fn a_stale_answer_never_replaces_the_window_the_user_moved_to() {
        let (mut app, _commands, events) = windowed_app();
        let first = (date(2026, 12, 14), date(2026, 12, 20));
        let second = (date(2026, 12, 21), date(2026, 12, 27));
        app.step(1);
        app.step(1);
        assert_eq!(app.wanted_window(), second);

        let late = lesson_on("late-week-51", date(2026, 12, 15));
        events
            .try_send(window_event(
                first.0,
                first.1,
                vec![late],
                WindowState::Ready,
            ))
            .unwrap();
        assert!(
            !app.drain_backend(),
            "an answer for another week changes nothing visible"
        );
        assert!(
            app.view_snapshot()
                .lessons
                .iter()
                .all(|l| l.id.0 != "late-week-51")
        );

        let current = lesson_on("week-52", date(2026, 12, 22));
        events
            .try_send(window_event(
                second.0,
                second.1,
                vec![current.clone()],
                WindowState::Ready,
            ))
            .unwrap();
        assert!(app.drain_backend());
        assert_eq!(app.view_snapshot().lessons, vec![current]);

        // Back on the first week the late answer is already there while it revalidates.
        app.step(-1);
        assert_eq!(app.view_snapshot().lessons.len(), 1);
        assert_eq!(app.view_snapshot().lessons[0].id.0, "late-week-51");
    }

    #[test]
    fn a_routine_poll_does_not_move_the_user_back_to_the_current_week() {
        let (mut app, mut commands, events) = windowed_app();
        let (from, to) = (date(2026, 12, 21), date(2026, 12, 27));
        app.step(1);
        app.step(1);
        let lesson = lesson_on("week-52", date(2026, 12, 22));
        events
            .try_send(window_event(
                from,
                to,
                vec![lesson.clone()],
                WindowState::Ready,
            ))
            .unwrap();
        app.drain_backend();
        requested(&mut commands);

        let now = demo::fixed_now();
        events
            .try_send(BackendEvent::Snapshot(SnapshotData {
                snapshot: demo::build(timeline::week_start(now.date()), now).snapshot,
                changes: Vec::new(),
                last_sync: None,
                assignments: Vec::new(),
                homework: Vec::new(),
                absence: None,
                grades: Vec::new(),
            }))
            .unwrap();
        assert!(app.drain_backend());

        assert_eq!(
            app.anchor,
            date(2026, 12, 23),
            "the anchor stays where the user put it"
        );
        assert_eq!(app.view_snapshot().lessons, vec![lesson]);
        app.ensure_window();
        assert_eq!(
            requested(&mut commands),
            [(from, to)],
            "the shown window is revalidated from the cache after a poll"
        );
    }

    #[test]
    fn signing_out_forgets_the_browsed_weeks() {
        let (mut app, mut commands, events) = windowed_app();
        let (from, to) = (date(2026, 12, 14), date(2026, 12, 20));
        app.step(1);
        events
            .try_send(window_event(
                from,
                to,
                vec![lesson_on("next-1", date(2026, 12, 15))],
                WindowState::Ready,
            ))
            .unwrap();
        app.drain_backend();
        requested(&mut commands);
        events.try_send(BackendEvent::SignedOut).unwrap();
        app.drain_backend();
        assert!(app.browsed.is_empty(), "no schedule survives a sign-out");
        app.ensure_window();
        assert!(
            requested(&mut commands).is_empty(),
            "and none is requested while signed out"
        );
    }

    #[test]
    fn picking_a_date_follows_the_mode_and_the_school_day_rule() {
        let mut app = App::fixed_demo();
        app.toggle_picker();
        assert!(app.picker.open);
        assert_eq!(app.picker.month, date(2026, 12, 1));
        assert_eq!(
            app.picker.focus,
            date(2026, 12, 9),
            "opens on the shown day"
        );

        app.pick_date(date(2026, 12, 26));
        assert!(!app.picker.open);
        assert_eq!(app.anchor, date(2026, 12, 21), "Week: the containing week");

        app.set_mode(Mode::Day);
        app.pick_date(date(2026, 12, 23));
        assert_eq!(app.anchor, date(2026, 12, 23), "Day: exactly that day");
        app.pick_date(date(2026, 12, 27));
        assert_eq!(
            app.anchor,
            date(2026, 12, 28),
            "a Sunday is the Monday after"
        );
        app.pick_date(date(2026, 12, 26));
        assert_eq!(app.anchor, date(2026, 12, 28), "so is a Saturday");
    }

    #[test]
    fn picking_outside_the_scheduled_window_requests_that_week() {
        let (mut app, mut commands, _events) = windowed_app();
        app.toggle_picker();
        app.pick_date(date(2027, 2, 17));
        assert_eq!(app.anchor, date(2027, 2, 15));
        assert_eq!(
            requested(&mut commands),
            [(date(2027, 2, 15), date(2027, 2, 21))]
        );
        app.set_mode(Mode::Day);
        app.pick_date(date(2026, 10, 1));
        assert_eq!(
            requested(&mut commands),
            [(date(2026, 9, 28), date(2026, 10, 4))],
            "Day mode asks for the week of the day"
        );
    }

    #[test]
    fn an_open_calendar_is_modal_for_the_window_shortcuts() {
        let mut app = App::fixed_demo();
        app.set_view(View::Schedule);
        app.toggle_picker();
        let before = app.anchor;
        assert!(!app.handle_key(&key(Key::Right)));
        assert!(!app.handle_key(&text("4")));
        assert_eq!(app.anchor, before);
        assert_eq!(app.view, View::Schedule);
        assert!(app.handle_key(&key(Key::Escape)));
        assert!(!app.picker.open);
        assert!(app.handle_key(&key(Key::Right)), "shortcuts are back");
        app.toggle_picker();
        app.set_view(View::Changes);
        assert!(!app.picker.open, "leaving the schedule closes it");
    }

    #[test]
    fn arrows_only_navigate_the_schedule() {
        let mut app = App::fixed_demo();
        app.set_view(View::Changes);
        let before = app.anchor;
        assert!(!app.handle_key(&key(Key::Right)));
        assert_eq!(app.anchor, before);
    }

    #[test]
    fn escape_closes_the_detail_panel_only_when_open() {
        let mut app = App::fixed_demo();
        assert!(!app.handle_key(&key(Key::Escape)));
        app.select(demo::lesson_id(2, 2));
        assert!(app.selected_lesson().is_some());
        assert!(app.handle_key(&key(Key::Escape)));
        assert!(app.selected.is_none());
    }

    #[test]
    fn r_stubs_a_sync_and_modified_keys_pass_through() {
        let mut app = App::fixed_demo();
        app.last_sync = None;
        assert!(app.handle_key(&text("r")));
        assert_eq!(app.last_sync, Some(app.now));
        let ctrl_r = KeyEvent {
            key: Key::Text("r".to_owned()),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        };
        assert!(!app.handle_key(&ctrl_r));
    }

    #[test]
    fn login_screen_ignores_global_shortcuts() {
        let mut app = App::fixed_demo();
        app.open_login();
        assert!(!app.handle_key(&text("4")));
        assert_eq!(app.view, View::Dashboard);
    }

    #[test]
    fn history_lists_every_event_of_one_lesson() {
        let app = App::fixed_demo();
        let history = app.history(&demo::lesson_id(2, 2));
        assert_eq!(history.len(), 2);
        assert!(history[0].detected_at >= history[1].detected_at);
        assert_eq!(app.high_priority_count(), 4);
    }

    #[test]
    fn cancelled_login_drops_stale_challenge_and_completion_events() {
        let (mut app, _commands, events) = real_app_with_backend();
        app.session = Session::SignedOut;
        app.open_login();
        app.login.username = rune::TextEdit::new("synthetic-user");
        assert!(app.login_continue());
        assert_eq!(app.login.step, LoginStep::SigningIn);
        app.login_back();
        events
            .try_send(BackendEvent::LoginPending {
                attempt: 1,
                pending: mitid_auth::flow::Pending {
                    challenge: mitid_auth::AppChallenge::OpenApp,
                    update_count: 0,
                    repoll_after: Duration::ZERO,
                    app_switch: None,
                },
            })
            .unwrap();
        events
            .try_send(BackendEvent::LoginReady { attempt: 1 })
            .unwrap();
        app.drain_backend();
        assert_eq!(app.screen, Screen::Login);
        assert_eq!(app.login.step, LoginStep::Username);
        assert!(app.login.challenge.is_none());
        assert_ne!(app.session, Session::Active);
    }

    #[test]
    fn startup_school_discovery_opens_the_picker_from_the_cached_schedule() {
        let (mut app, _commands, events) = real_app_with_backend();
        events
            .try_send(BackendEvent::SchoolSelection {
                attempt: 0,
                schools: vec![crate::real::SchoolChoice {
                    code: "school-one".to_owned(),
                    name: "School Example".to_owned(),
                }],
            })
            .unwrap();
        app.drain_backend();
        assert_eq!(app.screen, Screen::Login);
        assert_eq!(app.login.step, LoginStep::School);
        assert_eq!(app.login.schools.len(), 1);
    }

    #[test]
    fn refresh_expired_shows_login_and_posts_exactly_one_toast() {
        let (mut app, _commands, events) = real_app_with_backend();
        events.try_send(BackendEvent::SessionExpired).unwrap();
        events.try_send(BackendEvent::SessionExpired).unwrap();
        app.drain_backend();
        assert_eq!(app.screen, Screen::Login);
        assert_eq!(app.session, Session::Expired);
        assert_eq!(app.notifications.session_expired_post_count(), 1);
    }

    #[test]
    fn system_now_follows_the_copenhagen_wall_clock() {
        let expected = jiff::ZonedDateTime::now()
            .with_time_zone(jiff::tz::TimeZone::get("Europe/Copenhagen").unwrap())
            .datetime();
        let now = system_now();
        assert_eq!(
            (now.year(), now.month(), now.day()),
            (expected.year(), expected.month(), expected.day()),
            "app time is Danish wall-clock time like every stored schedule timestamp"
        );
        let now_minutes = i64::from(now.hour()) * 60 + i64::from(now.minute());
        let expected_minutes = i64::from(expected.hour()) * 60 + i64::from(expected.minute());
        // The two clock reads can straddle a minute tick; a timezone mismatch is hours off.
        assert!((now_minutes - expected_minutes).abs() <= 1);
    }

    #[test]
    fn the_changes_dot_counts_unread_high_priority_changes_only() {
        let mut app = App::fixed_demo();
        assert_eq!(app.high_priority_count(), 4);
        assert_eq!(app.unseen_high_priority_count(), 4);
        // Reading the Changes feed clears the dot while the history keeps every entry.
        app.view = View::Changes;
        app.mark_visible_changes_seen();
        assert_eq!(app.unseen_high_priority_count(), 0);
        assert_eq!(app.high_priority_count(), 4);
    }

    #[test]
    fn microsoft_sign_in_events_update_the_app_state_attempt_scoped() {
        let (mut app, mut commands, events) = real_app_with_backend();
        app.request_microsoft_sign_in();
        match commands.try_recv().unwrap() {
            BackendCommand::StartMicrosoftSignIn { attempt } => assert_eq!(attempt, 1),
            other => panic!("unexpected command {other:?}"),
        }
        events
            .try_send(BackendEvent::MicrosoftSignInCode {
                attempt: 1,
                user_code: "ABC123".to_owned(),
                verification_uri: "https://login.microsoft.com/device".to_owned(),
                expires_at: demo::fixed_now(),
            })
            .unwrap();
        app.drain_backend();
        assert!(
            matches!(&app.microsoft, MicrosoftStatus::AwaitingCode { user_code, .. } if user_code == "ABC123")
        );

        // A stale attempt never touches the state.
        events
            .try_send(BackendEvent::MicrosoftSignedIn { attempt: 99 })
            .unwrap();
        app.drain_backend();
        assert!(matches!(
            app.microsoft,
            MicrosoftStatus::AwaitingCode { .. }
        ));

        // Failure is attempt-scoped and keeps the category for the UI.
        events
            .try_send(BackendEvent::MicrosoftSignInFailed {
                attempt: 1,
                error: MicrosoftSignInError::Blocked,
            })
            .unwrap();
        app.drain_backend();
        assert_eq!(app.microsoft, MicrosoftStatus::SignedOut);
        assert_eq!(app.microsoft_error, Some(MicrosoftSignInError::Blocked));

        // Success clears the error and marks the session signed in.
        app.request_microsoft_sign_in();
        events
            .try_send(BackendEvent::MicrosoftSignedIn { attempt: 2 })
            .unwrap();
        app.drain_backend();
        assert_eq!(app.microsoft, MicrosoftStatus::SignedIn);
        assert_eq!(app.microsoft_error, None);

        // Cancel drops a pending device code without a failure event.
        app.request_microsoft_sign_in();
        events
            .try_send(BackendEvent::MicrosoftSignInCode {
                attempt: 3,
                user_code: "XYZ987".to_owned(),
                verification_uri: "https://login.microsoft.com/device".to_owned(),
                expires_at: demo::fixed_now(),
            })
            .unwrap();
        app.drain_backend();
        app.cancel_microsoft_sign_in();
        assert_eq!(app.microsoft, MicrosoftStatus::SignedOut);

        // An expired Microsoft session falls back to signed out (schedule syncing continues).
        app.request_microsoft_sign_in();
        events
            .try_send(BackendEvent::MicrosoftSignedIn { attempt: 4 })
            .unwrap();
        app.drain_backend();
        events
            .try_send(BackendEvent::MicrosoftSessionExpired)
            .unwrap();
        app.drain_backend();
        assert_eq!(app.microsoft, MicrosoftStatus::SignedOut);
    }

    #[test]
    fn only_a_signed_in_session_can_expire_and_the_sheet_follows_the_sign_in() {
        let (mut app, mut commands, events) = real_app_with_backend();
        let now = demo::fixed_now();
        // A student who never connected gets the poller's one expiry message: still "connect".
        events
            .try_send(BackendEvent::MicrosoftSessionExpired)
            .unwrap();
        app.drain_backend();
        assert!(!app.microsoft_expired);

        // A signed-in session that runs out becomes "expired".
        app.microsoft = MicrosoftStatus::SignedIn;
        events
            .try_send(BackendEvent::MicrosoftSessionExpired)
            .unwrap();
        app.drain_backend();
        assert!(app.microsoft_expired);
        assert_eq!(app.microsoft, MicrosoftStatus::SignedOut);

        // Reconnect opens the sheet and asks the backend for a code; a late expiry message
        // never interrupts the sign-in under way.
        app.connect_microsoft();
        assert!(matches!(
            commands.try_recv(),
            Ok(BackendCommand::StartMicrosoftSignIn { attempt: 1 })
        ));
        assert_eq!(app.ms_phase(), Some(Phase::Starting));
        events
            .try_send(BackendEvent::MicrosoftSignInCode {
                attempt: 1,
                user_code: "ABCD1234".to_owned(),
                verification_uri: "https://login.microsoft.com/device".to_owned(),
                expires_at: now + Span::new().minutes(15),
            })
            .unwrap();
        events
            .try_send(BackendEvent::MicrosoftSessionExpired)
            .unwrap();
        app.drain_backend();
        assert_eq!(app.ms_phase(), Some(Phase::Code));

        // Closing the sheet keeps the sign-in; the failure category shows on the open sheet.
        app.dismiss_microsoft_panel();
        assert_eq!(app.ms_phase(), None);
        assert!(matches!(
            app.microsoft,
            MicrosoftStatus::AwaitingCode { .. }
        ));
        app.show_microsoft_code();
        events
            .try_send(BackendEvent::MicrosoftSignInFailed {
                attempt: 1,
                error: MicrosoftSignInError::Blocked,
            })
            .unwrap();
        app.drain_backend();
        assert_eq!(
            app.ms_phase(),
            Some(Phase::Failed(MicrosoftSignInError::Blocked))
        );

        // Success clears the expiry.
        app.connect_microsoft();
        events
            .try_send(BackendEvent::MicrosoftSignedIn { attempt: 2 })
            .unwrap();
        app.drain_backend();
        assert!(!app.microsoft_expired);
        assert_eq!(app.ms_phase(), Some(Phase::Connected));
        app.dismiss_microsoft_panel();

        // Disconnect tells the backend and empties the lists at once.
        app.assignments = demo::work(timeline::week_start(now.date()), now).assignments;
        while commands.try_recv().is_ok() {}
        app.disconnect_microsoft();
        assert!(matches!(
            commands.try_recv(),
            Ok(BackendCommand::MicrosoftSignOut)
        ));
        assert_eq!(app.microsoft, MicrosoftStatus::SignedOut);
        assert!(app.assignments.is_empty());
    }

    #[test]
    fn the_demo_backend_connects_at_once() {
        let (connection, _commands, _events) = BackendConnection::test_connection();
        let now = demo::fixed_now();
        let initial = SnapshotData {
            snapshot: demo::build(timeline::week_start(now.date()), now).snapshot,
            changes: Vec::new(),
            last_sync: None,
            assignments: Vec::new(),
            homework: Vec::new(),
            absence: None,
            grades: Vec::new(),
        };
        let mut app = App::with_backend(
            initial,
            Settings::default(),
            connection,
            None,
            NotificationDispatcher::dry_run(),
            true,
            Session::Active,
            MicrosoftStatus::SignedOut,
        );
        assert_eq!(
            app.microsoft,
            MicrosoftStatus::SignedIn,
            "demo mode counts as connected"
        );
        app.disconnect_microsoft();
        assert_eq!(app.microsoft, MicrosoftStatus::SignedOut);
        app.connect_microsoft();
        assert_eq!(app.microsoft, MicrosoftStatus::SignedIn);
        assert_eq!(app.ms_phase(), Some(Phase::Connected));
    }

    #[test]
    fn snapshot_delivers_work_and_statistics_to_the_app_state() {
        let (mut app, _commands, events) = real_app_with_backend();
        app.microsoft = MicrosoftStatus::SignedIn;
        let now = demo::fixed_now();
        let snapshot = SnapshotData {
            snapshot: demo::build(timeline::week_start(now.date()), now).snapshot,
            changes: Vec::new(),
            last_sync: Some(now),
            assignments: vec![studica_core::model::Assignment {
                id: studica_core::model::AssignmentId("a-1".to_owned()),
                class_name: "Matematik A".to_owned(),
                title: "Opgave 1".to_owned(),
                due: now,
                status: studica_core::model::AssignmentStatus::NotHandedIn,
                grade: None,
                attachments: Vec::new(),
            }],
            homework: vec![studica_core::model::Homework {
                id: studica_core::model::HomeworkId("h-1".to_owned()),
                class_name: "Matematik A".to_owned(),
                text: "Læs kapitel 3".to_owned(),
                completed: false,
                lesson_id: None,
                due: None,
                attachments: Vec::new(),
            }],
            absence: Some(studica_core::model::AbsenceSummary {
                overall_percent: Some(5.5),
                overall_hours: None,
                overall_registrations: 12,
                overall_partial_registrations: 3,
                per_subject: Vec::new(),
            }),
            grades: vec![studica_core::model::Grade {
                class_name: "Matematik A".to_owned(),
                subject: "Matematik".to_owned(),
                grade_label: "12".to_owned(),
                kind: studica_core::model::GradeKind::Exam,
                exam_type: Some("EKS".to_owned()),
                given_at: Some(now),
                comment: None,
                level: None,
            }],
        };
        events
            .try_send(BackendEvent::Snapshot(snapshot.clone()))
            .unwrap();
        app.drain_backend();
        assert_eq!(app.assignments.len(), 1);
        assert_eq!(app.assignments[0].id.0, "a-1");
        assert_eq!(app.homework.len(), 1);
        assert_eq!(app.homework[0].id.0, "h-1");
        let absence = app.absence.as_ref().expect("absence delivered");
        assert_eq!(absence.overall_percent, Some(5.5));
        assert_eq!(app.grades.len(), 1);
        assert_eq!(app.grades[0].grade_label, "12");

        app.disconnect_microsoft();
        events.try_send(BackendEvent::Snapshot(snapshot)).unwrap();
        app.drain_backend();
        assert!(app.assignments.is_empty());
        assert!(app.homework.is_empty());
        assert!(app.absence.is_none());
        assert!(app.grades.is_empty());
    }

    #[test]
    fn demo_disconnect_clears_absence_and_grades_immediately_and_for_later_snapshots() {
        let (connection, _commands, events) = BackendConnection::test_connection();
        let now = demo::fixed_now();
        let with_statistics = SnapshotData {
            snapshot: demo::build(timeline::week_start(now.date()), now).snapshot,
            changes: Vec::new(),
            last_sync: Some(now),
            assignments: Vec::new(),
            homework: Vec::new(),
            absence: Some(studica_core::model::AbsenceSummary {
                overall_percent: Some(5.5),
                overall_hours: None,
                overall_registrations: 12,
                overall_partial_registrations: 3,
                per_subject: Vec::new(),
            }),
            grades: vec![studica_core::model::Grade {
                class_name: "Matematik A".to_owned(),
                subject: "Matematik".to_owned(),
                grade_label: "12".to_owned(),
                kind: studica_core::model::GradeKind::Exam,
                exam_type: Some("EKS".to_owned()),
                given_at: Some(now),
                comment: None,
                level: None,
            }],
        };
        let mut app = App::with_backend(
            with_statistics.clone(),
            Settings::default(),
            connection,
            None,
            NotificationDispatcher::dry_run(),
            true,
            Session::Active,
            MicrosoftStatus::SignedOut,
        );
        assert_eq!(app.microsoft, MicrosoftStatus::SignedIn);
        assert!(app.absence.is_some());
        assert_eq!(app.grades.len(), 1);

        // Disconnect drops the statistics at once ...
        app.disconnect_microsoft();
        assert!(
            app.absence.is_none(),
            "disconnect clears the absence summary immediately"
        );
        assert!(
            app.grades.is_empty(),
            "disconnect clears the grades immediately"
        );

        // ... and the demo source's later snapshots cannot bring them back.
        events
            .try_send(BackendEvent::Snapshot(with_statistics))
            .unwrap();
        app.drain_backend();
        assert!(
            app.absence.is_none(),
            "no absence comes back while disconnected"
        );
        assert!(
            app.grades.is_empty(),
            "no grades come back while disconnected"
        );
    }

    #[test]
    fn exporting_with_a_backend_asks_it_for_the_week_start_and_applies_the_answer() {
        let (mut app, mut commands, events) = windowed_app();
        app.write_calendar("export.ics".into(), CalendarKind::Schedule);
        match commands.try_recv() {
            Ok(BackendCommand::ExportCalendar { from, .. }) => {
                assert_eq!(from, timeline::week_start(demo::fixed_now().date()));
            }
            other => panic!("unexpected command {other:?}"),
        }
        assert_eq!(app.calendar_export, CalendarExport::Idle);
        for (event, want) in [
            (Ok(4), CalendarExport::Saved(4)),
            (Err(CalendarExportError::Empty), CalendarExport::Empty),
            (Err(CalendarExportError::Failed), CalendarExport::Failed),
        ] {
            events
                .try_send(BackendEvent::CalendarExported(event))
                .unwrap();
            assert!(app.drain_backend());
            assert_eq!(app.calendar_export, want);
        }
    }

    #[test]
    fn deadline_export_uses_only_open_work_and_preserves_a_file_on_empty() {
        let mut app = App::fixed_demo();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("deadlines.ics");
        app.homework.clear();
        app.assignments.clear();
        app.homework.push(studica_core::Homework {
            id: studica_core::HomeworkId("demo-id".into()),
            class_name: "Dansk".into(),
            text: "Læs kapitel 2".into(),
            completed: false,
            lesson_id: None,
            due: Some(app.now),
            attachments: Vec::new(),
        });
        app.open_settings();
        let env = rune::Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = rune::Runtime::new(app, crate::ui::view, (1100.0, 1800.0), env);
        rt.frame(0.0);
        rt.click("settings/calendar-deadlines");
        rt.resolve_file_dialog(Some(path.clone())).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.calendar_export, CalendarExport::Saved(1));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("CATEGORIES:HOMEWORK"));
        rt.state.homework[0].completed = true;
        rt.state
            .write_calendar(path.clone(), CalendarKind::Deadlines);
        assert_eq!(rt.state.calendar_export, CalendarExport::Empty);
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }

    #[test]
    fn exporting_without_a_backend_writes_the_schedule_on_screen() {
        let mut app = App::fixed_demo();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("demo.ics");
        app.snapshot.lessons.push(app.snapshot.lessons[0].clone());
        app.write_calendar(path.clone(), CalendarKind::Schedule);
        let CalendarExport::Saved(count) = app.calendar_export else {
            panic!("expected a saved export, got {:?}", app.calendar_export);
        };
        assert!(count > 0);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.starts_with("BEGIN:VCALENDAR\r\n"));
        assert_eq!(text.matches("BEGIN:VEVENT").count(), count);

        app.snapshot.lessons.clear();
        app.snapshot.calendar_events.clear();
        app.snapshot.exams.clear();
        app.write_calendar(directory.path().join("none.ics"), CalendarKind::Schedule);
        assert_eq!(app.calendar_export, CalendarExport::Empty);
        app.snapshot.lessons = demo::build(
            timeline::week_start(demo::fixed_now().date()),
            demo::fixed_now(),
        )
        .snapshot
        .lessons;
        app.write_calendar(
            directory.path().join("missing").join("x.ics"),
            CalendarKind::Schedule,
        );
        assert_eq!(app.calendar_export, CalendarExport::Failed);
    }

    /// The Settings status line under the export button, while it is on screen.
    fn settings_export_status(rt: &rune::Runtime<App>) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings/calendar-status") && !e.exiting)
    }

    #[test]
    fn opening_and_cancelling_the_calendar_dialog_clears_the_last_export_outcome() {
        use rune::{Env, Runtime};
        let mut app = App::fixed_demo();
        app.open_settings();
        app.calendar_export = CalendarExport::Saved(42);
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(app, crate::ui::view, (1100.0, 1600.0), env);
        rt.on_key = Some(on_key);
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert!(
            settings_export_status(&rt).is_some(),
            "the previous result is on screen before the export"
        );

        rt.click("settings/calendar-export");
        assert_eq!(
            rt.state.calendar_export,
            CalendarExport::Idle,
            "opening the dialog clears the previous result"
        );
        assert!(
            rt.file_dialog().is_some(),
            "the save dialog waits for a path or a cancel"
        );
        assert!(
            settings_export_status(&rt).is_none(),
            "no stale status line while the dialog is up"
        );

        rt.resolve_file_dialog(None).expect("a dialog is open");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.calendar_export,
            CalendarExport::Idle,
            "a cancelled dialog leaves the outcome cleared"
        );
        assert!(
            settings_export_status(&rt).is_none(),
            "a cancelled dialog shows no outcome"
        );

        // Answering the next dialog writes the file and reports the new count.
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("demo.ics");
        rt.click("settings/calendar-export");
        rt.resolve_file_dialog(Some(path.clone()))
            .expect("a dialog is open");
        rt.frame(1.0 / 60.0);
        let CalendarExport::Saved(count) = rt.state.calendar_export else {
            panic!(
                "expected a saved export, got {:?}",
                rt.state.calendar_export
            );
        };
        assert!(count > 0);
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap()
                .matches("BEGIN:VEVENT")
                .count(),
            count
        );
        assert!(
            settings_export_status(&rt).is_some(),
            "the new result is on screen"
        );
    }
}
