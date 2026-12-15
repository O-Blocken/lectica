//! Background schedule runtime: one OS thread, one Tokio runtime, one SQLite connection.
//!
//! The worker owns the source, poller and cache. The UI owns only command/event channel endpoints;
//! every event wakes Rune and is applied later by `app::poll` on the UI thread.

use crate::app::Session;
use crate::demo;
use crate::microsoft::{MicrosoftControl, MicrosoftSignInError, drive_microsoft_sign_in};
use crate::platform::autostart;
use crate::platform::keyring::{TokenStore, TokenStoreError};
use crate::real::{
    self, LoginDriveError, LoginSink, Prepare, RealControl, RealEndpoints, RealError, RealSource,
    SchoolChoice,
};
use crate::settings::{self, Settings, SharedSettings};
use crate::timeline;
use crate::ui::login_flow::LoginError;
#[cfg(not(target_os = "android"))]
use directories::ProjectDirs;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Span, ZonedDateTime};
use mitid_auth::flow::Pending;
use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studica_core::Notification;
use studica_core::alerts::{Alert, AlertOptions};
use studica_core::cache::{Cache, ChangeLogEntry, CoreError};
use studica_core::model::{
    AbsenceSummary, Assignment, AttachmentLinks, Grade, Homework, LessonId, LessonStatus, Priority,
    ScheduleEvent, ScheduleSnapshot, WorkUpdate,
};
use studica_core::poller::{
    PauseReason, PollMessage, PollOutcome, Poller, ScheduleSource, SourceError, WindowOutcome,
    fetch_window,
};
use thiserror::Error;
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const DEMO_ENV: &str = "LECTICA_DEMO";
pub const DEMO_CHANGES_ENV: &str = "LECTICA_DEMO_CHANGES";
const RECENT_EVENTS: usize = 200;
const DEMO_INTERVAL: Duration = Duration::from_secs(5);
/// Delay before retrying after a transient persistence failure: polling must resume on its own
/// instead of stopping until the next manual sync or restart.
const PERSISTENCE_RETRY_DELAY: Duration = Duration::from_secs(5 * 60);

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync + 'static>;

#[derive(Debug, Error)]
pub enum BackendError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Real(#[from] RealError),
    #[error(transparent)]
    TokenStore(#[from] TokenStoreError),
}

/// One worker type for production and demo mode. Tests can still use `PendingBackend<S>` directly.
pub enum AppSource {
    Demo(DemoSource),
    Real(Box<RealSource>),
}

impl ScheduleSource for AppSource {
    async fn fetch(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
        match self {
            Self::Demo(source) => source.fetch(from, to).await,
            Self::Real(source) => source.fetch(from, to).await,
        }
    }

    async fn fetch_work(&self, from: Date, to: Date) -> Result<WorkUpdate, SourceError> {
        match self {
            // The demo serves synthetic assignments and homework around its demo week.
            Self::Demo(_) => {
                let now = local_now().map_err(|_| SourceError::Other)?;
                Ok(demo::work(demo::monday_for(now), now))
            }
            Self::Real(source) => source.fetch_work(from, to).await,
        }
    }
}

/// OS-local storage paths. Windows configuration is explicitly `%APPDATA%\lectica`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub cache_db: PathBuf,
    pub demo_cache_db: PathBuf,
    pub settings_toml: PathBuf,
    pub signed_out_marker: PathBuf,
}

impl AppPaths {
    pub fn discover() -> io::Result<Self> {
        // Android: everything lives in the app-private files directory the activity handed over.
        #[cfg(target_os = "android")]
        {
            let dir = crate::android::files_dir()
                .ok_or_else(|| io::Error::other("the app files directory is unavailable"))?;
            Ok(Self::in_dir(dir, dir))
        }
        #[cfg(not(target_os = "android"))]
        {
            Self::discover_desktop()
        }
    }

    pub(crate) fn in_dir(data_dir: &Path, config_dir: &Path) -> Self {
        Self {
            cache_db: data_dir.join("cache.db"),
            demo_cache_db: data_dir.join("cache-demo.db"),
            settings_toml: config_dir.join("settings.toml"),
            signed_out_marker: data_dir.join("signed-out"),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn discover_desktop() -> io::Result<Self> {
        let project = ProjectDirs::from("", "", "lectica")
            .ok_or_else(|| io::Error::other("the OS data directory is unavailable"))?;
        #[cfg(target_os = "windows")]
        let config_dir = {
            let base = directories::BaseDirs::new()
                .ok_or_else(|| io::Error::other("the OS config directory is unavailable"))?;
            base.config_dir().join("lectica")
        };
        #[cfg(not(target_os = "windows"))]
        let config_dir = project.config_dir().to_path_buf();
        Ok(Self::in_dir(project.data_local_dir(), &config_dir))
    }

    pub fn cache_path(&self, demo_mode: bool) -> &Path {
        if demo_mode {
            &self.demo_cache_db
        } else {
            &self.cache_db
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRecord {
    pub id: i64,
    pub detected_at: DateTime,
    pub event: ScheduleEvent,
    pub seen: bool,
}

/// Everything the UI needs for stale-while-revalidate rendering and tray alert state.
/// `PartialEq` only: the absence summary carries `f64` percentages and hours.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotData {
    pub snapshot: ScheduleSnapshot,
    pub changes: Vec<ChangeRecord>,
    pub last_sync: Option<DateTime>,
    /// Assignments from the Teams surface (empty until a Microsoft session syncs).
    pub assignments: Vec<Assignment>,
    /// Homework from the Teams surface (empty until a Microsoft session syncs).
    pub homework: Vec<Homework>,
    /// Absence summary from the Teams statistics call (`None` until it has synced).
    pub absence: Option<AbsenceSummary>,
    /// Grades from the Teams statistics call (empty until it has synced).
    pub grades: Vec<Grade>,
}

impl SnapshotData {
    pub fn unseen_high_priority_ids(&self) -> Vec<i64> {
        self.changes
            .iter()
            .filter(|entry| !entry.seen && entry.event.priority() == Priority::High)
            .map(|entry| entry.id)
            .collect()
    }
}

#[derive(Clone)]
pub enum BackendCommand {
    SyncNow,
    Resume,
    StartLogin {
        attempt: u64,
        username: String,
    },
    SelectSchool {
        attempt: u64,
        code: String,
    },
    /// Start the Microsoft (Teams) device-code sign-in; the UI gets
    /// [`BackendEvent::MicrosoftSignInCode`] with the code to show.
    StartMicrosoftSignIn {
        attempt: u64,
    },
    /// Show a schedule window outside the scheduled one: its cached days are published at once
    /// ([`BackendEvent::Window`]) and the days no earlier fetch covered are fetched and stored,
    /// without change events or notifications.
    LoadWindow {
        from: Date,
        to: Date,
    },
    /// Disconnect the school Microsoft account: the stored credential and every cached Teams
    /// artefact (assignments, homework, absence, grades, lesson homework markers) go; the
    /// schedule keeps syncing.
    MicrosoftSignOut,
    /// Write the selected cached calendar from `from` for [`EXPORT_WEEKS`] weeks to `path` as an
    /// iCalendar file; answered with [`BackendEvent::CalendarExported`].
    #[cfg_attr(target_os = "android", allow(dead_code))] // desktop file dialog only
    ExportCalendar {
        kind: CalendarKind,
        path: PathBuf,
        from: Date,
    },
    #[cfg_attr(target_os = "android", allow(dead_code))] // tray-only; Android has no tray
    SetNotificationsPaused(bool),
    SettingsChanged(Settings),
    MarkSeen(Vec<i64>),
    SignOut,
    Shutdown,
}

impl fmt::Debug for BackendCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartLogin { attempt, .. } => formatter
                .debug_struct("StartLogin")
                .field("attempt", attempt)
                .field("username", &"<redacted>")
                .finish(),
            Self::SelectSchool { attempt, .. } => formatter
                .debug_struct("SelectSchool")
                .field("attempt", attempt)
                .field("code", &"<redacted>")
                .finish(),
            Self::SyncNow => formatter.write_str("SyncNow"),
            Self::Resume => formatter.write_str("Resume"),
            Self::StartMicrosoftSignIn { attempt } => formatter
                .debug_struct("StartMicrosoftSignIn")
                .field("attempt", attempt)
                .finish(),
            Self::LoadWindow { from, to } => formatter
                .debug_struct("LoadWindow")
                .field("from", from)
                .field("to", to)
                .finish(),
            Self::MicrosoftSignOut => formatter.write_str("MicrosoftSignOut"),
            // The chosen path can name the student's home directory: never print it.
            Self::ExportCalendar { from, .. } => formatter
                .debug_struct("ExportCalendar")
                .field("from", from)
                .finish_non_exhaustive(),
            Self::SetNotificationsPaused(paused) => formatter
                .debug_tuple("SetNotificationsPaused")
                .field(paused)
                .finish(),
            Self::SettingsChanged(settings) => formatter
                .debug_tuple("SettingsChanged")
                .field(settings)
                .finish(),
            Self::MarkSeen(ids) => formatter.debug_tuple("MarkSeen").field(ids).finish(),
            Self::SignOut => formatter.write_str("SignOut"),
            Self::Shutdown => formatter.write_str("Shutdown"),
        }
    }
}

/// How complete a published [`WindowData`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    /// The cached days are shown while the missing ones are fetched.
    Loading,
    /// Every day of the window is covered: nothing was or is still to be fetched.
    Ready,
    /// The missing days could not be fetched (offline, signed out, session expired); the cached
    /// days are all there is. Visiting the window again tries once more.
    Unavailable,
}

/// One schedule window requested with [`BackendCommand::LoadWindow`]. `snapshot.from..=to` is
/// exactly the requested window, so the UI can tell a stale answer from the current one.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowData {
    pub snapshot: ScheduleSnapshot,
    pub state: WindowState,
}

