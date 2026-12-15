//! Adaptive background polling over an injected schedule source.

use std::future::Future;
use std::time::Duration;

use jiff::ZonedDateTime;
use jiff::civil::{Date, DateTime, Weekday};
use jiff::tz::TimeZone;
use rand::{Rng, RngExt};
use thiserror::Error;
use tokio::sync::mpsc;

use crate::alerts::{self, Alert, AlertOptions, Plan};
use crate::cache::{Cache, CoreError};
use crate::diff::{compare_events, diff};
use crate::model::{AttachmentLinks, Homework, ScheduleSnapshot, WorkUpdate};
use crate::notify::{Notification, coalesce};

/// How much change history the weekly preview reads.
const WEEKLY_EVENT_LIMIT: usize = 2000;
/// Added to the exact alert moment when the poller schedules itself for it.
const ALERT_WAKE_SLACK: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);

/// Transport-independent failures a schedule source can report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SourceError {
    #[error("the Studica session is unauthorized")]
    Unauthorized,
    #[error("the Microsoft session is unauthorized")]
    MicrosoftUnauthorized,
    #[error("the Studica source is rate limited")]
    RateLimited,
    #[error("the Studica source is temporarily unavailable")]
    Transient,
    #[error("the Studica source failed")]
    Other,
}

/// A fetch abstraction implemented by the real API adapter later and by offline fakes in tests.
pub trait ScheduleSource {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send;

    /// Fetches assignments and homework for the same window. The default is "no work data"
    /// (demo and schedule-only fakes); the Teams adapter overrides it.
    fn fetch_work(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<WorkUpdate, SourceError>> + Send {
        let _ = (from, to);
        async { Ok(WorkUpdate::default()) }
    }
}

/// Commands accepted by [`Poller::run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollCommand {
    SyncNow,
    WokeFromSleep,
    /// Resume after authentication has been repaired and fetch immediately.
    Resume,
    Shutdown,
}

/// State changes emitted for the UI or operating-system notification adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollMessage {
    Notifications(Vec<Notification>),
    /// Deadline reminders, new-grade notices and the weekly preview (see [`crate::alerts`]);
    /// already recorded as announced, so each is delivered at most once.
    Alerts(Vec<Alert>),
    SessionExpired,
    /// The Microsoft (Teams) session expired: work syncing pauses until re-authentication,
    /// while schedule syncing continues. Emitted at most once per expiry.
    MicrosoftSessionExpired,
    SyncFailed {
        error: SourceError,
        retry_in: Duration,
    },
}

/// Why scheduled polling is stopped until [`Poller::resume`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    SessionExpired,
    SignedOut,
}

/// The result of one explicit polling step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    /// The first snapshot for a window was stored without generating changes or notifications.
    Baseline {
        next_delay: Duration,
    },
    Synced {
        events: usize,
        notifications: usize,
        next_delay: Duration,
    },
    Backoff {
        error: SourceError,
        retry_in: Duration,
        next_delay: Duration,
    },
    SessionExpired,
    Paused {
        reason: PauseReason,
    },
}

impl PollOutcome {
    /// The jittered delay before the next scheduled poll, or `None` while polling is paused.
    pub fn next_delay(&self) -> Option<Duration> {
        match self {
            Self::Baseline { next_delay }
            | Self::Synced { next_delay, .. }
            | Self::Backoff { next_delay, .. } => Some(*next_delay),
            Self::SessionExpired | Self::Paused { .. } => None,
        }
    }
}

/// The result of [`Poller::load_window`], the on-demand fetch behind schedule navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOutcome {
    /// Every day of the window was fetched before, so nothing was requested.
    Covered,
    /// The uncovered days were fetched and stored, without change events or notifications.
    Fetched,
    /// The source answered 401: polling is paused and the session-expired message is sent once.
    SessionExpired,
    /// Polling is paused, so nothing was requested.
    Paused { reason: PauseReason },
    /// The source failed; the cache is untouched and the backoff schedule is not involved.
    Failed { error: SourceError },
}

/// Return the unjittered polling cadence for Danish wall-clock time.
pub fn base_interval(now: DateTime) -> Duration {
    let hour = now.hour();
    if hour < 6 {
        return Duration::from_secs(60 * 60);
    }

    let weekday = now.weekday();
    if weekday == Weekday::Sunday && (18..23).contains(&hour) {
        return Duration::from_secs(10 * 60);
    }
    if matches!(
        weekday,
        Weekday::Monday
            | Weekday::Tuesday
            | Weekday::Wednesday
            | Weekday::Thursday
            | Weekday::Friday
    ) {
        if (7..16).contains(&hour) {
            return Duration::from_secs(5 * 60);
        }
        return Duration::from_secs(20 * 60);
    }

    Duration::from_secs(30 * 60)
}

