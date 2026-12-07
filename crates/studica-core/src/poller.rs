//! Adaptive background polling over an injected schedule source.

use std::future::Future;
use std::time::Duration;

use jiff::ZonedDateTime;
use jiff::civil::{Date, DateTime, Weekday};
use jiff::tz::TimeZone;
use rand::{Rng, RngExt};
use thiserror::Error;
use tokio::sync::mpsc;

use crate::cache::{Cache, CoreError};
use crate::diff::diff;
use crate::model::ScheduleSnapshot;
use crate::notify::{Notification, coalesce};

const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);

/// Transport-independent failures a schedule source can report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SourceError {
    #[error("the Studica session is unauthorized")]
    Unauthorized,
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
    SessionExpired,
    SyncFailed {
        error: SourceError,
        retry_in: Duration,
    },
}

/// The result of one explicit polling step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    Synced {
        events: usize,
        notifications: usize,
    },
    Backoff {
        error: SourceError,
        retry_in: Duration,
    },
    SessionExpired,
    Paused,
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
    paused: bool,
    session_expired_emitted: bool,
    consecutive_failures: u32,
}

impl<S: ScheduleSource> Poller<S> {
    pub fn new(source: S, cache: Cache, messages: mpsc::Sender<PollMessage>) -> Self {
        Self {
            source,
            cache,
            messages,
            paused: false,
            session_expired_emitted: false,
            consecutive_failures: 0,
        }
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Clear the unauthorized pause. A later 401 is a new expiration and may signal once again.
    pub fn resume(&mut self) {
        self.paused = false;
        self.session_expired_emitted = false;
    }

    /// Perform one fetch/diff/persist/notify step at the supplied Danish wall-clock time.
    pub async fn sync(&mut self, now: DateTime) -> Result<PollOutcome, CoreError> {
        if self.paused {
            return Ok(PollOutcome::Paused);
        }

        let (from, to) = fetch_window(now)?;
        let next = match self.source.fetch(from, to).await {
            Ok(snapshot) => snapshot,
            Err(SourceError::Unauthorized) => {
                self.paused = true;
                self.consecutive_failures = 0;
                if self.session_expired_emitted {
                    return Ok(PollOutcome::Paused);
                }
                self.session_expired_emitted = true;
                Self::emit(self.messages.clone(), PollMessage::SessionExpired).await;
                return Ok(PollOutcome::SessionExpired);
            }
            Err(error) => {
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                let retry_in = backoff(base_interval(now), self.consecutive_failures);
                Self::emit(
                    self.messages.clone(),
                    PollMessage::SyncFailed { error, retry_in },
                )
                .await;
                return Ok(PollOutcome::Backoff { error, retry_in });
            }
        };

        let previous = self.cache.load_snapshot(from, to)?;
        let events = diff(&previous, &next);
        let notifications = coalesce(&events, now);
        self.cache.save_snapshot(&next)?;
        self.cache.append_events(&events, now)?;
        self.cache.set_last_successful_sync(now)?;
        self.consecutive_failures = 0;
        self.session_expired_emitted = false;

        let outcome = PollOutcome::Synced {
            events: events.len(),
            notifications: notifications.len(),
        };
        if !notifications.is_empty() {
            Self::emit(
                self.messages.clone(),
                PollMessage::Notifications(notifications),
            )
            .await;
        }
        Ok(outcome)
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
                    let (now, outcome) = self.sync_at_local_now().await?;
                    next_poll = delay_after(&outcome, now, rng);
                }
                Wake::Command(PollCommand::Resume) => {
                    self.resume();
                    let (now, outcome) = self.sync_at_local_now().await?;
                    next_poll = delay_after(&outcome, now, rng);
                }
                Wake::Command(PollCommand::SyncNow | PollCommand::WokeFromSleep) => {
                    if self.paused {
                        next_poll = None;
                    } else {
                        let (now, outcome) = self.sync_at_local_now().await?;
                        next_poll = delay_after(&outcome, now, rng);
                    }
                }
            }
        }
    }

    async fn sync_at_local_now(&mut self) -> Result<(DateTime, PollOutcome), CoreError> {
        let now = local_now()?;
        let outcome = self.sync(now).await?;
        Ok((now, outcome))
    }

    async fn emit(messages: mpsc::Sender<PollMessage>, message: PollMessage) {
        if messages.send(message).await.is_err() {
            tracing::debug!("poller message receiver is closed");
        }
    }
}

fn local_now() -> Result<DateTime, CoreError> {
    let zone = TimeZone::get("Europe/Copenhagen")?;
    Ok(ZonedDateTime::now().with_time_zone(zone).datetime())
}

fn backoff(base: Duration, consecutive_failures: u32) -> Duration {
    let shift = consecutive_failures.saturating_sub(1).min(4);
    let multiplier = 1_u32 << shift;
    base.saturating_mul(multiplier).min(MAX_BACKOFF)
}

fn delay_after<R: Rng + ?Sized>(
    outcome: &PollOutcome,
    now: DateTime,
    rng: &mut R,
) -> Option<Duration> {
    match outcome {
        PollOutcome::Synced { .. } => Some(with_jitter(base_interval(now), rng)),
        PollOutcome::Backoff { retry_in, .. } => Some(with_jitter(*retry_in, rng)),
        PollOutcome::SessionExpired | PollOutcome::Paused => None,
    }
}

enum Wake {
    Timer,
    Command(PollCommand),
    Closed,
}