#[derive(Debug)]
pub enum BackendEvent {
    SyncStarted,
    Snapshot(SnapshotData),
    /// A navigated-to window, first from the cache and then again once fetched.
    Window(WindowData),
    Notifications(Vec<Notification>),
    /// Deadline reminders, new-grade notices and the weekly preview.
    Alerts(Vec<Alert>),
    SyncFailed {
        error: SourceError,
        retry_in: Duration,
    },
    SessionExpired,
    SignedOut,
    LoginPending {
        attempt: u64,
        pending: Pending,
    },
    LoginApproved {
        attempt: u64,
    },
    LoginReady {
        attempt: u64,
    },
    LoginFailed {
        attempt: u64,
        error: LoginError,
    },
    SchoolSelection {
        attempt: u64,
        schools: Vec<SchoolChoice>,
    },
    /// The Microsoft device code to show: open `verification_uri`, enter `user_code` before
    /// `expires_at` (Danish wall-clock).
    MicrosoftSignInCode {
        attempt: u64,
        user_code: String,
        verification_uri: String,
        expires_at: DateTime,
    },
    /// The Microsoft sign-in completed and the refresh token is stored.
    MicrosoftSignedIn {
        attempt: u64,
    },
    /// The Microsoft sign-in failed with a UI-facing category.
    MicrosoftSignInFailed {
        attempt: u64,
        error: MicrosoftSignInError,
    },
    /// The Microsoft (Teams) session expired: assignments/homework syncing pauses until the
    /// user signs in again. Schedule syncing is unaffected.
    MicrosoftSessionExpired,
    SettingsApplied(Settings),
    /// The answer to [`BackendCommand::ExportCalendar`]: how many events the file holds.
    CalendarExported(Result<usize, CalendarExportError>),
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarKind {
    Schedule,
    Deadlines,
}

pub(crate) fn save_calendar(path: &Path, text: &str) -> Result<usize, CalendarExportError> {
    let count = studica_core::calendar::event_count(text);
    if count == 0 {
        return Err(CalendarExportError::Empty);
    }
    std::fs::write(path, text).map_err(|_| CalendarExportError::Failed)?;
    Ok(count)
}

/// Why a calendar export wrote no file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarExportError {
    /// The cache holds nothing to export.
    Empty,
    /// The cache could not be read or the file could not be written.
    Failed,
}

/// How many weeks, counted from the start of the current one, a calendar export covers. The
/// export wording in the message catalogs spells this number out. Eight weeks is as far ahead
/// as the cache keeps lessons (56 days).
pub const EXPORT_WEEKS: i32 = 8;

/// UI-side channel endpoints. The receiver is drained only by `app::poll`.
pub struct BackendConnection {
    commands: mpsc::Sender<BackendCommand>,
    events: mpsc::Receiver<BackendEvent>,
    login_cancel: mpsc::Sender<u64>,
    microsoft_cancel: mpsc::Sender<u64>,
}

impl BackendConnection {
    pub fn send(&self, command: BackendCommand) -> bool {
        match self.commands.try_send(command) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "backend command could not be queued");
                false
            }
        }
    }

    pub fn cancel_login(&self, attempt: u64) -> bool {
        self.login_cancel.try_send(attempt).is_ok()
    }

    /// Cancels a pending Microsoft sign-in attempt.
    pub fn cancel_microsoft_sign_in(&self, attempt: u64) -> bool {
        self.microsoft_cancel.try_send(attempt).is_ok()
    }

    pub fn try_event(&mut self) -> Result<BackendEvent, mpsc::error::TryRecvError> {
        self.events.try_recv()
    }

    #[cfg(test)]
    pub fn test_connection() -> (
        Self,
        mpsc::Receiver<BackendCommand>,
        mpsc::Sender<BackendEvent>,
    ) {
        let (commands, command_receiver) = mpsc::channel(8);
        let (events, event_receiver) = mpsc::channel(8);
        let (login_cancel, _cancel_receiver) = mpsc::channel(8);
        let (microsoft_cancel, _microsoft_cancel_receiver) = mpsc::channel(8);
        (
            Self {
                commands,
                events: event_receiver,
                login_cancel,
                microsoft_cancel,
            },
            command_receiver,
            events,
        )
    }
}

/// A configured worker that has already read the cache but has not started polling yet.
pub struct PendingBackend<S> {
    worker: BackendWorker<S>,
    startup_session: Session,
    startup_microsoft: crate::app::MicrosoftStatus,
}

impl<S> PendingBackend<S>
where
    S: ScheduleSource + Send + 'static,
{
    /// Generic offline seam used by the demo and by small worker tests.
    pub fn new(
        source: S,
        cache: Cache,
        settings: Settings,
        settings_path: Option<PathBuf>,
        token_store: TokenStore,
        interval_override: Option<Duration>,
    ) -> Result<(Self, BackendConnection, SnapshotData), CoreError> {
        Self::assemble(
            source,
            cache,
            settings::shared(settings),
            settings_path,
            token_store,
            interval_override,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        source: S,
        cache: Cache,
        settings: SharedSettings,
        settings_path: Option<PathBuf>,
        token_store: TokenStore,
        interval_override: Option<Duration>,
        real: Option<(RealControl, Session)>,
        microsoft: Option<MicrosoftControl>,
    ) -> Result<(Self, BackendConnection, SnapshotData), CoreError> {
        let (real, startup_session) = match real {
            Some((control, session)) => (Some(control), session),
            None => (None, Session::Active),
        };
        let initial = read_snapshot(&cache, &AttachmentLinks::default(), local_now()?)?;
        let (poller_messages, message_receiver) = mpsc::channel(64);
        let mut poller = Poller::new(source, cache, poller_messages);
        match startup_session {
            Session::Active => {}
            Session::Expired => poller.pause(PauseReason::SessionExpired),
            Session::SignedOut => poller.pause(PauseReason::SignedOut),
        }
        let (commands, command_receiver) = mpsc::channel(64);
        let (events, event_receiver) = mpsc::channel(64);
        let (login_cancel, login_cancel_receiver) = mpsc::channel(8);
        let (microsoft_cancel, microsoft_cancel_receiver) = mpsc::channel(8);
        let worker = BackendWorker {
            poller,
            message_receiver,
            command_receiver,
            login_cancel_receiver,
            microsoft_cancel_receiver,
            event_sender: events,
            wake: None,
            settings,
            settings_path,
            token_store,
            real,
            microsoft: microsoft.clone(),
            login_attempt: 0,
            interval_override,
            periodic: true,
            stash: VecDeque::new(),
        };
        let startup_microsoft = if microsoft
            .as_ref()
            .is_some_and(MicrosoftControl::startup_signed_in)
        {
            crate::app::MicrosoftStatus::SignedIn
        } else {
            crate::app::MicrosoftStatus::SignedOut
        };
        Ok((
            Self {
                worker,
                startup_session,
                startup_microsoft,
            },
            BackendConnection {
                commands,
                events: event_receiver,
                login_cancel,
                microsoft_cancel,
            },
            initial,
        ))
    }

    pub fn startup_session(&self) -> Session {
        self.startup_session
    }

    /// The Microsoft (Teams) session state the UI should start in.
    pub fn startup_microsoft(&self) -> crate::app::MicrosoftStatus {
        self.startup_microsoft.clone()
    }

    /// Start the single background thread. Dropping the returned JoinHandle detaches it; Quit is
    /// signalled through BackendCommand::Shutdown from Rune's on_quit hook.
    pub fn spawn(self, wake: impl Fn() + Send + Sync + 'static) -> io::Result<()> {
        let wake: Wake = Arc::new(wake);
        let worker = self.worker;
        let startup_events = worker.event_sender.clone();
        let startup_wake = wake.clone();
        // Rune returns from app.run() as soon as it installs the Android UI. Its teardown drops
        // the connection or requests shutdown. Hold the guard until the worker actually exits.
        #[cfg(target_os = "android")]
        let foreground = crate::android::foreground_backend_guard();
        std::thread::Builder::new()
            .name("lectica-backend".to_owned())
            .spawn(move || {
                #[cfg(target_os = "android")]
                let _foreground = foreground;
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        tracing::error!(%error, "backend runtime could not be created");
                        let _ = startup_events.blocking_send(BackendEvent::Error(format!(
                            "background runtime could not start: {error}"
                        )));
                        startup_wake();
                        return;
                    }
                };
                runtime.block_on(worker.run(wake));
            })
            .map(|_detached| ())
    }
}

/// What one [`PendingBackend::sync_once`] run produced.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Debug, Default)]
pub struct SyncOnce {
    /// The structured schedule notifications to show.
    pub notifications: Vec<Notification>,
    /// Deadline reminders, new-grade notices and the weekly preview to show.
    pub alerts: Vec<Alert>,
    /// The sync found the session expired (it was active when the run started).
    pub session_expired: bool,
    /// There is nothing to sync: signed out, already expired, or no school chosen yet.
    pub inactive: bool,
}