/// Apply a uniformly selected whole-percent multiplier from 80% through 120%.
///
/// The calculation has millisecond resolution, which is ample for minute-scale polling intervals.
pub fn with_jitter<R: Rng + ?Sized>(base: Duration, rng: &mut R) -> Duration {
    let percent = rng.random_range(80_u32..=120_u32);
    let milliseconds = base.as_millis() * u128::from(percent) / 100;
    let milliseconds = u64::try_from(milliseconds).unwrap_or(u64::MAX);
    Duration::from_millis(milliseconds)
}

/// Return the inclusive window covering this calendar week and the following week.
pub fn fetch_window(now: DateTime) -> Result<(Date, Date), CoreError> {
    let days_since_monday = match now.weekday() {
        Weekday::Monday => 0,
        Weekday::Tuesday => 1,
        Weekday::Wednesday => 2,
        Weekday::Thursday => 3,
        Weekday::Friday => 4,
        Weekday::Saturday => 5,
        Weekday::Sunday => 6,
    };
    let mut from = now.date();
    for _ in 0..days_since_monday {
        from = from.yesterday()?;
    }
    let mut to = from;
    for _ in 0..13 {
        to = to.tomorrow()?;
    }
    Ok((from, to))
}

/// A sequential poller owning its source, cache and outbound message channel.
pub struct Poller<S> {
    source: S,
    cache: Cache,
    messages: mpsc::Sender<PollMessage>,
    paused: Option<PauseReason>,
    session_expired_emitted: bool,
    consecutive_failures: u32,
    /// Set when the Microsoft (Teams) session expired: work syncing pauses (schedule syncing
    /// continues) until `resume`.
    work_paused: bool,
    microsoft_expired_emitted: bool,
    alert_options: AlertOptions,
    /// Attachment addresses from the latest successful work sync (memory only).
    attachment_links: AttachmentLinks,
}

impl<S: ScheduleSource> Poller<S> {
    pub fn new(source: S, cache: Cache, messages: mpsc::Sender<PollMessage>) -> Self {
        Self {
            source,
            cache,
            messages,
            paused: None,
            session_expired_emitted: false,
            consecutive_failures: 0,
            work_paused: false,
            microsoft_expired_emitted: false,
            alert_options: AlertOptions::default(),
            attachment_links: AttachmentLinks::default(),
        }
    }

    /// Choose which extra notifications (deadlines, grades, weekly preview) are produced. A
    /// disabled grade notice still records grades as announced, so switching it on later never
    /// announces old ones.
    ///
    /// [`AlertOptions::paused`] is different: while notifications are paused nothing is planned
    /// *or* recorded, so unpausing delivers the alerts that are still relevant and drops the
    /// ones that passed meanwhile.
    pub fn set_alert_options(&mut self, options: AlertOptions) {
        self.alert_options = options;
    }

    /// Attachment addresses from the latest successful work sync, for
    /// [`AttachmentLinks::fill`] on attachments loaded from the cache.
    pub fn attachment_links(&self) -> &AttachmentLinks {
        &self.attachment_links
    }

    /// Drops the attachment addresses, for when the cached work data is cleared.
    pub fn forget_attachment_links(&mut self) {
        self.attachment_links = AttachmentLinks::default();
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some()
    }

    pub fn pause_reason(&self) -> Option<PauseReason> {
        self.paused
    }

    /// Stop fetching and scheduling until [`Self::resume`].
    pub fn pause(&mut self, reason: PauseReason) {
        self.paused = Some(reason);
        self.consecutive_failures = 0;
    }

    /// Clear the pause. A later 401 is a new expiration and may signal once again.
    pub fn resume(&mut self) {
        self.paused = None;
        self.session_expired_emitted = false;
        self.work_paused = false;
        self.microsoft_expired_emitted = false;
    }

    /// Re-enable work syncing after a fresh Microsoft sign-in, without touching the schedule
    /// pause state.
    pub fn resume_work(&mut self) {
        self.work_paused = false;
        self.microsoft_expired_emitted = false;
    }

