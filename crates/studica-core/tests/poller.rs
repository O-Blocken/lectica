mod common;

use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{date, datetime, lesson, snapshot};
use jiff::civil::Date;
use rand::SeedableRng;
use rand::rngs::StdRng;
use studica_core::poller::WindowOutcome;
use studica_core::{
    Cache, ChangeKind, Content, PauseReason, PollCommand, PollMessage, PollOutcome, Poller,
    ScheduleEvent, ScheduleSnapshot, ScheduleSource, SourceError, base_interval, fetch_window,
    with_jitter,
};
use tokio::sync::mpsc;

#[derive(Clone, Default)]
struct FakeSource {
    inner: Arc<FakeSourceInner>,
}

#[derive(Default)]
struct FakeSourceInner {
    responses: Mutex<VecDeque<Result<ScheduleSnapshot, SourceError>>>,
    calls: AtomicUsize,
    windows: Mutex<Vec<(Date, Date)>>,
}

impl FakeSource {
    fn with_responses(responses: Vec<Result<ScheduleSnapshot, SourceError>>) -> Self {
        Self {
            inner: Arc::new(FakeSourceInner {
                responses: Mutex::new(responses.into()),
                calls: AtomicUsize::new(0),
                windows: Mutex::new(Vec::new()),
            }),
        }
    }

    fn calls(&self) -> usize {
        self.inner.calls.load(Ordering::SeqCst)
    }