#[cfg(any(target_os = "android", test))]
impl SyncOnce {
    /// A periodic job should stop when another sign-in or school selection is needed.
    pub(crate) fn should_stop_job(&self) -> bool {
        self.session_expired || self.inactive
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl<S> PendingBackend<S>
where
    S: ScheduleSource + Send + 'static,
{
    /// Runs one schedule sync on the calling thread and returns what it reported, without a UI
    /// or timers: the Android background job. The cache, session refresh, diffing and change log
    /// are the same as the UI's backend; nothing is published anywhere else.
    pub fn sync_once(self, mut connection: BackendConnection) -> io::Result<SyncOnce> {
        let mut outcome = SyncOnce::default();
        if self.startup_session != Session::Active {
            outcome.inactive = true;
            return Ok(outcome);
        }
        let mut worker = self.worker;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(worker.sync(false));
        drop(worker);
        while let Ok(event) = connection.try_event() {
            match event {
                BackendEvent::Notifications(notifications) => {
                    outcome.notifications.extend(notifications);
                }
                BackendEvent::Alerts(alerts) => outcome.alerts.extend(alerts),
                BackendEvent::SessionExpired => outcome.session_expired = true,
                BackendEvent::SignedOut | BackendEvent::SchoolSelection { .. } => {
                    outcome.inactive = true;
                }
                _ => {}
            }
        }
        Ok(outcome)
    }
}

struct BackendWorker<S> {
    poller: Poller<S>,
    message_receiver: mpsc::Receiver<PollMessage>,
    command_receiver: mpsc::Receiver<BackendCommand>,
    login_cancel_receiver: mpsc::Receiver<u64>,
    microsoft_cancel_receiver: mpsc::Receiver<u64>,
    event_sender: mpsc::Sender<BackendEvent>,
    wake: Option<Wake>,
    settings: SharedSettings,
    settings_path: Option<PathBuf>,
    token_store: TokenStore,
    real: Option<RealControl>,
    microsoft: Option<MicrosoftControl>,
    login_attempt: u64,
    interval_override: Option<Duration>,
    periodic: bool,
    /// Commands that arrived while a window fetch was in flight; they run before the channel.
    stash: VecDeque<BackendCommand>,
}

enum WakeReason {
    Timer,
    Command(Option<BackendCommand>),
}

impl<S> BackendWorker<S>
where
    S: ScheduleSource + Send + 'static,
{
    async fn run(mut self, wake: Wake) {
        self.wake = Some(wake);
        let mut next_deadline = if self.poller.is_paused() {
            None
        } else {
            Some(Instant::now())
        };
        loop {
            let reason = if let Some(command) = self.stash.pop_front() {
                WakeReason::Command(Some(command))
            } else {
                match next_deadline {
                    Some(deadline) => {
                        tokio::select! {
                            () = tokio::time::sleep_until(deadline) => WakeReason::Timer,
                            command = self.command_receiver.recv() => WakeReason::Command(command),
                        }
                    }
                    None => WakeReason::Command(self.command_receiver.recv().await),
                }
            };
            match reason {
                WakeReason::Timer => {
                    let delay = self.sync(false).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(None | Some(BackendCommand::Shutdown)) => {
                    tracing::info!("backend stopped");
                    return;
                }
                WakeReason::Command(Some(BackendCommand::SyncNow)) => {
                    if self.poller.is_paused() {
                        tracing::debug!("manual sync ignored while polling is paused");
                        continue;
                    }
                    let delay = self.sync(true).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::Resume)) => {
                    self.poller.resume();
                    let delay = self.sync(true).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::LoadWindow { from, to })) => {
                    self.load_window(from, to).await;
                }
                WakeReason::Command(Some(BackendCommand::ExportCalendar { kind, path, from })) => {
                    let result = self.export_calendar(&path, from, kind);
                    self.emit(BackendEvent::CalendarExported(result)).await;
                }
                WakeReason::Command(Some(BackendCommand::StartLogin { attempt, username })) => {
                    let delay = self.start_login(attempt, &username).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::SelectSchool { attempt, code })) => {
                    let delay = self.select_school(attempt, &code).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::StartMicrosoftSignIn { attempt })) => {
                    let delay = self.start_microsoft_sign_in(attempt).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::MicrosoftSignOut)) => {
                    self.microsoft_sign_out().await;
                }
                WakeReason::Command(Some(BackendCommand::SetNotificationsPaused(paused))) => {
                    settings::lock(&self.settings).notifications_paused = paused;
                    self.save_settings().await;
                    let settings = self.settings_snapshot();
                    self.emit(BackendEvent::SettingsApplied(settings)).await;
                }
                WakeReason::Command(Some(BackendCommand::SettingsChanged(mut next))) => {
                    let autostart_changed = {
                        let current = settings::lock(&self.settings);
                        // Session identity is backend-owned; a stale UI preferences copy cannot
                        // overwrite a school/entity discovered by the real source.
                        next.school_code = current.school_code.clone();
                        next.student_entity_id = current.student_entity_id.clone();
                        current.start_with_os != next.start_with_os
                    };
                    *settings::lock(&self.settings) = next;
                    self.save_settings().await;
                    if autostart_changed {
                        match autostart::apply(self.settings_snapshot().start_with_os) {
                            Ok(status) => tracing::info!(?status, "autostart preference applied"),
                            Err(error) => {
                                self.emit(BackendEvent::Error(format!(
                                    "autostart could not be updated: {error}"
                                )))
                                .await;
                            }
                        }
                    }
                    let settings = self.settings_snapshot();
                    self.emit(BackendEvent::SettingsApplied(settings)).await;
                }
                WakeReason::Command(Some(BackendCommand::MarkSeen(ids))) => {
                    if let Err(error) = self.poller.cache().mark_seen(&ids) {
                        self.emit(BackendEvent::Error(format!(
                            "change log could not be updated: {error}"
                        )))
                        .await;
                    }
                }
                WakeReason::Command(Some(BackendCommand::SignOut)) => {
                    let result = if let Some(control) = self.real.clone() {
                        control.sign_out().await
                    } else {
                        self.token_store.delete().map_err(RealError::from)
                    };
                    if let Err(error) = result {
                        self.emit(BackendEvent::Error(format!(
                            "stored session could not be cleared: {error}"
                        )))
                        .await;
                    }
                    // Sign-out covers both accounts: the Microsoft credential is cleared too.
                    if let Some(microsoft) = self.microsoft.clone()
                        && let Err(error) = microsoft.sign_out().await
                    {
                        self.emit(BackendEvent::Error(format!(
                            "stored Microsoft session could not be cleared: {}",
                            error.diagnostic()
                        )))
                        .await;
                    }
                    settings::lock(&self.settings).clear_session_identity();
                    self.save_settings().await;
                    self.poller.forget_attachment_links();
                    if let Err(error) = self.poller.cache().purge() {
                        self.emit(BackendEvent::Error(format!(
                            "cached schedule could not be cleared: {error}"
                        )))
                        .await;
                    }
                    match empty_snapshot_data() {
                        Ok(data) => self.publish_snapshot(data).await,
                        Err(error) => {
                            self.emit(BackendEvent::Error(format!(
                                "cleared schedule state could not be prepared: {error}"
                            )))
                            .await;
                        }
                    }
                    self.poller.pause(PauseReason::SignedOut);
                    next_deadline = None;
                    self.emit(BackendEvent::SignedOut).await;
                    tracing::info!("signed out; cached schedule purged and polling paused");
                }
            }
        }
    }

    fn settings_snapshot(&self) -> Settings {
        settings::lock(&self.settings).clone()
    }

    async fn start_login(&mut self, attempt: u64, username: &str) -> Option<Duration> {
        self.login_attempt = attempt;
        // Cancellations pushed while no login was running (dismissing an error banner, sign-out)
        // must not clog the bounded channel and silently swallow a real cancel later.
        drain_stale_cancels(&mut self.login_cancel_receiver);
        let Some(control) = self.real.clone() else {
            self.emit(BackendEvent::LoginFailed {
                attempt,
                error: LoginError::Network,
            })
            .await;
            return None;
        };
        let transport = match real::production_transport() {
            Ok(transport) => transport,
            Err(error) => {
                self.emit(BackendEvent::LoginFailed {
                    attempt,
                    error: LoginError::from(&error),
                })
                .await;
                return None;
            }
        };
        let wake = self.wake.clone().unwrap_or_else(|| Arc::new(|| {}));
        let result = real::drive_login(
            control,
            transport,
            rand::fill,
            attempt,
            username,
            &mut self.login_cancel_receiver,
            LoginSink {
                events: self.event_sender.clone(),
                wake,
            },
        )
        .await;
        match result {
            Ok(prepared) => self.login_prepared(attempt, prepared).await,
            Err(LoginDriveError::Cancelled) => {
                tracing::debug!(attempt, "login driver cancelled");
                None
            }
            Err(error) => {
                let category = real::login_error(&error);
                let login_error = login_error(&error);
                let detail = error.diagnostic();
                tracing::info!(attempt, category = ?category, detail = %detail, "login driver failed");
                self.emit(BackendEvent::LoginFailed {
                    attempt,
                    error: login_error,
                })
                .await;
                None
            }
        }
    }

    async fn select_school(&mut self, attempt: u64, code: &str) -> Option<Duration> {
        self.login_attempt = attempt;
        let control = self.real.clone()?;
        let result = match control.select_school(code).await {
            Ok(()) => control.prepare().await,
            Err(error) => Err(error),
        };
        match result {
            Ok(prepared) => self.login_prepared(attempt, prepared).await,
            Err(error) => {
                self.emit(BackendEvent::LoginFailed {
                    attempt,
                    error: LoginError::Network,
                })
                .await;
                tracing::debug!(category = ?error.source_error(), "school selection failed");
                None
            }
        }
    }

    async fn login_prepared(&mut self, attempt: u64, prepared: Prepare) -> Option<Duration> {
        match prepared {
            Prepare::Ready => {
                self.poller.resume();
                self.emit(BackendEvent::LoginReady { attempt }).await;
                self.sync(true).await
            }
            Prepare::Schools(schools) => {
                self.emit(BackendEvent::SchoolSelection { attempt, schools })
                    .await;
                None
            }
            Prepare::SignedOut => {
                self.poller.pause(PauseReason::SignedOut);
                self.emit(BackendEvent::SignedOut).await;
                None
            }
        }
    }

    /// Drops the Microsoft session: the stored credential, the in-memory tokens and every cached
    /// Teams artefact (assignments, homework, absence, grades and the lesson homework markers).
    /// The schedule is untouched, and the poller's work sync pauses itself on the next round (no
    /// session), which the UI already treats as "not connected".
    async fn microsoft_sign_out(&mut self) {
        if let Some(microsoft) = self.microsoft.clone()
            && let Err(error) = microsoft.sign_out().await
        {
            self.emit(BackendEvent::Error(format!(
                "stored Microsoft session could not be cleared: {}",
                error.diagnostic()
            )))
            .await;
        }
        self.poller.forget_attachment_links();
        if let Err(error) = self.poller.cache().clear_work() {
            self.emit(BackendEvent::Error(format!(
                "cached Teams data could not be cleared: {error}"
            )))
            .await;
        }
        match local_now()
            .and_then(|now| read_snapshot(self.poller.cache(), self.poller.attachment_links(), now))
        {
            Ok(data) => self.publish_snapshot(data).await,
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "cleared Teams state could not be published: {error}"
                )))
                .await;
            }
        }
        tracing::info!("microsoft session cleared; cached Teams data removed");
    }

    /// Runs the Microsoft device-code sign-in and emits its terminal event. Returns the delay
    /// after a successful sign-in (a fresh work sync runs immediately).
    async fn start_microsoft_sign_in(&mut self, attempt: u64) -> Option<Duration> {
        let Some(control) = self.microsoft.clone() else {
            self.emit(BackendEvent::MicrosoftSignInFailed {
                attempt,
                error: MicrosoftSignInError::Unexpected,
            })
            .await;
            return None;
        };
        let wake = self.wake.clone().unwrap_or_else(|| Arc::new(|| {}));
        let result = drive_microsoft_sign_in(
            control,
            attempt,
            &mut self.microsoft_cancel_receiver,
            LoginSink {
                events: self.event_sender.clone(),
                wake,
            },
        )
        .await;
        match result {
            Ok(()) => {
                tracing::info!(attempt, "microsoft sign-in completed");
                self.poller.resume_work();
                self.emit(BackendEvent::MicrosoftSignedIn { attempt }).await;
                self.sync(true).await
            }
            Err(MicrosoftSignInError::Cancelled) => {
                tracing::debug!(attempt, "microsoft sign-in cancelled");
                None
            }
            Err(error) => {
                tracing::debug!(
                    attempt,
                    category = error.diagnostic(),
                    "microsoft sign-in failed"
                );
                self.emit(BackendEvent::MicrosoftSignInFailed { attempt, error })
                    .await;
                None
            }
        }
    }

    fn deadline(&self, delay: Option<Duration>) -> Option<Instant> {
        if !self.periodic {
            return None;
        }
        delay.map(|delay| Instant::now() + delay)
    }

    /// Poll once, publish fresh cache state, then forward the core's notifications/session events.
    async fn sync(&mut self, manual: bool) -> Option<Duration> {
        if manual {
            self.emit(BackendEvent::SyncStarted).await;
        }
        if let Some(control) = self.real.clone() {
            match control.prepare().await {
                Ok(Prepare::Ready) => {}
                Ok(Prepare::Schools(schools)) => {
                    self.emit(BackendEvent::SchoolSelection {
                        attempt: self.login_attempt,
                        schools,
                    })
                    .await;
                    return None;
                }
                Ok(Prepare::SignedOut) => {
                    self.poller.pause(PauseReason::SignedOut);
                    self.emit(BackendEvent::SignedOut).await;
                    return None;
                }
                Err(error) if error.is_session_expired() => {
                    self.poller.pause(PauseReason::SessionExpired);
                    self.emit(BackendEvent::SessionExpired).await;
                    return None;
                }
                Err(error) => {
                    control.fail_next(error.source_error()).await;
                }
            }
        }
        self.apply_alert_options();
        let now = match local_now() {
            Ok(now) => now,
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "local time could not be resolved: {error}"
                )))
                .await;
                return Some(PERSISTENCE_RETRY_DELAY);
            }
        };
        let mut rng = rand::rng();
        let outcome = match self.poller.sync(now, &mut rng).await {
            Ok(outcome) => outcome,
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "schedule sync could not be persisted: {error}"
                )))
                .await;
                // A transient persistence failure must not stop the polling schedule.
                return Some(PERSISTENCE_RETRY_DELAY);
            }
        };
        let category = match &outcome {
            PollOutcome::Baseline { .. } => "baseline",
            PollOutcome::Synced { .. } => "synced",
            PollOutcome::Backoff { .. } => "backoff",
            PollOutcome::SessionExpired => "session-expired",
            PollOutcome::Paused { .. } => "paused",
        };
        tracing::debug!(manual, outcome = category, "schedule sync outcome");
        match &outcome {
            PollOutcome::Baseline { .. } => {
                tracing::info!(manual, "initial schedule baseline stored without changes");
            }
            PollOutcome::Synced {
                events,
                notifications,
                ..
            } => {
                tracing::info!(events, notifications, manual, "schedule sync completed");
            }
            PollOutcome::Backoff { .. }
            | PollOutcome::SessionExpired
            | PollOutcome::Paused { .. } => {}
        }
        if matches!(
            &outcome,
            PollOutcome::Baseline { .. } | PollOutcome::Synced { .. }
        ) {
            match read_snapshot(self.poller.cache(), self.poller.attachment_links(), now) {
                Ok(data) => self.publish_snapshot(data).await,
                Err(error) => {
                    self.emit(BackendEvent::Error(format!(
                        "fresh schedule state could not be read: {error}"
                    )))
                    .await;
                }
            }
        }
        let delay = outcome.next_delay();
        let delay = self.interval_override.filter(|_| delay.is_some()).or(delay);
        self.forward_messages().await;
        delay
    }

    /// Hands the notification toggles from Settings to the poller before each sync.
    fn apply_alert_options(&mut self) {
        let options = {
            let settings = settings::lock(&self.settings);
            AlertOptions {
                deadlines: settings.notify_deadlines,
                grades: settings.notify_grades,
                weekly: settings.notify_weekly,
                paused: settings.notifications_paused,
            }
        };
        self.poller.set_alert_options(options);
    }

    async fn publish_snapshot(&self, data: SnapshotData) {
        self.emit(BackendEvent::Snapshot(data)).await;
    }

    /// Render the cached schedule or outstanding deadlines to an `.ics` file. Nothing
    /// is fetched and nothing is logged.
    fn export_calendar(
        &mut self,
        path: &Path,
        from: Date,
        kind: CalendarKind,
    ) -> Result<usize, CalendarExportError> {
        let to = timeline::add_days(from, EXPORT_WEEKS * 7 - 1);
        let cache = self.poller.cache();
        let now = jiff::Timestamp::now();
        let text = match kind {
            CalendarKind::Schedule => {
                let snapshot = cache
                    .load_snapshot(from, to)
                    .map_err(|_| CalendarExportError::Failed)?;
                studica_core::to_ical(&snapshot, &[], now)
            }
            CalendarKind::Deadlines => {
                let assignments = cache
                    .load_assignments()
                    .map_err(|_| CalendarExportError::Failed)?;
                let homework = cache
                    .load_homeworks()
                    .map_err(|_| CalendarExportError::Failed)?;
                studica_core::calendar::deadlines_to_ical(&assignments, &homework, from, to, now)
            }
        };
        save_calendar(path, &text)
    }

    /// Serves one navigated-to window: the cached days at once, then whatever no earlier fetch
    /// covered. The scheduled poll, its baseline, its change log and its notifications are not
    /// involved; a 401 still pauses polling and signals the expiry once.
    ///
    /// A fetch in flight is dropped when the user asks for another window meanwhile (its answer
    /// would be stale anyway), so a slow network never delays the next window's cached days. Any
    /// other command that arrives in the meantime waits in `stash` and runs afterwards.
    async fn load_window(&mut self, from: Date, to: Date) {
        let Some(from_to) = checked_window(from, to) else {
            tracing::debug!("window request outside the supported span ignored");
            return;
        };
        let (from, to) = from_to;
        let covered = match self.poller.window_covered(from, to) {
            Ok(covered) => covered,
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "schedule window could not be read: {error}"
                )))
                .await;
                return;
            }
        };
        let paused = self.poller.is_paused();
        let first = if covered {
            WindowState::Ready
        } else if paused {
            WindowState::Unavailable
        } else {
            WindowState::Loading
        };
        self.publish_window(from, to, first).await;
        if covered || paused {
            return;
        }
        if let Some(control) = self.real.clone() {
            match control.prepare().await {
                Ok(Prepare::Ready) => {}
                Err(error) if error.is_session_expired() => {
                    self.poller.pause(PauseReason::SessionExpired);
                    self.emit(BackendEvent::SessionExpired).await;
                    self.publish_window(from, to, WindowState::Unavailable)
                        .await;
                    return;
                }
                // School choice, sign-out and refresh trouble belong to the scheduled sync,
                // which surfaces them; browsing just keeps what is cached.
                _ => {
                    self.publish_window(from, to, WindowState::Unavailable)
                        .await;
                    return;
                }
            }
        }
        let outcome = {
            let fetch = self.poller.load_window(from, to);
            tokio::pin!(fetch);
            loop {
                tokio::select! {
                    outcome = &mut fetch => break Some(outcome),
                    command = self.command_receiver.recv() => match command {
                        Some(next @ BackendCommand::LoadWindow { .. }) => {
                            self.stash.push_back(next);
                            break None;
                        }
                        Some(other) => self.stash.push_back(other),
                        // The UI is gone; the run loop sees the closed channel next.
                        None => break None,
                    },
                }
            }
        };
        let Some(outcome) = outcome else {
            return;
        };
        let state = match outcome {
            Ok(WindowOutcome::Covered | WindowOutcome::Fetched) => WindowState::Ready,
            Ok(WindowOutcome::SessionExpired) => {
                self.forward_messages().await;
                WindowState::Unavailable
            }
            Ok(WindowOutcome::Paused { .. }) => WindowState::Unavailable,
            Ok(WindowOutcome::Failed { error }) => {
                tracing::debug!(?error, "schedule window could not be fetched");
                WindowState::Unavailable
            }
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "schedule window could not be stored: {error}"
                )))
                .await;
                WindowState::Unavailable
            }
        };
        self.publish_window(from, to, state).await;
    }

    async fn publish_window(&self, from: Date, to: Date, state: WindowState) {
        match self.poller.cache().load_snapshot(from, to) {
            Ok(snapshot) => {
                self.emit(BackendEvent::Window(WindowData { snapshot, state }))
                    .await;
            }
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "schedule window could not be read: {error}"
                )))
                .await;
            }
        }
    }

    async fn forward_messages(&mut self) {
        while let Ok(message) = self.message_receiver.try_recv() {
            match message {
                PollMessage::Notifications(notifications) => {
                    self.emit(BackendEvent::Notifications(notifications)).await;
                }
                PollMessage::Alerts(alerts) => {
                    self.emit(BackendEvent::Alerts(alerts)).await;
                }
                PollMessage::SessionExpired => {
                    tracing::warn!("schedule source reported an expired session; polling paused");
                    self.emit(BackendEvent::SessionExpired).await;
                }
                PollMessage::MicrosoftSessionExpired => {
                    tracing::warn!("microsoft session expired; work syncing paused");
                    self.emit(BackendEvent::MicrosoftSessionExpired).await;
                }
                PollMessage::SyncFailed { error, retry_in } => {
                    tracing::warn!(
                        ?error,
                        retry_seconds = retry_in.as_secs(),
                        "schedule sync failed"
                    );
                    self.emit(BackendEvent::SyncFailed { error, retry_in })
                        .await;
                }
            }
        }
    }

    async fn save_settings(&mut self) {
        let Some(path) = self.settings_path.as_deref() else {
            return;
        };
        match settings::save(path, &self.settings_snapshot()) {
            Ok(()) => tracing::info!("settings saved"),
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "settings could not be saved: {error}"
                )))
                .await;
            }
        }
    }

    async fn emit(&self, event: BackendEvent) {
        #[cfg(target_os = "android")]
        crate::android::widget::on_backend_event(&event);
        if self.event_sender.send(event).await.is_ok()
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }
}