    /// Whether work syncing (assignments/homework) is paused on an expired Microsoft session.
    pub fn is_work_paused(&self) -> bool {
        self.work_paused
    }

    /// Perform one fetch/diff/persist/notify step at the supplied Danish wall-clock time.
    ///
    /// Successful and retryable outcomes include their next adaptive, jittered delay. Supplying
    /// the random generator keeps scheduling deterministic in tests and in [`Poller::run`].
    pub async fn sync<R: Rng + ?Sized>(
        &mut self,
        now: DateTime,
        rng: &mut R,
    ) -> Result<PollOutcome, CoreError> {
        if let Some(reason) = self.paused {
            return Ok(PollOutcome::Paused { reason });
        }

        let (from, to) = fetch_window(now)?;
        let next = match self.source.fetch(from, to).await {
            Ok(snapshot) => snapshot,
            Err(SourceError::Unauthorized) => return Ok(self.expire_session().await),
            Err(error) => {
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                let retry_in = backoff(base_interval(now), self.consecutive_failures);
                let next_delay = self.bound_by_alerts(with_jitter(retry_in, rng), now);
                // Reminders come from the cache, so they are still due while the network is not.
                let due = self.due_alerts(now, false);
                Self::emit(
                    self.messages.clone(),
                    PollMessage::SyncFailed { error, retry_in },
                )
                .await;
                if !due.is_empty() {
                    Self::emit(self.messages.clone(), PollMessage::Alerts(due)).await;
                }
                return Ok(PollOutcome::Backoff {
                    error,
                    retry_in,
                    next_delay,
                });
            }
        };

        let work = self.sync_work(from, to).await;
        // Homework markers come from the fetched homework links, or — while work data is
        // unavailable — from the cached homework table (see `merge_homework_flags`).
        let next = match &work {
            Some(work) => merge_homework_flags(next, &work.homework),
            None => merge_homework_flags(next, &self.cache.load_homeworks()?),
        };
        // An unchanged fetch (the common case: most polls find the schedule as it was) holds the
        // same lessons the cache already has, so there is nothing to diff, notify or rewrite.
        let unchanged = self.cache.holds_snapshot(&next)?;
        let mut baseline = false;
        let mut events = Vec::new();
        // Only days a previous fetch already covered are diffed against `next`. The sliding
        // window rolls forward every Monday, and the freshly exposed week has never been
        // fetched: treating it as a known-empty snapshot would report every one of its lessons
        // as newly added. A fetched-but-empty week (a holiday) is covered, so make-up lessons
        // added to it later are still detected.
        if !unchanged {
            let covered = self.cache.covered_ranges(from, to)?;
            baseline = covered.is_empty();
            for (covered_from, covered_to) in &covered {
                let previous = self.cache.load_snapshot(*covered_from, *covered_to)?;
                events.extend(diff(&previous, &next));
            }
            events.sort_by(compare_events);
        }
        let notifications = if baseline || events.is_empty() {
            Vec::new()
        } else {
            coalesce(&events, now)
        };
        if !unchanged {
            self.cache.save_snapshot(&next)?;
        }
        if let Some(work) = &work {
            self.cache.save_work(work)?;
            self.attachment_links = AttachmentLinks::from_work(work);
        }
        self.cache.append_events(&events, now)?;
        self.cache.set_last_successful_sync(now)?;
        // Retention rides on the successful sync so the app gets bounded storage without any extra
        // scheduling: at most once per calendar day, and never as a reason to fail a sync.
        match self.cache.run_daily_maintenance(now) {
            Ok(Some(report)) => tracing::debug!(
                lessons = report.lessons,
                events = report.events,
                snapshot_windows = report.snapshot_windows,
                lookups = report.lookups,
                calendar_events = report.calendar_events,
                exams = report.exams,
                "cache retention removed rows outside its window"
            ),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "cache retention failed; it will retry on the next sync");
            }
        }
        self.consecutive_failures = 0;
        self.session_expired_emitted = false;
        let grades_fresh = work.as_ref().is_some_and(|work| work.statistics.is_some());
        let due_alerts = self.due_alerts(now, grades_fresh);
        let next_delay = self.bound_by_alerts(with_jitter(base_interval(now), rng), now);

        let outcome = if baseline {
            PollOutcome::Baseline { next_delay }
        } else {
            PollOutcome::Synced {
                events: events.len(),
                notifications: notifications.len(),
                next_delay,
            }
        };
        if !notifications.is_empty() {
            Self::emit(
                self.messages.clone(),
                PollMessage::Notifications(notifications),
            )
            .await;
        }
        if !due_alerts.is_empty() {
            Self::emit(self.messages.clone(), PollMessage::Alerts(due_alerts)).await;
        }
        Ok(outcome)
    }

    /// The extra alerts due at `now`, recorded as announced before they are returned. Failures
    /// are logged and skip the alerts; they never fail a sync.
    ///
    /// While the person has notifications paused nothing is planned and nothing is recorded: a
    /// reminder due now is not "already announced" when they turn notifications back on, and the
    /// planners themselves drop what has passed by then (a deadline that came and went, a weekly
    /// preview outside its Sunday-evening-to-Monday-morning window).
    fn due_alerts(&self, now: DateTime, grades_fresh: bool) -> Vec<Alert> {
        if self.alert_options.paused {
            return Vec::new();
        }
        match self.plan_alerts(now, grades_fresh) {
            Ok(alerts) => alerts,
            Err(error) => {
                tracing::warn!(%error, "alerts could not be evaluated; they retry on the next sync");
                Vec::new()
            }
        }
    }

    fn plan_alerts(&self, now: DateTime, grades_fresh: bool) -> Result<Vec<Alert>, CoreError> {
        let options = self.alert_options;
        let cache = &self.cache;
        let mut alerts = Vec::new();
        let assignments = cache.load_assignments()?;
        let homework = cache.load_homeworks()?;
        if options.deadlines {
            let announced = cache.load_announced(alerts::KIND_DEADLINE)?;
            let plan = alerts::plan_deadlines(&assignments, &homework, &announced, now);
            self.commit(alerts::KIND_DEADLINE, plan, now, &mut alerts)?;
        }
        if grades_fresh {
            let announced = cache.load_announced(alerts::KIND_GRADE)?;
            let seeded = cache.grades_seeded()?;
            let plan = alerts::plan_grades(
                &cache.load_grades()?,
                &announced,
                seeded,
                options.grades,
                now,
            );
            self.commit(alerts::KIND_GRADE, plan, now, &mut alerts)?;
            if !seeded {
                cache.set_grades_seeded(now)?;
            }
        }
        if options.weekly
            && let Some(week_start) = alerts::weekly_due(now)
        {
            let announced = cache.load_announced(alerts::KIND_WEEKLY)?;
            if !announced.contains(&week_start.to_string()) {
                let week_end = week_start.saturating_add(jiff::Span::new().days(6));
                let events: Vec<_> = cache
                    .recent_events(WEEKLY_EVENT_LIMIT)?
                    .into_iter()
                    .map(|entry| entry.event)
                    .collect();
                let preview = alerts::weekly_preview(
                    week_start,
                    &cache.load_snapshot(week_start, week_end)?.lessons,
                    &events,
                    &assignments,
                    &homework,
                    &cache.load_exams(week_start, week_end)?,
                );
                let plan = alerts::plan_weekly(preview, &announced, now);
                self.commit(alerts::KIND_WEEKLY, plan, now, &mut alerts)?;
            }
        }
        Ok(alerts)
    }

    /// Persists the plan's keys, then hands its alerts out: at most once, even across a crash.
    fn commit(
        &self,
        kind: &str,
        plan: Plan,
        now: DateTime,
        out: &mut Vec<Alert>,
    ) -> Result<(), CoreError> {
        self.cache.mark_announced(kind, &plan.announce, now)?;
        out.extend(plan.alerts);
        Ok(())
    }

    /// Shortens `delay` so the poller is awake when the next reminder or weekly preview is due.
    ///
    /// Nothing is shortened while notifications are paused: those wake-ups exist to deliver
    /// alerts, and `due_alerts` delivers none meanwhile.
    fn bound_by_alerts(&self, delay: Duration, now: DateTime) -> Duration {
        if self.alert_options.paused {
            return delay;
        }
        let wake = (|| {
            let assignments = self.cache.load_assignments().ok()?;
            let homework = self.cache.load_homeworks().ok()?;
            alerts::next_wakeup(
                &assignments,
                &homework,
                &self.cache.load_announced(alerts::KIND_DEADLINE).ok()?,
                &self.cache.load_announced(alerts::KIND_WEEKLY).ok()?,
                self.alert_options,
                now,
            )
        })();
        let Some(wake) = wake else { return delay };
        let Some(until) = until_in_local_zone(now, wake) else {
            return delay;
        };
        // A few seconds past the moment, so the alert is certainly due when the poll runs.
        delay.min(until + ALERT_WAKE_SLACK)
    }

    /// Whether every day of the inclusive window was fetched before.
    pub fn window_covered(&self, from: Date, to: Date) -> Result<bool, CoreError> {
        Ok(self.uncovered(from, to)?.is_empty())
    }

    /// Fetches the days of a window that no earlier fetch covered: the on-demand half of
    /// schedule navigation.
    ///
    /// Days a previous fetch already covered are never requested again, so the scheduled window
    /// is not overwritten behind the diff engine's back. What is fetched is stored as a baseline:
    /// no change events, no notifications and no change-log entries, because the user browsing an
    /// old or a distant week is not a schedule change. Failures leave the cache untouched and do
    /// not touch the backoff schedule; a 401 pauses polling and signals the expiry exactly as a
    /// scheduled sync does.
    pub async fn load_window(&mut self, from: Date, to: Date) -> Result<WindowOutcome, CoreError> {
        if let Some(reason) = self.paused {
            return Ok(WindowOutcome::Paused { reason });
        }
        let gaps = self.uncovered(from, to)?;
        if gaps.is_empty() {
            return Ok(WindowOutcome::Covered);
        }
        for (gap_from, gap_to) in gaps {
            let fetched = match self.source.fetch(gap_from, gap_to).await {
                Ok(snapshot) => snapshot,
                Err(SourceError::Unauthorized) => {
                    self.expire_session().await;
                    return Ok(WindowOutcome::SessionExpired);
                }
                Err(error) => {
                    tracing::debug!(?error, "window fetch failed; the cache is unchanged");
                    return Ok(WindowOutcome::Failed { error });
                }
            };
            // Homework markers come from the cached work table, as for a scheduled sync that
            // could not reach the work source.
            let fetched = merge_homework_flags(fetched, &self.cache.load_homeworks()?);
            self.cache.save_snapshot(&fetched)?;
        }
        Ok(WindowOutcome::Fetched)
    }

    /// The maximal sub-ranges of the inclusive window that no earlier fetch covered.
    fn uncovered(&self, from: Date, to: Date) -> Result<Vec<(Date, Date)>, CoreError> {
        let mut gaps = Vec::new();
        let mut cursor = from;
        for (covered_from, covered_to) in self.cache.covered_ranges(from, to)? {
            if covered_from > cursor {
                gaps.push((cursor, covered_from.yesterday()?));
            }
            if covered_to >= to {
                return Ok(gaps);
            }
            cursor = covered_to.tomorrow()?;
        }
        gaps.push((cursor, to));
        Ok(gaps)
    }

    /// Pauses on an unauthorized source and signals the expiry once per pause.
    async fn expire_session(&mut self) -> PollOutcome {
        self.pause(PauseReason::SessionExpired);
        if self.session_expired_emitted {
            return PollOutcome::Paused {
                reason: PauseReason::SessionExpired,
            };
        }
        self.session_expired_emitted = true;
        Self::emit(self.messages.clone(), PollMessage::SessionExpired).await;
        PollOutcome::SessionExpired
    }

    /// Run until [`PollCommand::Shutdown`] or command-channel closure.
    ///
    /// Scheduled polling stops entirely while unauthorized. Manual and wake triggers do not bypass
    /// that pause; only `Resume` does. Transient failures use capped exponential backoff with the
    /// same injected jitter as the normal adaptive schedule.
    pub async fn run<R>(
        mut self,
        mut commands: mpsc::Receiver<PollCommand>,
        rng: &mut R,
    ) -> Result<(), CoreError>
    where
        S: Send + Sync,
        R: Rng + Send + ?Sized,
    {
        let mut next_poll = Some(Duration::ZERO);
        loop {
            let wake = match next_poll {
                Some(delay) => {
                    let sleep = tokio::time::sleep(delay);
                    tokio::pin!(sleep);
                    tokio::select! {
                        () = &mut sleep => Wake::Timer,
                        command = commands.recv() => match command {
                            Some(command) => Wake::Command(command),
                            None => Wake::Closed,
                        },
                    }
                }
                None => match commands.recv().await {
                    Some(command) => Wake::Command(command),
                    None => Wake::Closed,
                },
            };

            match wake {
                Wake::Closed => return Ok(()),
                Wake::Command(PollCommand::Shutdown) => return Ok(()),
                Wake::Timer => {
                    let outcome = self.sync_at_local_now(rng).await?;
                    next_poll = outcome.next_delay();
                }
                Wake::Command(PollCommand::Resume) => {
                    self.resume();
                    let outcome = self.sync_at_local_now(rng).await?;
                    next_poll = outcome.next_delay();
                }
                Wake::Command(PollCommand::SyncNow | PollCommand::WokeFromSleep) => {
                    if self.is_paused() {
                        next_poll = None;
                    } else {
                        let outcome = self.sync_at_local_now(rng).await?;
                        next_poll = outcome.next_delay();
                    }
                }
            }
        }
    }

    async fn sync_at_local_now<R: Rng + ?Sized>(
        &mut self,
        rng: &mut R,
    ) -> Result<PollOutcome, CoreError> {
        self.sync(local_now()?, rng).await
    }

    /// Fetches assignments and homework for the window.
    ///
    /// A Microsoft-session 401 pauses only this half of the sync (schedule syncing continues),
    /// emits [`PollMessage::MicrosoftSessionExpired`] exactly once per expiry, and leaves the
    /// cached work data untouched. Other work failures are logged and likewise leave the cache
    /// untouched; they never fail or delay the schedule sync.
    async fn sync_work(&mut self, from: Date, to: Date) -> Option<WorkUpdate> {
        if self.work_paused {
            return None;
        }
        match self.source.fetch_work(from, to).await {
            Ok(work) => {
                self.microsoft_expired_emitted = false;
                Some(work)
            }
            Err(SourceError::MicrosoftUnauthorized) => {
                self.work_paused = true;
                if !self.microsoft_expired_emitted {
                    self.microsoft_expired_emitted = true;
                    Self::emit(self.messages.clone(), PollMessage::MicrosoftSessionExpired).await;
                }
                None
            }
            Err(error) => {
                tracing::debug!(
                    ?error,
                    "work sync failed; assignments and homework stay unchanged"
                );
                None
            }
        }
    }

    async fn emit(messages: mpsc::Sender<PollMessage>, message: PollMessage) {
        if messages.send(message).await.is_err() {
            tracing::debug!("poller message receiver is closed");
        }
    }
}