    /// Every window the poller asked the source for, in order.
    fn windows(&self) -> Vec<(Date, Date)> {
        self.inner
            .windows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl ScheduleSource for FakeSource {
    fn fetch(
        &self,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        self.inner.calls.fetch_add(1, Ordering::SeqCst);
        self.inner
            .windows
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((from, to));
        let response = self
            .inner
            .responses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front()
            .unwrap_or_else(|| {
                Ok(ScheduleSnapshot {
                    from,
                    to,
                    lessons: Vec::new(),
                    calendar_events: Vec::new(),
                    exams: Vec::new(),
                })
            });
        async move { response }
    }
}

#[test]
fn adaptive_interval_table_covers_school_weekend_and_overnight_periods() {
    let cases = [
        ("2026-12-07T00:00:00", 60),
        ("2026-12-07T05:59:00", 60),
        ("2026-12-07T06:00:00", 20),
        ("2026-12-07T07:00:00", 5),
        ("2026-12-07T15:59:00", 5),
        ("2026-12-07T16:00:00", 20),
        ("2026-12-08T20:00:00", 20),
        ("2026-12-12T12:00:00", 30),
        ("2026-12-13T17:59:00", 30),
        ("2026-12-13T18:00:00", 10),
        ("2026-12-13T22:59:00", 10),
        ("2026-12-13T23:00:00", 30),
    ];

    for (value, minutes) in cases {
        assert_eq!(
            base_interval(datetime(value)),
            Duration::from_secs(minutes * 60),
            "wrong interval at {value}"
        );
    }
}

#[test]
fn jitter_is_seeded_deterministic_and_stays_within_twenty_percent() {
    let base = Duration::from_secs(300);
    let mut first = StdRng::seed_from_u64(42);
    let mut second = StdRng::seed_from_u64(42);
    let mut samples = Vec::new();

    for _ in 0..1_000 {
        let jittered = with_jitter(base, &mut first);
        assert!(jittered >= Duration::from_secs(240));
        assert!(jittered <= Duration::from_secs(360));
        samples.push(jittered);
    }
    let (shortest, longest) = (samples.iter().min(), samples.iter().max());
    assert!(
        shortest < Some(&Duration::from_secs(250)) && longest > Some(&Duration::from_secs(350)),
        "the jitter spreads over the whole range: {shortest:?}..{longest:?}"
    );
    for expected in samples {
        assert_eq!(with_jitter(base, &mut second), expected);
    }
}

#[test]
fn fetch_window_is_this_monday_through_next_sunday() {
    assert_eq!(
        fetch_window(datetime("2026-12-07T08:00:00")).unwrap(),
        (date("2026-12-07"), date("2026-12-20"))
    );
    assert_eq!(
        fetch_window(datetime("2026-12-13T20:00:00")).unwrap(),
        (date("2026-12-07"), date("2026-12-20"))
    );
}

#[tokio::test]
async fn first_sync_stores_baseline_without_change_log_or_notifications() {
    let now = datetime("2026-12-07T07:00:00");
    let next = snapshot(
        "2026-12-07",
        "2026-12-20",
        vec![lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00")],
    );
    let source = FakeSource::with_responses(vec![Ok(next.clone())]);
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(11);
    let next_delay = with_jitter(base_interval(now), &mut StdRng::seed_from_u64(11));

    let outcome = poller.sync(now, &mut rng).await.unwrap();

    assert_eq!(outcome, PollOutcome::Baseline { next_delay });
    assert_eq!(outcome.next_delay(), Some(next_delay));
    assert_eq!(
        poller
            .cache()
            .load_snapshot(date("2026-12-07"), date("2026-12-20"))
            .unwrap(),
        next
    );
    assert!(poller.cache().recent_events(10).unwrap().is_empty());
    assert_eq!(poller.cache().last_successful_sync().unwrap(), Some(now));
    assert!(message_rx.try_recv().is_err());
}

#[tokio::test]
async fn successful_sync_updates_cache_change_log_metadata_and_notifications() {
    let now = datetime("2026-12-07T07:00:00");
    let before = lesson("ma-1", "2026-12-07T08:15:00", "2026-12-07T09:45:00");
    let mut after = before.clone();
    after.status = studica_core::LessonStatus::Cancelled;
    let next = snapshot("2026-12-07", "2026-12-20", vec![after]);
    let cache = Cache::open_in_memory().unwrap();
    cache
        .save_snapshot(&snapshot("2026-12-07", "2026-12-20", vec![before]))
        .unwrap();
    let source = FakeSource::with_responses(vec![Ok(next.clone())]);
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, cache, message_tx);
    let mut rng = StdRng::seed_from_u64(12);
    let next_delay = with_jitter(base_interval(now), &mut StdRng::seed_from_u64(12));

    let outcome = poller.sync(now, &mut rng).await.unwrap();
    assert_eq!(
        outcome,
        PollOutcome::Synced {
            events: 1,
            notifications: 1,
            next_delay,
        }
    );
    assert_eq!(
        poller
            .cache()
            .load_snapshot(date("2026-12-07"), date("2026-12-20"))
            .unwrap(),
        next
    );
    let entries = poller.cache().recent_events(10).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(matches!(
        entries[0].event,
        ScheduleEvent::LessonCancelled { .. }
    ));
    assert_eq!(poller.cache().last_successful_sync().unwrap(), Some(now));
    match message_rx.recv().await {
        Some(PollMessage::Notifications(notifications)) => {
            assert_eq!(notifications.len(), 1);
            // Structured data only; the desktop app renders the wording.
            let Content::Single(change) = &notifications[0].content else {
                panic!("one event becomes a single change");
            };
            assert_eq!(change.kind, ChangeKind::Cancelled);
            assert_eq!(change.subject, "Matematik A");
        }
        other => panic!("unexpected message: {other:?}"),
    }
}

#[tokio::test]
async fn transient_failures_back_off_and_success_resets_the_backoff() {
    let now = datetime("2026-12-07T08:00:00");
    let empty = ScheduleSnapshot {
        from: date("2026-12-07"),
        to: date("2026-12-20"),
        lessons: Vec::new(),
        calendar_events: Vec::new(),
        exams: Vec::new(),
    };
    let source = FakeSource::with_responses(vec![
        Err(SourceError::Transient),
        Err(SourceError::RateLimited),
        Ok(empty.clone()),
        Err(SourceError::Transient),
    ]);
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let cache = Cache::open_in_memory().unwrap();
    cache.save_snapshot(&empty).unwrap();
    let mut poller = Poller::new(source, cache, message_tx);
    let mut rng = StdRng::seed_from_u64(13);
    let mut schedule_rng = StdRng::seed_from_u64(13);
    let first_delay = with_jitter(Duration::from_secs(300), &mut schedule_rng);
    let second_delay = with_jitter(Duration::from_secs(600), &mut schedule_rng);
    let success_delay = with_jitter(base_interval(now), &mut schedule_rng);
    let reset_delay = with_jitter(Duration::from_secs(300), &mut schedule_rng);

    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::Backoff {
            error: SourceError::Transient,
            retry_in: Duration::from_secs(300),
            next_delay: first_delay,
        }
    );
    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::Backoff {
            error: SourceError::RateLimited,
            retry_in: Duration::from_secs(600),
            next_delay: second_delay,
        }
    );
    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::Synced {
            events: 0,
            notifications: 0,
            next_delay: success_delay,
        }
    );
    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::Backoff {
            error: SourceError::Transient,
            retry_in: Duration::from_secs(300),
            next_delay: reset_delay,
        }
    );
    assert_eq!(poller.cache().recent_events(10).unwrap().len(), 0);
    for expected in [
        SourceError::Transient,
        SourceError::RateLimited,
        SourceError::Transient,
    ] {
        match message_rx.recv().await {
            Some(PollMessage::SyncFailed { error, .. }) => assert_eq!(error, expected),
            other => panic!("unexpected message: {other:?}"),
        }
    }
}