/// Drop buffered login cancellations so the bounded channel can never stay full of stale
/// attempts and silently swallow the real cancel of a later login.
fn drain_stale_cancels(receiver: &mut mpsc::Receiver<u64>) {
    while receiver.try_recv().is_ok() {}
}

/// Maps the detailed backend category (`real::login_error`) onto the login screen's states.
fn login_error(error: &LoginDriveError) -> LoginError {
    use crate::real::LoginError as Detail;
    match crate::real::login_error(error) {
        Detail::Network | Detail::Cancelled => LoginError::Network,
        Detail::Timeout => LoginError::Timeout,
        Detail::Protocol { .. } => LoginError::Protocol,
        Detail::StateMismatch | Detail::Authentication => LoginError::Verification,
        Detail::TokenPersistence => LoginError::SessionSave,
        Detail::AvailableSchools
        | Detail::AuthorizationClaims
        | Detail::StudentProfile
        | Detail::ScheduleBootstrap => LoginError::Studica,
        Detail::Rejected => LoginError::Rejected,
        Detail::Expired => LoginError::Expired,
        Detail::BotCheck => LoginError::BotCheck,
        Detail::UnknownUser => LoginError::UnknownUser,
        Detail::ParallelSessions => LoginError::ParallelSessions,
        Detail::NoApp => LoginError::NoApp,
    }
}

