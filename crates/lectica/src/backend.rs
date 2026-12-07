//! Background schedule runtime: one OS thread, one Tokio runtime, one SQLite connection.
//!
//! The worker owns the source, poller and cache. The UI owns only command/event channel endpoints;
//! every event wakes Rune and is applied later by `app::poll` on the UI thread.

use crate::demo;
use crate::platform::autostart;
use crate::platform::keyring::TokenStore;
use crate::settings::{self, Settings};
use directories::ProjectDirs;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Span, ZonedDateTime};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studica_core::Notification;
use studica_core::cache::{Cache, ChangeLogEntry, CoreError};
use studica_core::model::{LessonId, LessonStatus, Priority, ScheduleEvent, ScheduleSnapshot};
use studica_core::poller::{
    PollMessage, PollOutcome, Poller, ScheduleSource, SourceError, base_interval, fetch_window,
    with_jitter,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

pub const DEMO_CHANGES_ENV: &str = "LECTICA_DEMO_CHANGES";
const RECENT_EVENTS: usize = 200;
const DEMO_INTERVAL: Duration = Duration::from_secs(5);

type Wake = Arc<dyn Fn() + Send + Sync + 'static>;

/// OS-local storage paths. Windows configuration is explicitly `%APPDATA%\lectica`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub cache_db: PathBuf,
    pub settings_toml: PathBuf,
}