fn local_now() -> Result<DateTime, CoreError> {
    Ok(ZonedDateTime::now()
        .with_time_zone(local_zone()?)
        .datetime())
}

/// The wall-clock zone the poller schedules in: Danish local time.
fn local_zone() -> Result<TimeZone, CoreError> {
    Ok(TimeZone::get("Europe/Copenhagen")?)
}

/// How long the local clock actually runs from `now` until `wake`.
///
/// Both are civil wall-clock moments, so subtracting them directly (as
/// [`DateTime::duration_until`] does) is wrong across a daylight-saving transition: on the night
/// the clocks go forward an 18:00 wake is one hour earlier in real time than the civil
/// subtraction says, and on the night they go back it is one hour later. Resolving both through
/// the local zone first takes the elapsed duration between the two instants instead. `None` when
/// the zone cannot be loaded or `wake` is not after `now`.
fn until_in_local_zone(now: DateTime, wake: DateTime) -> Option<Duration> {
    until_in_zone(&local_zone().ok()?, now, wake)
}

/// [`until_in_local_zone`] against an explicit zone, so a test can pin the transition days.
fn until_in_zone(zone: &TimeZone, now: DateTime, wake: DateTime) -> Option<Duration> {
    let now = zone.to_zoned_datetime(now).ok()?;
    let wake = zone.to_zoned_datetime(wake).ok()?;
    // The guard is kept: a `wake` before `now` is not a positive duration and must leave the
    // scheduled interval alone rather than count backwards.
    Duration::try_from(now.duration_until(&wake)).ok()
}