/// Reads what the UI shows from the cache. `links` puts the attachment addresses of the latest
/// work sync back on the cached attachments (the cache never stores them).
fn read_snapshot(
    cache: &Cache,
    links: &AttachmentLinks,
    now: DateTime,
) -> Result<SnapshotData, CoreError> {
    // The whole fetch window (this week plus next) is loaded: the poller caches both weeks and
    // the UI shows them in full, on weekends and when paging, instead of a five-day slice that
    // goes blank outside Monday-Friday.
    let (from, to) = fetch_window(now)?;
    let snapshot = cache.load_scheduled_snapshot(from, to, now.date())?;
    let changes = cache
        .recent_events(RECENT_EVENTS)?
        .into_iter()
        .map(
            |ChangeLogEntry {
                 id,
                 detected_at,
                 event,
                 seen,
             }| ChangeRecord {
                id,
                detected_at,
                event,
                seen,
            },
        )
        .collect();
    let mut assignments = cache.load_assignments()?;
    let mut homework = cache.load_homeworks()?;
    links.fill(
        assignments
            .iter_mut()
            .flat_map(|assignment| &mut assignment.attachments)
            .chain(homework.iter_mut().flat_map(|item| &mut item.attachments)),
    );
    Ok(SnapshotData {
        snapshot,
        changes,
        last_sync: cache.last_successful_sync()?,
        assignments,
        homework,
        absence: cache.load_absence()?,
        grades: cache.load_grades()?,
    })
}

/// The longest window a navigation request may ask for. The UI asks for one week; the cap only
/// keeps a malformed request from fetching years.
const MAX_WINDOW_DAYS: i32 = 62;

/// The window itself when it is a sane inclusive range.
fn checked_window(from: Date, to: Date) -> Option<(Date, Date)> {
    let span = to.since(from).ok()?.get_days();
    (0..MAX_WINDOW_DAYS).contains(&span).then_some((from, to))
}

fn empty_snapshot_data() -> Result<SnapshotData, CoreError> {
    let (from, to) = fetch_window(local_now()?)?;
    Ok(SnapshotData {
        snapshot: ScheduleSnapshot {
            from,
            to,
            lessons: Vec::new(),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        },
        changes: Vec::new(),
        last_sync: None,
        assignments: Vec::new(),
        homework: Vec::new(),
        absence: None,
        grades: Vec::new(),
    })
}

pub(crate) fn local_now() -> Result<DateTime, CoreError> {
    let zone = TimeZone::get("Europe/Copenhagen")?;
    Ok(ZonedDateTime::now().with_time_zone(zone).datetime())
}

/// Offline source backed by the existing demo-week builders. It is stateful only so opt-in demo
/// mutations persist between polls and therefore exercise the real diff/cache/notification path.
pub struct DemoSource {
    changes_enabled: bool,
    inner: Mutex<DemoState>,
}

#[derive(Default)]
struct DemoState {
    /// The Monday the current demo week was built for.
    built_for: Option<Date>,
    snapshot: Option<ScheduleSnapshot>,
    calls: u64,
    mutations: u64,
}

impl DemoSource {
    pub fn new(changes_enabled: bool) -> Self {
        Self {
            changes_enabled,
            inner: Mutex::new(DemoState::default()),
        }
    }

    fn next_snapshot(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
        let now = local_now().map_err(|_| SourceError::Other)?;
        // The demo week always sits in the future (see `demo::monday_for`), so demo mutations
        // have lessons to act on at any wall-clock time and the tests never depend on when they
        // run.
        let monday = demo::monday_for(now);
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        if inner.built_for != Some(monday) {
            let mut week = monday;
            let mut built = demo::build(week, now).snapshot;
            if self.changes_enabled {
                // Cancel, move, shift and add each need a lesson that has not ended yet, and only
                // those changes notify. Late in the demo week itself (say, Friday afternoon) too
                // few remain, so the changing demo moves to the following week instead of making
                // the tests depend on the wall clock.
                let future = built
                    .lessons
                    .iter()
                    .filter(|lesson| {
                        lesson.status != LessonStatus::Cancelled && lesson.time.end > now
                    })
                    .count();
                if future < 2 {
                    week = timeline::add_days(week, 7);
                    built = demo::build(week, now).snapshot;
                }
            }
            inner.snapshot = Some(built);
            inner.built_for = Some(monday);
            inner.calls = 0;
            inner.mutations = 0;
        }
        inner.calls = inner.calls.wrapping_add(1);
        if self.changes_enabled && inner.calls >= 3 && inner.calls % 2 == 1 {
            let mutation = inner.mutations;
            if let Some(snapshot) = inner.snapshot.as_mut() {
                mutate(snapshot, now, mutation);
            }
            inner.mutations = inner.mutations.wrapping_add(1);
        }
        let mut snapshot = inner.snapshot.clone().ok_or(SourceError::Other)?;
        // The requested window is returned; the demo week may sit anywhere inside it.
        snapshot.from = from;
        snapshot.to = to;
        Ok(snapshot)
    }
}

impl ScheduleSource for DemoSource {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        let result = self.next_snapshot(from, to);
        async move { result }
    }
}

/// Cancel, move, shift, then add; subsequent cycles repeat with another added lesson id.
fn mutate(snapshot: &mut ScheduleSnapshot, now: DateTime, mutation: u64) {
    match mutation % 4 {
        0 => {
            if let Some(index) = target_index(snapshot, now, 0) {
                snapshot.lessons[index].status = LessonStatus::Cancelled;
            }
        }
        1 => {
            if let Some(index) = target_index(snapshot, now, 1) {
                snapshot.lessons[index].rooms = vec!["DEMO-42".to_owned()];
            }
        }
        2 => {
            if let Some(index) = target_index(snapshot, now, 2) {
                let lesson = &mut snapshot.lessons[index];
                let start = lesson.time.start;
                let end = lesson.time.end;
                lesson.time.start = start.checked_add(Span::new().minutes(15)).unwrap_or(start);
                lesson.time.end = end.checked_add(Span::new().minutes(15)).unwrap_or(end);
            }
        }
        _ => {
            if let Some(index) = target_index(snapshot, now, mutation as usize) {
                let mut lesson = snapshot.lessons[index].clone();
                lesson.id = LessonId(format!("demo-extra-{mutation}"));
                lesson.subject = "Demo workshop".to_owned();
                lesson.rooms = vec!["DEMO".to_owned()];
                lesson.status = LessonStatus::Normal;
                snapshot.lessons.push(lesson);
            }
        }
    }
    snapshot
        .lessons
        .sort_by(|a, b| a.time.start.cmp(&b.time.start).then(a.id.cmp(&b.id)));
}

fn target_index(snapshot: &ScheduleSnapshot, now: DateTime, skip: usize) -> Option<usize> {
    let candidates: Vec<usize> = snapshot
        .lessons
        .iter()
        .enumerate()
        .filter(|(_, lesson)| lesson.status != LessonStatus::Cancelled && lesson.time.end > now)
        .map(|(index, _)| index)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.get(skip % candidates.len()).copied()
}