#[tokio::test]
async fn explicit_pause_reports_its_reason_and_resume_restarts_syncing() {
    let source = FakeSource::default();
    let observer = source.clone();
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(14);

    poller.pause(PauseReason::SignedOut);

    assert!(poller.is_paused());
    assert_eq!(poller.pause_reason(), Some(PauseReason::SignedOut));
    let paused = poller
        .sync(datetime("2026-12-07T08:00:00"), &mut rng)
        .await
        .unwrap();
    assert_eq!(
        paused,
        PollOutcome::Paused {
            reason: PauseReason::SignedOut,
        }
    );
    assert_eq!(paused.next_delay(), None);
    assert_eq!(observer.calls(), 0);
    assert!(message_rx.try_recv().is_err());

    poller.resume();

    assert!(!poller.is_paused());
    assert_eq!(poller.pause_reason(), None);
    assert!(matches!(
        poller
            .sync(datetime("2026-12-07T08:00:00"), &mut rng)
            .await
            .unwrap(),
        PollOutcome::Baseline { .. }
    ));
    assert_eq!(observer.calls(), 1);
}

#[tokio::test]
async fn unauthorized_pause_emits_once_per_pause_and_reports_its_reason() {
    let now = datetime("2026-12-07T08:00:00");
    let source = FakeSource::with_responses(vec![
        Err(SourceError::Unauthorized),
        Err(SourceError::Unauthorized),
    ]);
    let observer = source.clone();
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(15);

    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::SessionExpired
    );
    assert_eq!(poller.pause_reason(), Some(PauseReason::SessionExpired));
    assert_eq!(message_rx.recv().await, Some(PollMessage::SessionExpired));

    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::Paused {
            reason: PauseReason::SessionExpired,
        }
    );
    assert_eq!(observer.calls(), 1);
    assert!(message_rx.try_recv().is_err());

    poller.resume();
    assert_eq!(
        poller.sync(now, &mut rng).await.unwrap(),
        PollOutcome::SessionExpired
    );
    assert_eq!(observer.calls(), 2);
    assert_eq!(message_rx.recv().await, Some(PollMessage::SessionExpired));
}