/// Applies homework markers to the fetched snapshot before it is diffed and stored.
///
/// The markers are the homework entries' lesson links. A successful work sync passes its fresh
/// list; while work data is unavailable (paused or failed) the cached homework table is passed
/// instead — the last successful sync's links, so a temporarily missing Teams session never
/// silently clears the markers. [`Cache::clear_work`] empties that table on Microsoft sign-out,
/// which is what makes the markers of a disconnected account stay gone. The merge is pure.
fn merge_homework_flags(mut next: ScheduleSnapshot, homework: &[Homework]) -> ScheduleSnapshot {
    let linked: std::collections::BTreeSet<&str> = homework
        .iter()
        .filter_map(|homework| homework.lesson_id.as_ref().map(|id| id.0.as_str()))
        .collect();
    for lesson in &mut next.lessons {
        lesson.has_homework = linked.contains(lesson.id.0.as_str());
    }
    next
}

fn backoff(base: Duration, consecutive_failures: u32) -> Duration {
    let shift = consecutive_failures.saturating_sub(1).min(4);
    let multiplier = 1_u32 << shift;
    base.saturating_mul(multiplier).min(MAX_BACKOFF)
}

enum Wake {
    Timer,
    Command(PollCommand),
    Closed,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::model::{Assignment, AssignmentId, AssignmentStatus};
    use jiff::SignedDuration;
    use jiff::civil::datetime;