impl AppPaths {
    pub fn discover() -> io::Result<Self> {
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
        Ok(Self {
            cache_db: project.data_local_dir().join("cache.db"),
            settings_toml: config_dir.join("settings.toml"),
        })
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotData {
    pub snapshot: ScheduleSnapshot,
    pub changes: Vec<ChangeRecord>,
    pub last_sync: Option<DateTime>,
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

#[derive(Debug, Clone)]
pub enum BackendCommand {
    SyncNow,
    Resume,
    SetNotificationsPaused(bool),
    SettingsChanged(Settings),
    MarkSeen(Vec<i64>),
    SignOut,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendEvent {
    SyncStarted,
    Snapshot(SnapshotData),
    Notifications(Vec<Notification>),
    SyncFailed {
        error: SourceError,
        retry_in: Duration,
    },
    SessionExpired,
    SignedOut,
    SettingsApplied(Settings),
    Error(String),
}

/// UI-side channel endpoints. The receiver is drained only by `app::poll`.
pub struct BackendConnection {
    commands: mpsc::Sender<BackendCommand>,
    events: mpsc::Receiver<BackendEvent>,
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

    pub fn try_event(&mut self) -> Result<BackendEvent, mpsc::error::TryRecvError> {
        self.events.try_recv()
    }
}

/// A configured worker that has already read the cache but has not started polling yet.
pub struct PendingBackend<S> {
    worker: BackendWorker<S>,
}

impl<S> PendingBackend<S>
where
    S: ScheduleSource + Send + 'static,
{
    /// Generic source seam: the real Studica adapter can replace DemoSource without UI changes.
    pub fn new(
        source: S,
        cache: Cache,
        settings: Settings,
        settings_path: Option<PathBuf>,
        token_store: TokenStore,
        interval_override: Option<Duration>,
    ) -> Result<(Self, BackendConnection, SnapshotData), CoreError> {
        let initial = read_snapshot(&cache, local_now()?)?;
        let baseline_pending = initial.last_sync.is_none() && initial.snapshot.lessons.is_empty();
        let (poller_messages, message_receiver) = mpsc::channel(64);
        let poller = Poller::new(source, cache, poller_messages);
        let (commands, command_receiver) = mpsc::channel(64);
        let (events, event_receiver) = mpsc::channel(64);
        let worker = BackendWorker {
            poller,
            message_receiver,
            command_receiver,
            event_sender: events,
            wake: None,
            settings,
            settings_path,
            token_store,
            interval_override,
            periodic: true,
            signed_out: false,
            baseline_pending,
        };
        Ok((
            Self { worker },
            BackendConnection {
                commands,
                events: event_receiver,
            },
            initial,
        ))
    }

    /// Start the single background thread. Dropping the returned JoinHandle detaches it; Quit is
    /// signalled through BackendCommand::Shutdown from Rune's on_quit hook.
    pub fn spawn(self, wake: impl Fn() + Send + Sync + 'static) -> io::Result<()> {
        let wake: Wake = Arc::new(wake);
        let worker = self.worker;
        let startup_events = worker.event_sender.clone();
        let startup_wake = wake.clone();
        std::thread::Builder::new()
            .name("lectica-backend".to_owned())
            .spawn(move || {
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

struct BackendWorker<S> {
    poller: Poller<S>,
    message_receiver: mpsc::Receiver<PollMessage>,
    command_receiver: mpsc::Receiver<BackendCommand>,
    event_sender: mpsc::Sender<BackendEvent>,
    wake: Option<Wake>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    token_store: TokenStore,
    interval_override: Option<Duration>,
    periodic: bool,
    signed_out: bool,
    baseline_pending: bool,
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
        let mut next_deadline = Some(Instant::now());
        loop {
            let reason = match next_deadline {
                Some(deadline) => {
                    tokio::select! {
                        () = tokio::time::sleep_until(deadline) => WakeReason::Timer,
                        command = self.command_receiver.recv() => WakeReason::Command(command),
                    }
                }
                None => WakeReason::Command(self.command_receiver.recv().await),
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
                    if self.signed_out {
                        tracing::debug!("manual sync ignored while signed out");
                        continue;
                    }
                    let delay = self.sync(true).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::Resume)) => {
                    self.signed_out = false;
                    self.poller.resume();
                    let delay = self.sync(true).await;
                    next_deadline = self.deadline(delay);
                }
                WakeReason::Command(Some(BackendCommand::SetNotificationsPaused(paused))) => {
                    self.settings.notifications_paused = paused;
                    self.save_settings().await;
                    self.emit(BackendEvent::SettingsApplied(self.settings.clone()))
                        .await;
                }
                WakeReason::Command(Some(BackendCommand::SettingsChanged(next))) => {
                    let autostart_changed = self.settings.start_with_os != next.start_with_os;
                    self.settings = next;
                    self.save_settings().await;
                    if autostart_changed {
                        match autostart::apply(self.settings.start_with_os) {
                            Ok(status) => tracing::info!(?status, "autostart preference applied"),
                            Err(error) => {
                                self.emit(BackendEvent::Error(format!(
                                    "autostart could not be updated: {error}"
                                )))
                                .await;
                            }
                        }
                    }
                    self.emit(BackendEvent::SettingsApplied(self.settings.clone()))
                        .await;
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
                    if let Err(error) = self.token_store.delete() {
                        self.emit(BackendEvent::Error(format!(
                            "stored session token could not be deleted: {error}"
                        )))
                        .await;
                    }
                    self.signed_out = true;
                    next_deadline = None;
                    self.emit(BackendEvent::SignedOut).await;
                    tracing::info!("signed out; schedule polling paused");
                }
            }
        }
    }

    fn deadline(&self, delay: Option<Duration>) -> Option<Instant> {
        if !self.periodic || self.signed_out {
            return None;
        }
        delay.map(|delay| Instant::now() + delay)
    }

    /// Poll once, publish fresh cache state, then forward the core's notifications/session events.
    async fn sync(&mut self, manual: bool) -> Option<Duration> {
        if manual {
            self.emit(BackendEvent::SyncStarted).await;
        }
        let now = match local_now() {
            Ok(now) => now,
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "local time could not be resolved: {error}"
                )))
                .await;
                return None;
            }
        };
        let outcome = match self.poller.sync(now).await {
            Ok(outcome) => outcome,
            Err(error) => {
                self.emit(BackendEvent::Error(format!(
                    "schedule sync could not be persisted: {error}"
                )))
                .await;
                return None;
            }
        };
        let delay = match &outcome {
            PollOutcome::Synced {
                events,
                notifications,
            } => {
                tracing::info!(events, notifications, manual, "schedule sync completed");
                match read_snapshot(self.poller.cache(), now) {
                    Ok(data) => self.publish_snapshot(data).await,
                    Err(error) => {
                        self.emit(BackendEvent::Error(format!(
                            "fresh schedule state could not be read: {error}"
                        )))
                        .await;
                    }
                }
                let mut rng = rand::rng();
                Some(with_jitter(base_interval(now), &mut rng))
            }
            PollOutcome::Backoff { retry_in, .. } => {
                let mut rng = rand::rng();
                Some(with_jitter(*retry_in, &mut rng))
            }
            PollOutcome::SessionExpired | PollOutcome::Paused => None,
        };
        let delay = self
            .interval_override
            .filter(|_| {
                matches!(
                    outcome,
                    PollOutcome::Synced { .. } | PollOutcome::Backoff { .. }
                )
            })
            .or(delay);
        let delay = self.forward_messages(delay).await;
        if matches!(outcome, PollOutcome::Synced { .. }) {
            self.baseline_pending = false;
        }
        delay
    }

    async fn publish_snapshot(&mut self, mut data: SnapshotData) {
        if self.baseline_pending {
            let ids: Vec<i64> = data.changes.iter().map(|entry| entry.id).collect();
            match self.poller.cache().mark_seen(&ids) {
                Ok(()) => {
                    for entry in &mut data.changes {
                        entry.seen = true;
                    }
                    tracing::info!(count = ids.len(), "initial schedule baseline marked seen");
                }
                Err(error) => {
                    self.emit(BackendEvent::Error(format!(
                        "initial schedule baseline could not be marked seen: {error}"
                    )))
                    .await;
                }
            }
        }
        self.emit(BackendEvent::Snapshot(data)).await;
    }

    async fn forward_messages(&mut self, delay: Option<Duration>) -> Option<Duration> {
        while let Ok(message) = self.message_receiver.try_recv() {
            match message {
                PollMessage::Notifications(notifications) => {
                    if self.baseline_pending {
                        tracing::info!(
                            count = notifications.len(),
                            "initial schedule notifications suppressed"
                        );
                    } else {
                        self.emit(BackendEvent::Notifications(notifications)).await;
                    }
                }
                PollMessage::SessionExpired => {
                    tracing::warn!("schedule source reported an expired session; polling paused");
                    self.emit(BackendEvent::SessionExpired).await;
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
        delay
    }

    async fn save_settings(&mut self) {
        let Some(path) = self.settings_path.as_deref() else {
            return;
        };
        match settings::save(path, &self.settings) {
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
        if self.event_sender.send(event).await.is_ok()
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }
}

fn read_snapshot(cache: &Cache, now: DateTime) -> Result<SnapshotData, CoreError> {
    let (from, _) = fetch_window(now)?;
    let to = from.checked_add(Span::new().days(4))?;
    let snapshot = cache.load_snapshot(from, to)?;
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
    Ok(SnapshotData {
        snapshot,
        changes,
        last_sync: cache.last_successful_sync()?,
    })
}

fn local_now() -> Result<DateTime, CoreError> {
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

    fn next_snapshot(&self, from: Date) -> Result<ScheduleSnapshot, SourceError> {
        let now = local_now().map_err(|_| SourceError::Other)?;
        let mut inner = match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        };
        let rebuild = inner
            .snapshot
            .as_ref()
            .is_none_or(|snapshot| snapshot.from != from);
        if rebuild {
            inner.snapshot = Some(demo::build(from, now).snapshot);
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
        inner.snapshot.clone().ok_or(SourceError::Other)
    }
}

impl ScheduleSource for DemoSource {
    fn fetch(
        &self,
        from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        let result = self.next_snapshot(from);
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

/// Construct the production demo worker. The environment check happens once in main.
pub fn demo(
    cache: Cache,
    settings: Settings,
    settings_path: PathBuf,
    demo_changes: bool,
) -> Result<(PendingBackend<DemoSource>, BackendConnection, SnapshotData), CoreError> {
    PendingBackend::new(
        DemoSource::new(demo_changes),
        cache,
        settings,
        Some(settings_path),
        TokenStore::system(),
        demo_changes.then_some(DEMO_INTERVAL),
    )
}

pub fn demo_changes_requested() -> bool {
    std::env::var(DEMO_CHANGES_ENV).is_ok_and(|value| value == "1")
}

pub fn cache_file_existed(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::keyring::SessionToken;
    use studica_core::diff;

    fn window() -> (Date, Date) {
        fetch_window(local_now().unwrap()).unwrap()
    }

    async fn fetch(source: &DemoSource) -> ScheduleSnapshot {
        let (from, to) = window();
        source.fetch(from, to).await.unwrap()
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
            assert!(!first.changes.is_empty(), "baseline additions are logged");
            assert!(
                first.unseen_high_priority_ids().is_empty(),
                "baseline additions are seen and do not alert"
            );
            assert!(first.last_sync.is_some());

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
            next_matching(&mut connection.events, |event| {
                matches!(event, BackendEvent::SignedOut)
            })
            .await;
            assert!(token_store.load().unwrap().is_none());
            connection.send(BackendCommand::Resume);
            next_snapshot(&mut connection.events).await;
            connection.send(BackendCommand::Shutdown);
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = tokio::join!(worker.run(Arc::new(|| {})), driver);
        })
        .await
        .unwrap();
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
    }
}