#[tokio::test(start_paused = true)]
async fn unauthorized_pauses_the_loop_emits_once_and_resume_restarts_it() {
    let source = FakeSource::with_responses(vec![Err(SourceError::Unauthorized)]);
    let observer = source.clone();
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let (command_tx, command_rx) = mpsc::channel(8);
    let poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(7);
    let task = tokio::spawn(async move { poller.run(command_rx, &mut rng).await });

    assert_eq!(message_rx.recv().await, Some(PollMessage::SessionExpired));
    assert_eq!(observer.calls(), 1);
    tokio::time::advance(Duration::from_secs(86_400)).await;
    tokio::task::yield_now().await;
    assert_eq!(observer.calls(), 1);
    assert!(message_rx.try_recv().is_err());

    command_tx.send(PollCommand::Resume).await.unwrap();
    wait_for_calls(&observer, 2).await;
    assert!(message_rx.try_recv().is_err());
    command_tx.send(PollCommand::Shutdown).await.unwrap();
    task.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn sync_now_and_wake_from_sleep_trigger_immediate_fetches() {
    let source = FakeSource::default();
    let observer = source.clone();
    let (message_tx, _message_rx) = mpsc::channel(8);
    let (command_tx, command_rx) = mpsc::channel(8);
    let poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(7);
    let task = tokio::spawn(async move { poller.run(command_rx, &mut rng).await });

    wait_for_calls(&observer, 1).await;
    command_tx.send(PollCommand::SyncNow).await.unwrap();
    wait_for_calls(&observer, 2).await;
    command_tx.send(PollCommand::WokeFromSleep).await.unwrap();
    wait_for_calls(&observer, 3).await;
    command_tx.send(PollCommand::Shutdown).await.unwrap();
    task.await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_running_loop_fetches_the_window_around_the_current_danish_date() {
    let source = FakeSource::default();
    let observer = source.clone();
    let (message_tx, _message_rx) = mpsc::channel(8);
    let (command_tx, command_rx) = mpsc::channel(8);
    let poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(7);
    let task = tokio::spawn(async move { poller.run(command_rx, &mut rng).await });

    wait_for_calls(&observer, 1).await;
    command_tx.send(PollCommand::Shutdown).await.unwrap();
    task.await.unwrap().unwrap();

    let today = jiff::ZonedDateTime::now()
        .with_time_zone(jiff::tz::TimeZone::get("Europe/Copenhagen").unwrap())
        .date();
    let (from, to) = observer.windows()[0];
    // A day of slack either side in case the clock crossed midnight during the test.
    assert!(
        from <= today.tomorrow().unwrap() && today.yesterday().unwrap() <= to,
        "{from}..{to} does not cover {today}"
    );
}

#[tokio::test]
async fn monday_window_rollover_only_diffs_days_it_already_fetched() {
    // Poll 1: Sunday 2026-03-08T23:55 -> window 2026-03-02..=2026-03-15 (weeks 10 + 11).
    // Poll 2: Monday 2026-03-09T00:05 -> window 2026-03-09..=2026-03-22 (weeks 11 + 12).
    // Week 12 was never fetched before: its lessons are a new baseline for those days, not a
    // flood of LessonAdded events, while unchanged week 11 produces nothing either.
    let sunday = datetime("2026-03-08T23:55:00");
    let monday = datetime("2026-03-09T00:05:00");
    let week_11 = lesson("w11-1", "2026-03-09T08:15:00", "2026-03-09T09:45:00");
    let first = snapshot("2026-03-02", "2026-03-15", vec![week_11.clone()]);
    let second = snapshot(
        "2026-03-09",
        "2026-03-22",
        vec![
            week_11,
            lesson("w12-1", "2026-03-16T08:15:00", "2026-03-16T09:45:00"),
            lesson("w12-2", "2026-03-17T10:05:00", "2026-03-17T11:35:00"),
        ],
    );
    let source = FakeSource::with_responses(vec![Ok(first), Ok(second)]);
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(13);

    assert!(matches!(
        poller.sync(sunday, &mut rng).await.unwrap(),
        PollOutcome::Baseline { .. }
    ));

    assert!(
        matches!(
            poller.sync(monday, &mut rng).await.unwrap(),
            PollOutcome::Synced {
                events: 0,
                notifications: 0,
                ..
            }
        ),
        "the unfetched week 12 must not report its lessons as additions"
    );
    assert!(poller.cache().recent_events(10).unwrap().is_empty());
    assert!(message_rx.try_recv().is_err());
}

#[tokio::test]
async fn monday_window_rollover_detects_changes_in_the_already_fetched_week() {
    let sunday = datetime("2026-03-08T23:55:00");
    let monday = datetime("2026-03-09T00:05:00");
    let first = snapshot(
        "2026-03-02",
        "2026-03-15",
        vec![lesson(
            "w11-1",
            "2026-03-09T08:15:00",
            "2026-03-09T09:45:00",
        )],
    );
    let mut changed = lesson("w11-1", "2026-03-09T08:15:00", "2026-03-09T09:45:00");
    changed.rooms = vec!["C04".to_owned()];
    let second = snapshot("2026-03-09", "2026-03-22", vec![changed]);
    let source = FakeSource::with_responses(vec![Ok(first), Ok(second)]);
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(14);

    poller.sync(sunday, &mut rng).await.unwrap();
    assert!(
        matches!(
            poller.sync(monday, &mut rng).await.unwrap(),
            PollOutcome::Synced {
                events: 1,
                notifications: 1,
                ..
            }
        ),
        "the room move in the already fetched week 11 is still detected"
    );
    let entries = poller.cache().recent_events(10).unwrap();
    assert!(matches!(
        entries[0].event,
        ScheduleEvent::RoomChanged { .. }
    ));
    assert!(matches!(
        message_rx.recv().await,
        Some(PollMessage::Notifications(_))
    ));
}

#[tokio::test]
async fn fetched_empty_still_detects_makeup_lessons_on_the_rollover() {
    // A holiday week fetched empty is known-empty rather than unknown: a make-up lesson added
    // to it after the window rolls must still raise LessonAdded instead of a silent baseline.
    let sunday = datetime("2026-03-08T23:55:00");
    let monday = datetime("2026-03-09T00:05:00");
    let first = snapshot("2026-03-02", "2026-03-15", vec![]);
    let second = snapshot(
        "2026-03-09",
        "2026-03-22",
        vec![lesson(
            "w11-makeup",
            "2026-03-10T08:15:00",
            "2026-03-10T09:45:00",
        )],
    );
    let source = FakeSource::with_responses(vec![Ok(first), Ok(second)]);
    let (message_tx, mut message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    let mut rng = StdRng::seed_from_u64(16);

    assert!(matches!(
        poller.sync(sunday, &mut rng).await.unwrap(),
        PollOutcome::Baseline { .. }
    ));
    assert!(
        matches!(
            poller.sync(monday, &mut rng).await.unwrap(),
            PollOutcome::Synced {
                events: 1,
                notifications: 1,
                ..
            }
        ),
        "a make-up lesson in the fetched-empty week 11 is detected"
    );
    let entries = poller.cache().recent_events(10).unwrap();
    assert!(matches!(
        entries[0].event,
        ScheduleEvent::LessonAdded { .. }
    ));
    assert!(matches!(
        message_rx.recv().await,
        Some(PollMessage::Notifications(_))
    ));
}

const POLL_FROM: &str = "2026-12-07";
const POLL_TO: &str = "2026-12-20";

#[tokio::test]
async fn an_unchanged_poll_shortcut_still_reports_the_next_real_change() {
    // The digest shortcut skips the diff and the rewrite when a fetch repeats the cached
    // snapshot. It must not swallow the change that follows: the poll after it still diffs,
    // appends a change-log row and notifies.
    let poll = snapshot(
        POLL_FROM,
        POLL_TO,
        vec![lesson("ma-1", "2026-12-08T08:15:00", "2026-12-08T09:45:00")],
    );
    let mut moved = lesson("ma-1", "2026-12-08T08:15:00", "2026-12-08T09:45:00");
    moved.rooms = vec!["B204".to_owned()];
    let changed = snapshot(POLL_FROM, POLL_TO, vec![moved]);
    let source = FakeSource::with_responses(vec![
        Ok(poll.clone()),
        Ok(poll.clone()),
        Ok(poll.clone()),
        Ok(changed),
    ]);
    let (mut poller, mut messages) = baseline_poller(source, poll.lessons.clone()).await;
    let mut rng = StdRng::seed_from_u64(32);

    // A repeated fetch that has to rewrite the digest (the first sync of the day pruned it).
    assert!(matches!(
        poller
            .sync(datetime("2026-12-08T07:20:00"), &mut rng)
            .await
            .unwrap(),
        PollOutcome::Synced {
            events: 0,
            notifications: 0,
            ..
        }
    ));
    assert!(
        poller.cache().holds_snapshot(&poll).unwrap(),
        "the identical fetch left a matching digest"
    );

    // Now the shortcut itself: the same snapshot is held, so nothing is diffed or rewritten.
    assert!(matches!(
        poller
            .sync(datetime("2026-12-08T07:40:00"), &mut rng)
            .await
            .unwrap(),
        PollOutcome::Synced {
            events: 0,
            notifications: 0,
            ..
        }
    ));
    assert!(poller.cache().recent_events(10).unwrap().is_empty());
    assert!(messages.try_recv().is_err());

    // The first real change after two unchanged polls is still detected and delivered.
    assert!(matches!(
        poller
            .sync(datetime("2026-12-08T08:00:00"), &mut rng)
            .await
            .unwrap(),
        PollOutcome::Synced {
            events: 1,
            notifications: 1,
            ..
        }
    ));
    let entries = poller.cache().recent_events(10).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(matches!(
        entries[0].event,
        ScheduleEvent::RoomChanged { .. }
    ));
    match messages.recv().await {
        Some(PollMessage::Notifications(notifications)) => assert_eq!(notifications.len(), 1),
        other => panic!("unexpected message: {other:?}"),
    }
}

#[allow(clippy::unwrap_used)]
async fn baseline_poller(
    source: FakeSource,
    poll_lessons: Vec<studica_core::Lesson>,
) -> (Poller<FakeSource>, mpsc::Receiver<PollMessage>) {
    let (message_tx, message_rx) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    poller
        .cache()
        .save_snapshot(&snapshot(POLL_FROM, POLL_TO, poll_lessons))
        .unwrap();
    // The scheduled sync of the current window has already run once.
    poller
        .sync(
            datetime("2026-12-08T07:00:00"),
            &mut StdRng::seed_from_u64(30),
        )
        .await
        .unwrap();
    (poller, message_rx)
}

#[tokio::test]
async fn browsing_backwards_and_forwards_fetches_each_missing_week_once() {
    let poll = snapshot(POLL_FROM, POLL_TO, vec![]);
    let earlier = snapshot(
        "2026-11-30",
        "2026-12-06",
        vec![lesson(
            "w49-1",
            "2026-12-01T08:15:00",
            "2026-12-01T09:45:00",
        )],
    );
    let later = snapshot(
        "2026-12-21",
        "2026-12-27",
        vec![lesson(
            "w52-1",
            "2026-12-22T08:15:00",
            "2026-12-22T09:45:00",
        )],
    );
    let source = FakeSource::with_responses(vec![Ok(poll), Ok(earlier), Ok(later)]);
    let (mut poller, _messages) = baseline_poller(source.clone(), vec![]).await;
    assert_eq!(source.calls(), 1, "only the scheduled poll so far");

    assert_eq!(
        poller
            .load_window(date("2026-11-30"), date("2026-12-06"))
            .await
            .unwrap(),
        WindowOutcome::Fetched
    );
    assert_eq!(
        poller
            .load_window(date("2026-12-21"), date("2026-12-27"))
            .await
            .unwrap(),
        WindowOutcome::Fetched
    );
    assert_eq!(
        source.windows()[1..],
        [
            (date("2026-11-30"), date("2026-12-06")),
            (date("2026-12-21"), date("2026-12-27")),
        ],
        "each missing week is requested as exactly its own window"
    );
    let cached = poller
        .cache()
        .load_snapshot(date("2026-11-30"), date("2026-12-27"))
        .unwrap();
    let ids: Vec<&str> = cached.lessons.iter().map(|l| l.id.0.as_str()).collect();
    assert_eq!(ids, ["w49-1", "w52-1"], "fetched weeks are persisted");
}

#[tokio::test]
async fn a_cached_week_is_served_without_another_fetch() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, vec![])),
        Ok(snapshot(
            "2026-11-30",
            "2026-12-06",
            vec![lesson(
                "w49-1",
                "2026-12-01T08:15:00",
                "2026-12-01T09:45:00",
            )],
        )),
    ]);
    let (mut poller, _messages) = baseline_poller(source.clone(), vec![]).await;
    let (from, to) = (date("2026-11-30"), date("2026-12-06"));

    assert!(!poller.window_covered(from, to).unwrap());
    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Fetched
    );
    assert!(poller.window_covered(from, to).unwrap());
    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Covered
    );
    assert_eq!(source.calls(), 2, "the second visit is a pure cache hit");
    // Days inside an already fetched window are covered too.
    assert_eq!(
        poller
            .load_window(date("2026-12-02"), date("2026-12-02"))
            .await
            .unwrap(),
        WindowOutcome::Covered
    );
    assert_eq!(source.calls(), 2);
}