/// Construct the demo worker. The environment check happens once in main.
pub fn demo(
    cache: Cache,
    settings: Settings,
    settings_path: PathBuf,
    demo_changes: bool,
) -> Result<(PendingBackend<AppSource>, BackendConnection, SnapshotData), BackendError> {
    PendingBackend::new(
        AppSource::Demo(DemoSource::new(demo_changes)),
        cache,
        settings,
        Some(settings_path),
        TokenStore::system(),
        demo_changes.then_some(DEMO_INTERVAL),
    )
    .map_err(BackendError::from)
}

/// Construct the real worker without performing network I/O. The first poll refreshes a stored
/// session silently; a missing or expired refresh token starts in the matching login state.
pub fn real(
    cache: Cache,
    settings: Settings,
    settings_path: PathBuf,
    cache_path: PathBuf,
    signed_out_marker: PathBuf,
) -> Result<(PendingBackend<AppSource>, BackendConnection, SnapshotData), BackendError> {
    let settings = settings::shared(settings);
    let token_store = TokenStore::system();
    let microsoft_sign_out_marker = signed_out_marker.with_file_name("microsoft-signed-out");
    let (control, startup_session) = RealControl::new(
        RealEndpoints::production()?,
        settings.clone(),
        Some(settings_path.clone()),
        token_store.clone(),
        Some(cache_path),
        Some(signed_out_marker),
    )?;
    let microsoft = match (
        crate::microsoft::MicrosoftEndpoints::production(),
        TokenStore::microsoft(),
    ) {
        (Ok(endpoints), microsoft_store) => {
            match crate::microsoft::MicrosoftControl::new(
                endpoints,
                settings.clone(),
                microsoft_store,
                Some(microsoft_sign_out_marker),
            ) {
                Ok(microsoft) => Some(microsoft),
                Err(error) => {
                    tracing::warn!(
                        category = error.diagnostic(),
                        "microsoft controller unavailable; assignments/homework stay empty"
                    );
                    None
                }
            }
        }
        (Err(error), _) => {
            tracing::warn!(
                category = error.diagnostic(),
                "microsoft endpoints unavailable; assignments/homework stay empty"
            );
            None
        }
    };
    PendingBackend::assemble(
        AppSource::Real(Box::new(RealSource::with_microsoft(
            control.clone(),
            microsoft.clone(),
        ))),
        cache,
        settings,
        Some(settings_path),
        token_store,
        None,
        Some((control, startup_session)),
        microsoft,
    )
    .map_err(BackendError::from)
}

pub fn demo_requested() -> bool {
    demo_changes_requested() || std::env::var(DEMO_ENV).is_ok_and(|value| value == "1")
}

pub fn demo_changes_requested() -> bool {
    std::env::var(DEMO_CHANGES_ENV).is_ok_and(|value| value == "1")
}

pub fn prepare_cache_directory(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    // Windows: `%LOCALAPPDATA%` already has a per-user ACL, which the app inherits.
    Ok(())
}