    /// A source the DST tests never call: they only exercise the wake-up arithmetic.
    struct NoSource;

    impl ScheduleSource for NoSource {
        fn fetch(
            &self,
            _from: Date,
            _to: Date,
        ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
            // Nothing of `self` is captured; the wake-up tests never fetch.
            let answer = Err(SourceError::Other);
            async move { answer }
        }
    }

    fn copenhagen() -> TimeZone {
        TimeZone::get("Europe/Copenhagen").unwrap()
    }

    #[test]
    fn a_wakeup_over_the_spring_transition_counts_elapsed_not_wall_clock_hours() {
        // 2027-03-28 is the spring transition: 02:00 CET becomes 03:00 CEST, so the day is 23
        // hours long and an 18:00 wake is one hour sooner than the civil difference claims.
        let zone = copenhagen();
        let now = datetime(2027, 3, 27, 23, 0, 0, 0);
        let wake = datetime(2027, 3, 28, 18, 0, 0, 0);
        assert_eq!(now.duration_until(wake), SignedDuration::from_hours(19));
        assert_eq!(
            until_in_zone(&zone, now, wake),
            Some(Duration::from_secs(18 * 60 * 60))
        );
    }

    #[test]
    fn a_wakeup_over_the_autumn_transition_counts_elapsed_not_wall_clock_hours() {
        // 2027-10-31 is the autumn transition: 03:00 CEST becomes 02:00 CET, so the day is 25
        // hours long and the 19:00 wake is one hour later than the civil difference claims.
        let zone = copenhagen();
        let now = datetime(2027, 10, 31, 0, 30, 0, 0);
        let wake = datetime(2027, 10, 31, 19, 0, 0, 0);
        assert_eq!(
            now.duration_until(wake),
            SignedDuration::from_mins(18 * 60 + 30)
        );
        assert_eq!(
            until_in_zone(&zone, now, wake),
            Some(Duration::from_mins(19 * 60 + 30))
        );
    }