#[tokio::test]
async fn a_fetched_empty_week_counts_as_covered() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, vec![])),
        Ok(snapshot("2026-12-28", "2027-01-03", vec![])),
    ]);
    let (mut poller, _messages) = baseline_poller(source.clone(), vec![]).await;
    let (from, to) = (date("2026-12-28"), date("2027-01-03"));

    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Fetched
    );
    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Covered,
        "a holiday week with no lessons is not asked for again"
    );
    assert_eq!(source.calls(), 2);
}

#[tokio::test]
async fn only_the_uncovered_days_of_a_partly_cached_window_are_fetched() {
    let lessons = vec![lesson(
        "w51-1",
        "2026-12-15T08:15:00",
        "2026-12-15T09:45:00",
    )];
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, lessons.clone())),
        Ok(snapshot("2026-12-21", "2026-12-27", vec![])),
    ]);
    let (mut poller, _messages) = baseline_poller(source.clone(), lessons.clone()).await;

    // Next week plus the week after: the first is covered by the scheduled window.
    poller
        .load_window(date("2026-12-14"), date("2026-12-27"))
        .await
        .unwrap();
    assert_eq!(
        source.windows()[1..],
        [(date("2026-12-21"), date("2026-12-27"))],
        "the scheduled window is never refetched or overwritten silently by browsing"
    );
    let kept = poller
        .cache()
        .load_snapshot(date("2026-12-14"), date("2026-12-20"))
        .unwrap();
    assert_eq!(kept.lessons, lessons);
}