pub fn cache_file_existed(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::keyring::SessionToken;
    use studica_core::diff;
    use studica_core::model::{
        AssignmentId, AssignmentStatus, GradeKind, HomeworkId, Lesson, StatisticsUpdate, TimeRange,
    };

    fn window() -> (Date, Date) {
        fetch_window(local_now().unwrap()).unwrap()
    }

    async fn fetch(source: &DemoSource) -> ScheduleSnapshot {
        let (from, to) = window();
        source.fetch(from, to).await.unwrap()
    }

    #[test]
    fn read_snapshot_covers_the_whole_fetch_window() {
        let cache = Cache::open_in_memory().unwrap();
        let (from, to) = window();
        let next_week_day = from.checked_add(Span::new().days(7)).unwrap();
        let lesson = Lesson {
            id: LessonId("next-week-1".to_owned()),
            subject: "Matematik A".to_owned(),
            time: TimeRange::new(next_week_day.at(8, 15, 0, 0), next_week_day.at(9, 45, 0, 0)),
            rooms: vec!["214".to_owned()],
            teachers: vec!["ABC".to_owned()],
            status: LessonStatus::Normal,
            note: None,
            has_homework: false,
        };
        cache
            .save_snapshot(&ScheduleSnapshot {
                from,
                to,
                lessons: vec![lesson.clone()],
                calendar_events: Vec::new(),
                exams: Vec::new(),
            })
            .unwrap();
        let data =
            read_snapshot(&cache, &AttachmentLinks::default(), local_now().unwrap()).unwrap();
        assert_eq!(data.snapshot.from, from);
        assert_eq!(
            data.snapshot.to, to,
            "the whole fetch window is loaded, so weekends and next week are not blank"
        );
        assert_eq!(data.snapshot.lessons, vec![lesson]);
    }

    /// A source that records every requested window and answers each with one lesson on its
    /// first day, unless told to fail or to hang for one particular window.
    #[derive(Clone, Default)]
    struct WindowSource {
        windows: Arc<Mutex<Vec<(Date, Date)>>>,
        fail: Arc<Mutex<Option<SourceError>>>,
        hang_on: Arc<Mutex<Option<Date>>>,
    }

    impl WindowSource {
        fn requested(&self) -> Vec<(Date, Date)> {
            self.windows.lock().unwrap().clone()
        }
    }

    #[test]
    fn sync_once_on_the_demo_backend_stops_when_signed_out_and_keeps_notifications_when_active() {
        let (from, to) = window();
        let baseline = ScheduleSnapshot {
            from,
            to,
            lessons: Vec::new(),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        };
        for session in [Session::SignedOut, Session::Active] {
            let cache = Cache::open_in_memory().unwrap();
            cache.save_snapshot(&baseline).unwrap();
            let (mut pending, connection, _) = PendingBackend::new(
                DemoSource::new(false),
                cache,
                Settings::default(),
                None,
                TokenStore::in_memory(),
                None,
            )
            .unwrap();
            pending.startup_session = session;
            let outcome = pending.sync_once(connection).unwrap();
            let signed_out = session == Session::SignedOut;
            assert_eq!(outcome.inactive, signed_out);
            assert_eq!(outcome.should_stop_job(), signed_out);
            assert!(!outcome.session_expired);
            assert_eq!(outcome.notifications.is_empty(), signed_out);
        }
    }

    #[test]
    fn sync_once_stops_when_an_active_session_expires() {
        let source = WindowSource::default();
        *source.fail.lock().unwrap() = Some(SourceError::Unauthorized);
        let (pending, connection, _) = PendingBackend::new(
            source,
            Cache::open_in_memory().unwrap(),
            Settings::default(),
            None,
            TokenStore::in_memory(),
            None,
        )
        .unwrap();
        let outcome = pending.sync_once(connection).unwrap();
        assert!(outcome.session_expired);
        assert!(!outcome.inactive);
        assert!(outcome.should_stop_job());
        assert!(outcome.notifications.is_empty());
    }

    impl ScheduleSource for WindowSource {
        async fn fetch(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
            self.windows.lock().unwrap().push((from, to));
            if *self.hang_on.lock().unwrap() == Some(from) {
                std::future::pending::<()>().await;
            }
            if let Some(error) = *self.fail.lock().unwrap() {
                return Err(error);
            }
            Ok(ScheduleSnapshot {
                from,
                to,
                lessons: vec![Lesson {
                    id: LessonId(format!("window-{from}")),
                    subject: "Matematik A".to_owned(),
                    time: TimeRange::new(from.at(8, 15, 0, 0), from.at(9, 45, 0, 0)),
                    rooms: vec!["214".to_owned()],
                    teachers: vec!["ABC".to_owned()],
                    status: LessonStatus::Normal,
                    note: None,
                    has_homework: false,
                }],
                calendar_events: Vec::new(),
                exams: Vec::new(),
            })
        }
    }

    /// A Monday-to-Sunday week `weeks` away from the scheduled window's first Monday.
    fn week_offset(weeks: i32) -> (Date, Date) {
        let (from, _) = window();
        let monday = from.checked_add(Span::new().days(7 * weeks)).unwrap();
        (monday, monday.checked_add(Span::new().days(6)).unwrap())
    }

    async fn next_window(receiver: &mut mpsc::Receiver<BackendEvent>) -> WindowData {
        match next_matching(receiver, |event| matches!(event, BackendEvent::Window(_))).await {
            BackendEvent::Window(data) => data,
            _ => unreachable!(),
        }
    }

    fn window_worker(source: WindowSource) -> (BackendWorker<WindowSource>, BackendConnection) {
        let (pending, connection, _initial) = PendingBackend::new(
            source,
            Cache::open_in_memory().unwrap(),
            Settings::default(),
            None,
            TokenStore::in_memory(),
            None,
        )
        .unwrap();
        let mut worker = pending.worker;
        worker.periodic = false;
        (worker, connection)
    }

    #[tokio::test(start_paused = true)]
    async fn a_window_is_published_from_the_cache_first_and_fetched_once() {
        let source = WindowSource::default();
        let (worker, mut connection) = window_worker(source.clone());
        let (from, to) = week_offset(-3);
        let driver = async move {
            next_snapshot(&mut connection.events).await;

            connection.send(BackendCommand::LoadWindow { from, to });
            let cached = next_window(&mut connection.events).await;
            assert_eq!(cached.state, WindowState::Loading);
            assert_eq!((cached.snapshot.from, cached.snapshot.to), (from, to));
            assert!(
                cached.snapshot.lessons.is_empty(),
                "nothing cached for it yet"
            );
            let fetched = next_window(&mut connection.events).await;
            assert_eq!(fetched.state, WindowState::Ready);
            assert_eq!(fetched.snapshot.lessons.len(), 1);

            connection.send(BackendCommand::LoadWindow { from, to });
            let again = next_window(&mut connection.events).await;
            assert_eq!(
                again.state,
                WindowState::Ready,
                "a cache hit is complete at once"
            );
            assert_eq!(again.snapshot.lessons, fetched.snapshot.lessons);
            connection.send(BackendCommand::Shutdown);
            connection
        };
        let connection = tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(worker.run(Arc::new(|| {})), driver).1
        })
        .await
        .unwrap();
        let (poll_from, poll_to) = window();
        assert_eq!(
            source.requested(),
            vec![(poll_from, poll_to), (from, to)],
            "the second visit never reached the source"
        );
        drop(connection);
    }

    #[tokio::test(start_paused = true)]
    async fn an_export_writes_the_cached_schedule_and_reports_empty_and_failed_cases() {
        let source = WindowSource::default();
        let (worker, mut connection) = window_worker(source.clone());
        let (from, to) = week_offset(-3);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("schedule.ics");
        let blocked = directory.path().join("missing").join("schedule.ics");
        let (empty_from, _) = week_offset(40);
        let export_path = path.clone();
        let driver = async move {
            next_snapshot(&mut connection.events).await;
            connection.send(BackendCommand::LoadWindow { from, to });
            next_window(&mut connection.events).await;
            next_window(&mut connection.events).await;

            let result = |event| match event {
                BackendEvent::CalendarExported(result) => result,
                _ => unreachable!(),
            };
            connection.send(BackendCommand::ExportCalendar {
                kind: CalendarKind::Schedule,
                path: export_path,
                from,
            });
            let saved = next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::CalendarExported(_))
            })
            .await;
            assert!(matches!(result(saved), Ok(count) if count >= 1));

            // The same window has lessons but no work. A deadline export must never
            // substitute the schedule, even if a schedule export just succeeded.
            connection.send(BackendCommand::ExportCalendar {
                kind: CalendarKind::Deadlines,
                path: directory.path().join("deadlines.ics"),
                from,
            });
            let deadlines = next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::CalendarExported(_))
            })
            .await;
            assert_eq!(result(deadlines), Err(CalendarExportError::Empty));

            connection.send(BackendCommand::ExportCalendar {
                kind: CalendarKind::Schedule,
                path: blocked,
                from,
            });
            let failed = next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::CalendarExported(_))
            })
            .await;
            assert_eq!(result(failed), Err(CalendarExportError::Failed));

            connection.send(BackendCommand::ExportCalendar {
                kind: CalendarKind::Schedule,
                path: directory.path().join("empty.ics"),
                from: empty_from,
            });
            let empty = next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::CalendarExported(_))
            })
            .await;
            assert_eq!(result(empty), Err(CalendarExportError::Empty));
            assert!(!directory.path().join("empty.ics").exists());
            connection.send(BackendCommand::Shutdown);
            (connection, directory)
        };
        let (connection, _directory) = tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(worker.run(Arc::new(|| {})), driver).1
        })
        .await
        .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(text.contains("BEGIN:VEVENT\r\n"));
        drop(connection);
    }

    #[test]
    fn the_export_command_never_prints_its_path() {
        let command = BackendCommand::ExportCalendar {
            kind: CalendarKind::Schedule,
            path: PathBuf::from("/home/someone/secret-name.ics"),
            from: jiff::civil::date(2026, 12, 7),
        };
        assert!(!format!("{command:?}").contains("secret"));
    }

    #[tokio::test(start_paused = true)]
    async fn browsing_raises_no_notifications_and_leaves_the_scheduled_snapshot_alone() {
        let source = WindowSource::default();
        let (worker, mut connection) = window_worker(source.clone());
        let driver = async move {
            let first = next_snapshot(&mut connection.events).await;
            for weeks in [-6, -1, 3, 9] {
                let (from, to) = week_offset(weeks);
                connection.send(BackendCommand::LoadWindow { from, to });
                assert_eq!(
                    next_window(&mut connection.events).await.state,
                    WindowState::Loading
                );
                assert_eq!(
                    next_window(&mut connection.events).await.state,
                    WindowState::Ready
                );
            }
            connection.send(BackendCommand::SyncNow);
            let after = next_snapshot(&mut connection.events).await;
            assert_eq!(
                (after.snapshot.from, after.snapshot.to),
                (first.snapshot.from, first.snapshot.to),
                "the scheduled snapshot still describes the scheduled window"
            );
            assert!(after.changes.is_empty(), "browsed weeks are not changes");
            connection.send(BackendCommand::Shutdown);
            while let Ok(event) = connection.events.try_recv() {
                assert!(
                    !matches!(event, BackendEvent::Notifications(_)),
                    "no toast for browsed weeks"
                );
            }
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_newer_window_request_drops_the_fetch_in_flight_and_stashed_commands_still_run() {
        let source = WindowSource::default();
        let (slow_from, slow_to) = week_offset(-5);
        let (next_from, next_to) = week_offset(-2);
        *source.hang_on.lock().unwrap() = Some(slow_from);
        let (worker, mut connection) = window_worker(source.clone());
        let driver = async move {
            next_snapshot(&mut connection.events).await;
            connection.send(BackendCommand::LoadWindow {
                from: slow_from,
                to: slow_to,
            });
            assert_eq!(
                next_window(&mut connection.events).await.state,
                WindowState::Loading
            );
            // The first fetch never answers. A sync request and then a newer window follow.
            connection.send(BackendCommand::SyncNow);
            connection.send(BackendCommand::LoadWindow {
                from: next_from,
                to: next_to,
            });
            // The stashed sync runs first, then the newer window is served.
            let mut saw_snapshot = false;
            let mut windows = Vec::new();
            while windows.len() < 2 {
                let event = tokio::time::timeout(Duration::from_secs(1), connection.events.recv())
                    .await
                    .unwrap()
                    .unwrap();
                match event {
                    BackendEvent::Snapshot(_) => saw_snapshot = true,
                    BackendEvent::Window(data) => windows.push(data),
                    _ => {}
                }
            }
            assert!(
                saw_snapshot,
                "the command that arrived mid-fetch was not lost"
            );
            assert_eq!(
                (windows[0].snapshot.from, windows[0].snapshot.to),
                (next_from, next_to)
            );
            assert_eq!(windows[0].state, WindowState::Loading);
            assert_eq!(windows[1].state, WindowState::Ready);
            connection.send(BackendCommand::Shutdown);
            while let Ok(event) = connection.events.try_recv() {
                if let BackendEvent::Window(data) = event {
                    assert_ne!(
                        data.snapshot.from, slow_from,
                        "the dropped window is never answered"
                    );
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn an_unauthorized_window_fetch_expires_the_session_once_and_keeps_the_cache() {
        let source = WindowSource::default();
        let (worker, mut connection) = window_worker(source.clone());
        let (cached_from, cached_to) = week_offset(-2);
        let (from, to) = week_offset(-4);
        let driver = async move {
            next_snapshot(&mut connection.events).await;
            connection.send(BackendCommand::LoadWindow {
                from: cached_from,
                to: cached_to,
            });
            next_window(&mut connection.events).await;
            let stored = next_window(&mut connection.events).await;
            assert_eq!(stored.state, WindowState::Ready);

            *source.fail.lock().unwrap() = Some(SourceError::Unauthorized);
            connection.send(BackendCommand::LoadWindow { from, to });
            assert_eq!(
                next_window(&mut connection.events).await.state,
                WindowState::Loading
            );
            next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::SessionExpired)
            })
            .await;
            let unavailable = next_window(&mut connection.events).await;
            assert_eq!(unavailable.state, WindowState::Unavailable);

            // Paused: no further request, but what is cached is still served.
            let calls = source.requested().len();
            connection.send(BackendCommand::LoadWindow {
                from: cached_from,
                to: cached_to,
            });
            let again = next_window(&mut connection.events).await;
            assert_eq!(again.state, WindowState::Ready);
            assert_eq!(again.snapshot.lessons, stored.snapshot.lessons);
            connection.send(BackendCommand::LoadWindow { from, to });
            assert_eq!(
                next_window(&mut connection.events).await.state,
                WindowState::Unavailable
            );
            assert_eq!(source.requested().len(), calls);
            connection.send(BackendCommand::Shutdown);
            while let Ok(event) = connection.events.try_recv() {
                assert!(
                    !matches!(event, BackendEvent::SessionExpired),
                    "the expiry is signalled once"
                );
            }
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_window_fetch_is_unavailable_and_retried_on_the_next_visit() {
        let source = WindowSource::default();
        let (worker, mut connection) = window_worker(source.clone());
        let (from, to) = week_offset(4);
        let driver = async move {
            next_snapshot(&mut connection.events).await;
            *source.fail.lock().unwrap() = Some(SourceError::Transient);
            connection.send(BackendCommand::LoadWindow { from, to });
            next_window(&mut connection.events).await;
            let failed = next_window(&mut connection.events).await;
            assert_eq!(failed.state, WindowState::Unavailable);
            assert!(failed.snapshot.lessons.is_empty());

            *source.fail.lock().unwrap() = None;
            connection.send(BackendCommand::LoadWindow { from, to });
            assert_eq!(
                next_window(&mut connection.events).await.state,
                WindowState::Loading
            );
            let retried = next_window(&mut connection.events).await;
            assert_eq!(retried.state, WindowState::Ready);
            assert_eq!(retried.snapshot.lessons.len(), 1);
            connection.send(BackendCommand::Shutdown);
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
    }

    #[test]
    fn window_requests_are_limited_to_sane_ranges() {
        let (from, to) = window();
        assert_eq!(checked_window(from, to), Some((from, to)));
        assert_eq!(checked_window(from, from), Some((from, from)));
        assert_eq!(checked_window(to, from), None, "reversed");
        let far = from.checked_add(Span::new().days(400)).unwrap();
        assert_eq!(checked_window(from, far), None, "years of schedule");
    }

    #[test]
    fn stale_login_cancels_do_not_block_new_cancellations() {
        let (sender, mut receiver) = mpsc::channel(8);
        for attempt in 1..=8 {
            assert!(sender.try_send(attempt).is_ok());
        }
        assert!(
            sender.try_send(9).is_err(),
            "a saturated channel is the failure this guards against"
        );
        drain_stale_cancels(&mut receiver);
        assert!(
            sender.try_send(9).is_ok(),
            "a drained channel delivers real cancellations again"
        );
    }

    #[test]
    fn login_command_debug_redacts_username_and_school_code() {
        let login = BackendCommand::StartLogin {
            attempt: 3,
            username: "sensitive-test-username".to_owned(),
        };
        let school = BackendCommand::SelectSchool {
            attempt: 3,
            code: "sensitive-test-school".to_owned(),
        };
        let rendered = format!("{login:?} {school:?}");
        assert!(!rendered.contains("sensitive-test-username"));
        assert!(!rendered.contains("sensitive-test-school"));
        assert!(rendered.contains("redacted"));
    }

    #[tokio::test]
    async fn demo_source_cycles_through_cancel_room_time_and_add() {
        let source = DemoSource::new(true);
        let mut previous = fetch(&source).await;
        assert_eq!(fetch(&source).await, previous, "second poll is stable");
        for (call, expected) in [(3, 0), (5, 1), (7, 2), (9, 3)] {
            let next = fetch(&source).await;
            let events = diff(&previous, &next);
            let found = events.iter().any(|event| {
                matches!(
                    (expected, event),
                    (0, ScheduleEvent::LessonCancelled { .. })
                        | (1, ScheduleEvent::RoomChanged { .. })
                        | (2, ScheduleEvent::TimeShifted { .. })
                        | (3, ScheduleEvent::LessonAdded { .. })
                )
            });
            assert!(found, "mutation {expected} missing from {events:?}");
            previous = next;
            // Fetch the unchanged poll before the next mutation.
            if call < 9 {
                assert_eq!(fetch(&source).await, previous);
            }
        }
    }

    async fn next_matching(
        receiver: &mut mpsc::Receiver<BackendEvent>,
        predicate: impl Fn(&BackendEvent) -> bool,
    ) -> BackendEvent {
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let event = receiver.recv().await.unwrap();
                if predicate(&event) {
                    return event;
                }
            }
        })
        .await
        .unwrap()
    }

    async fn next_snapshot(receiver: &mut mpsc::Receiver<BackendEvent>) -> SnapshotData {
        let event =
            next_matching(receiver, |event| matches!(event, BackendEvent::Snapshot(_))).await;
        match event {
            BackendEvent::Snapshot(data) => data,
            _ => unreachable!(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn worker_plumbs_commands_events_changes_seen_flags_and_signout() {
        let token_store = TokenStore::in_memory();
        token_store
            .save(&SessionToken::new("backend-test-secret"))
            .unwrap();
        let (pending, mut connection, _initial) = PendingBackend::new(
            DemoSource::new(true),
            Cache::open_in_memory().unwrap(),
            Settings::default(),
            None,
            token_store.clone(),
            None,
        )
        .unwrap();
        let mut worker = pending.worker;
        worker.periodic = false;
        let driver = async move {
            let first = next_snapshot(&mut connection.events).await;
            assert!(
                first.changes.is_empty(),
                "baseline additions are not logged as changes"
            );
            assert!(first.unseen_high_priority_ids().is_empty());
            assert!(first.last_sync.is_some());
            assert!(
                connection.events.try_recv().is_err(),
                "baseline emitted no notifications"
            );

            connection.send(BackendCommand::SyncNow);
            let second = next_snapshot(&mut connection.events).await;
            assert_eq!(second.changes, first.changes);

            connection.send(BackendCommand::SyncNow);
            let third = next_snapshot(&mut connection.events).await;
            let unseen = third.unseen_high_priority_ids();
            assert!(!unseen.is_empty());
            next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::Notifications(_))
            })
            .await;

            connection.send(BackendCommand::MarkSeen(unseen.clone()));
            connection.send(BackendCommand::SyncNow);
            let fourth = next_snapshot(&mut connection.events).await;
            assert!(
                fourth
                    .changes
                    .iter()
                    .filter(|entry| unseen.contains(&entry.id))
                    .all(|entry| entry.seen)
            );

            connection.send(BackendCommand::SetNotificationsPaused(true));
            let applied = next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::SettingsApplied(_))
            })
            .await;
            assert!(matches!(
                applied,
                BackendEvent::SettingsApplied(Settings {
                    notifications_paused: true,
                    ..
                })
            ));

            connection.send(BackendCommand::SignOut);
            let cleared = next_snapshot(&mut connection.events).await;
            assert!(cleared.snapshot.lessons.is_empty());
            assert!(cleared.changes.is_empty());
            assert_eq!(cleared.last_sync, None);
            next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::SignedOut)
            })
            .await;
            assert!(token_store.load().unwrap().is_none());
            connection.send(BackendCommand::Resume);
            let restarted = next_snapshot(&mut connection.events).await;
            assert!(
                restarted.changes.is_empty(),
                "the purged cache starts a fresh baseline without bogus changes"
            );
            connection.send(BackendCommand::Shutdown);
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
    }

    /// A connected account's view of one window: a lesson, linked homework, an assignment and
    /// statistics — everything a Microsoft disconnect has to clear.
    struct ConnectedTeams;

    impl ScheduleSource for ConnectedTeams {
        async fn fetch(&self, from: Date, to: Date) -> Result<ScheduleSnapshot, SourceError> {
            Ok(ScheduleSnapshot {
                from,
                to,
                lessons: vec![Lesson {
                    id: LessonId("lesson-1".to_owned()),
                    subject: "Matematik A".to_owned(),
                    time: TimeRange::new(from.at(8, 15, 0, 0), from.at(9, 45, 0, 0)),
                    rooms: vec!["214".to_owned()],
                    teachers: vec!["ABC".to_owned()],
                    status: LessonStatus::Normal,
                    note: None,
                    has_homework: false,
                }],
                calendar_events: Vec::new(),
                exams: Vec::new(),
            })
        }

        async fn fetch_work(&self, from: Date, _to: Date) -> Result<WorkUpdate, SourceError> {
            Ok(WorkUpdate {
                assignments: vec![Assignment {
                    id: AssignmentId("a-1".to_owned()),
                    class_name: "Matematik A".to_owned(),
                    title: "Opgave 1".to_owned(),
                    due: from.at(12, 0, 0, 0),
                    status: AssignmentStatus::NotHandedIn,
                    grade: None,
                    attachments: Vec::new(),
                }],
                homework: vec![Homework {
                    id: HomeworkId("h-1".to_owned()),
                    class_name: "Matematik A".to_owned(),
                    text: "Læs kapitel 3".to_owned(),
                    completed: false,
                    lesson_id: Some(LessonId("lesson-1".to_owned())),
                    due: None,
                    attachments: Vec::new(),
                }],
                statistics: Some(StatisticsUpdate {
                    absence: AbsenceSummary {
                        overall_percent: Some(5.5),
                        overall_hours: None,
                        overall_registrations: 12,
                        overall_partial_registrations: 3,
                        per_subject: Vec::new(),
                    },
                    grades: vec![Grade {
                        class_name: "Matematik A".to_owned(),
                        subject: "Matematik".to_owned(),
                        grade_label: "12".to_owned(),
                        kind: GradeKind::Exam,
                        exam_type: Some("EKS".to_owned()),
                        given_at: Some(from.at(12, 0, 0, 0)),
                        comment: None,
                        level: None,
                    }],
                }),
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn microsoft_sign_out_clears_every_teams_artefact_and_publishes_an_empty_snapshot() {
        let (pending, mut connection, _initial) = PendingBackend::new(
            ConnectedTeams,
            Cache::open_in_memory().unwrap(),
            Settings::default(),
            None,
            TokenStore::in_memory(),
            None,
        )
        .unwrap();
        let mut worker = pending.worker;
        worker.periodic = false;
        let driver = async move {
            let connected = next_snapshot(&mut connection.events).await;
            assert!(!connected.assignments.is_empty());
            assert!(!connected.homework.is_empty());
            assert!(connected.absence.is_some());
            assert!(!connected.grades.is_empty());
            assert!(
                connected
                    .snapshot
                    .lessons
                    .iter()
                    .any(|lesson| lesson.has_homework),
                "the linked lesson carries the homework marker while connected"
            );

            connection.send(BackendCommand::MicrosoftSignOut);
            let cleared = next_snapshot(&mut connection.events).await;
            assert!(cleared.assignments.is_empty(), "assignments are gone");
            assert!(cleared.homework.is_empty(), "homework is gone");
            assert_eq!(cleared.absence, None, "the absence summary is gone");
            assert!(cleared.grades.is_empty(), "grades are gone");
            assert!(
                cleared
                    .snapshot
                    .lessons
                    .iter()
                    .all(|lesson| !lesson.has_homework),
                "no lesson keeps a homework marker after the disconnect"
            );
            connection.send(BackendCommand::Shutdown);
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
    }

    #[test]
    fn demo_and_real_modes_use_independent_cache_files() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let paths = AppPaths {
            cache_db: root.join("cache.db"),
            demo_cache_db: root.join("cache-demo.db"),
            settings_toml: root.join("settings.toml"),
            signed_out_marker: root.join("signed-out"),
        };
        assert_ne!(paths.cache_path(true), paths.cache_path(false));
        let (from, to) = window();
        let demo = Cache::open(paths.cache_path(true)).unwrap();
        demo.save_snapshot(&ScheduleSnapshot {
            from,
            to,
            lessons: Vec::new(),
            calendar_events: Vec::new(),
            exams: Vec::new(),
        })
        .unwrap();
        let real = Cache::open(paths.cache_path(false)).unwrap();
        assert!(demo.has_snapshot(from, to).unwrap());
        assert!(!real.has_snapshot(from, to).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn cache_directory_is_current_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let cache_dir = directory.path().join("data");
        prepare_cache_directory(&cache_dir).unwrap();
        assert_eq!(
            std::fs::metadata(cache_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_config_path_is_directly_under_roaming_lectica() {
        let paths = AppPaths::discover().unwrap();
        let base = directories::BaseDirs::new().unwrap();
        assert_eq!(
            paths.settings_toml,
            base.config_dir().join("lectica").join("settings.toml")
        );
        assert_eq!(paths.cache_db.file_name().unwrap(), "cache.db");
        assert_eq!(paths.demo_cache_db.file_name().unwrap(), "cache-demo.db");
    }
}