    #[test]
    fn a_wakeup_that_already_passed_is_not_a_positive_interval() {
        let zone = copenhagen();
        let now = datetime(2027, 3, 28, 18, 0, 0, 0);
        let wake = datetime(2027, 3, 27, 18, 0, 0, 0);
        assert_eq!(until_in_zone(&zone, now, wake), None);
    }

    #[tokio::test]
    async fn the_alert_bound_shortens_the_interval_by_the_elapsed_time_across_a_transition() {
        // Saturday night before the spring transition, with a hand-in due on Monday that
        // reminds at Sunday 18:00 local. The poller must wake 18 hours later (plus the slack),
        // not the 19 wall-clock hours a civil subtraction gives.
        let (sender, _receiver) = mpsc::channel(4);
        let poller = Poller::new(NoSource, Cache::open_in_memory().unwrap(), sender);
        poller
            .cache()
            .save_work(&WorkUpdate {
                assignments: vec![Assignment {
                    id: AssignmentId("a".to_owned()),
                    class_name: "Matematik A".to_owned(),
                    title: "Opgave a".to_owned(),
                    due: datetime(2027, 3, 29, 12, 0, 0, 0),
                    status: AssignmentStatus::NotHandedIn,
                    grade: None,
                    attachments: Vec::new(),
                }],
                ..WorkUpdate::default()
            })
            .unwrap();
        let now = datetime(2027, 3, 27, 23, 0, 0, 0);
        assert_eq!(
            poller.bound_by_alerts(Duration::from_secs(20 * 60 * 60), now),
            Duration::from_secs(18 * 60 * 60) + ALERT_WAKE_SLACK
        );
    }
}