#[tokio::test]
async fn the_uncovered_days_before_a_cached_window_are_fetched() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, vec![])),
        Ok(snapshot("2026-11-30", "2026-12-06", vec![])),
    ]);
    let (mut poller, _messages) = baseline_poller(source.clone(), vec![]).await;
    let (from, to) = (date("2026-11-30"), date("2026-12-13"));

    assert!(!poller.window_covered(from, to).unwrap());
    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Fetched
    );
    assert_eq!(
        source.windows()[1..],
        [(date("2026-11-30"), date("2026-12-06"))],
        "only the week before the scheduled window is requested"
    );
    assert!(poller.window_covered(from, to).unwrap());
}

#[tokio::test]
async fn browsing_old_weeks_raises_no_events_notifications_or_sync_time() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, vec![])),
        Ok(snapshot(
            "2026-11-02",
            "2026-11-08",
            vec![
                lesson("w45-1", "2026-11-03T08:15:00", "2026-11-03T09:45:00"),
                lesson("w45-2", "2026-11-04T08:15:00", "2026-11-04T09:45:00"),
            ],
        )),
    ]);
    let (mut poller, mut messages) = baseline_poller(source, vec![]).await;
    let synced = poller.cache().last_successful_sync().unwrap();

    poller
        .load_window(date("2026-11-02"), date("2026-11-08"))
        .await
        .unwrap();

    assert!(poller.cache().recent_events(10).unwrap().is_empty());
    assert!(messages.try_recv().is_err(), "no toasts for browsed weeks");
    assert_eq!(poller.cache().last_successful_sync().unwrap(), synced);
}

#[tokio::test]
async fn browsing_before_the_first_poll_keeps_the_first_poll_a_baseline() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(
            "2026-11-02",
            "2026-11-08",
            vec![lesson(
                "w45-1",
                "2026-11-03T08:15:00",
                "2026-11-03T09:45:00",
            )],
        )),
        Ok(snapshot(
            POLL_FROM,
            POLL_TO,
            vec![lesson(
                "w50-1",
                "2026-12-08T08:15:00",
                "2026-12-08T09:45:00",
            )],
        )),
    ]);
    let (message_tx, mut messages) = mpsc::channel(8);
    let mut poller = Poller::new(source, Cache::open_in_memory().unwrap(), message_tx);
    poller
        .load_window(date("2026-11-02"), date("2026-11-08"))
        .await
        .unwrap();

    let outcome = poller
        .sync(
            datetime("2026-12-08T07:00:00"),
            &mut StdRng::seed_from_u64(31),
        )
        .await
        .unwrap();

    assert!(
        matches!(outcome, PollOutcome::Baseline { .. }),
        "an earlier browsed week is not scheduled coverage: {outcome:?}"
    );
    assert!(messages.try_recv().is_err());
}

#[tokio::test]
async fn an_unauthorized_browse_pauses_once_like_a_poll_does() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, vec![])),
        Err(SourceError::Unauthorized),
    ]);
    let (mut poller, mut messages) = baseline_poller(source.clone(), vec![]).await;
    let (from, to) = (date("2026-11-30"), date("2026-12-06"));

    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::SessionExpired
    );
    assert!(poller.is_paused());
    assert_eq!(poller.pause_reason(), Some(PauseReason::SessionExpired));
    assert_eq!(messages.try_recv().unwrap(), PollMessage::SessionExpired);
    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Paused {
            reason: PauseReason::SessionExpired
        }
    );
    assert!(messages.try_recv().is_err(), "the expiry is signalled once");
    assert_eq!(
        source.calls(),
        2,
        "a paused poller makes no further request"
    );
    assert!(
        !poller.window_covered(from, to).unwrap(),
        "nothing was stored for the failed window"
    );
}

#[tokio::test]
async fn a_failed_browse_fetch_stores_nothing_and_leaves_the_backoff_alone() {
    let source = FakeSource::with_responses(vec![
        Ok(snapshot(POLL_FROM, POLL_TO, vec![])),
        Err(SourceError::Transient),
        Ok(snapshot("2026-11-30", "2026-12-06", vec![])),
    ]);
    let (mut poller, mut messages) = baseline_poller(source.clone(), vec![]).await;
    let (from, to) = (date("2026-11-30"), date("2026-12-06"));

    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Failed {
            error: SourceError::Transient
        }
    );
    assert!(!poller.window_covered(from, to).unwrap());
    assert!(!poller.is_paused());
    assert!(
        messages.try_recv().is_err(),
        "a browse failure is not a scheduled sync failure"
    );
    assert_eq!(
        poller.load_window(from, to).await.unwrap(),
        WindowOutcome::Fetched,
        "the next visit retries"
    );
}

async fn wait_for_calls(source: &FakeSource, expected: usize) {
    for _ in 0..50 {
        if source.calls() >= expected {
            return;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(source.calls(), expected);
}
