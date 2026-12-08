//! Offline tests for the assignments/homework (Teams work) cache and poller integration.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::VecDeque;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{date, datetime, lesson, snapshot};
use jiff::civil::Date;
use rand::SeedableRng;
use rand::rngs::StdRng;
use studica_core::model::{
    Assignment, AssignmentId, AssignmentStatus, Homework, HomeworkId, LessonId, WorkUpdate,
};
use studica_core::{
    Cache, PollMessage, PollOutcome, Poller, ScheduleSnapshot, ScheduleSource, SourceError,
};
use tokio::sync::mpsc;

fn assignment(id: &str, due: &str) -> Assignment {
    Assignment {
        id: AssignmentId(id.to_owned()),
        class_name: "Matematik A".to_owned(),
        title: "Opgave 1".to_owned(),
        due: datetime(due),
        status: AssignmentStatus::NotHandedIn,
        grade: None,
        has_attachments: false,
    }
}

fn homework(id: &str, lesson_id: Option<&str>, completed: bool) -> Homework {
    Homework {
        id: HomeworkId(id.to_owned()),
        class_name: "Matematik A".to_owned(),
        text: "Læs kapitel 3".to_owned(),
        completed,
        lesson_id: lesson_id.map(|value| LessonId(value.to_owned())),
        due: Some(datetime("2026-12-08T08:00:00")),
    }
}

fn work() -> WorkUpdate {
    WorkUpdate {
        assignments: vec![
            assignment("a-1", "2026-12-10T10:00:00"),
            assignment("a-2", "2026-12-08T10:00:00"),
        ],
        homework: vec![
            homework("h-1", Some("lesson-1"), true),
            homework("h-2", None, false),
        ],
    }
}

// --- cache -------------------------------------------------------------------------

#[test]
fn work_roundtrips_through_the_cache_ordered_by_due() {
    let cache = Cache::open_in_memory().unwrap();
    cache.save_work(&work()).unwrap();
    let assignments = cache.load_assignments().unwrap();
    assert_eq!(
        assignments
            .iter()
            .map(|assignment| assignment.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["a-2", "a-1"],
        "assignments come back ordered by deadline"
    );
    assert_eq!(assignments[1].due, datetime("2026-12-10T10:00:00"));
    let homework = cache.load_homeworks().unwrap();
    assert_eq!(homework.len(), 2);
    let linked = homework
        .iter()
        .find(|entry| entry.id.0 == "h-1")
        .expect("h-1");
    assert_eq!(linked.lesson_id, Some(LessonId("lesson-1".to_owned())));
    assert!(linked.completed);
    let unlinked = homework
        .iter()
        .find(|entry| entry.id.0 == "h-2")
        .expect("h-2");
    assert_eq!(unlinked.lesson_id, None);
}

#[test]
fn saving_work_replaces_the_previous_sync() {
    let cache = Cache::open_in_memory().unwrap();
    cache.save_work(&work()).unwrap();
    cache
        .save_work(&WorkUpdate {
            assignments: vec![assignment("a-3", "2026-12-20T10:00:00")],
            homework: Vec::new(),
        })
        .unwrap();
    let assignments = cache.load_assignments().unwrap();
    assert_eq!(assignments.len(), 1);
    assert_eq!(assignments[0].id.0, "a-3");
    assert!(cache.load_homeworks().unwrap().is_empty());
}

#[test]
fn purge_clears_assignments_and_homework() {
    let cache = Cache::open_in_memory().unwrap();
    cache.save_work(&work()).unwrap();
    cache.purge().unwrap();
    assert!(cache.load_assignments().unwrap().is_empty());
    assert!(cache.load_homeworks().unwrap().is_empty());
}

#[test]
fn migration_from_version_three_adds_the_work_tables() {
    // 0004 (teams work) applies on a database that already carries 0003 (calendar/exams).
    let database = TestDb::new();
    {
        let connection = rusqlite::Connection::open(database.path()).unwrap();
        connection
            .execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        connection
            .execute_batch(include_str!("../migrations/0002_bounded_storage.sql"))
            .unwrap();
        connection
            .execute_batch(include_str!("../migrations/0003_calendar_exams.sql"))
            .unwrap();
        connection.execute_batch("PRAGMA user_version = 3").unwrap();
    }
    let cache = Cache::open(database.path()).unwrap();
    cache.save_work(&work()).unwrap();
    assert_eq!(cache.load_assignments().unwrap().len(), 2);
    assert_eq!(cache.load_homeworks().unwrap().len(), 2);
    let connection = rusqlite::Connection::open(database.path()).unwrap();
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 4, "the migration bumps the tracked schema version");
}

#[test]
fn fresh_database_runs_the_whole_migration_chain() {
    let database = TestDb::new();
    let cache = Cache::open(database.path()).unwrap();
    cache.save_work(&work()).unwrap();
    let connection = rusqlite::Connection::open(database.path()).unwrap();
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        version, 4,
        "a fresh database reaches the latest schema version"
    );
    for table in [
        "lessons",
        "calendar_events",
        "exams",
        "assignments",
        "homeworks",
    ] {
        connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or_else(|error| panic!("{table} exists after the full chain: {error}"));
    }
}

/// A throwaway file-backed database that deletes itself on drop.
struct TestDb {
    path: std::path::PathBuf,
}

impl TestDb {
    fn new() -> Self {
        let sequence = NEXT_DB.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lectica-core-work-test-{}-{sequence}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

static NEXT_DB: AtomicUsize = AtomicUsize::new(0);

// --- poller integration -----------------------------------------------------------

#[derive(Clone, Default)]
struct FakeSource {
    inner: Arc<FakeInner>,
}

#[derive(Default)]
struct FakeInner {
    responses: Mutex<VecDeque<Result<ScheduleSnapshot, SourceError>>>,
    work_responses: Mutex<VecDeque<Result<WorkUpdate, SourceError>>>,
    work_calls: AtomicUsize,
}

impl FakeSource {
    fn with(
        responses: Vec<Result<ScheduleSnapshot, SourceError>>,
        work_responses: Vec<Result<WorkUpdate, SourceError>>,
    ) -> Self {
        Self {
            inner: Arc::new(FakeInner {
                responses: Mutex::new(responses.into()),
                work_responses: Mutex::new(work_responses.into()),
                work_calls: AtomicUsize::new(0),
            }),
        }
    }

    fn work_calls(&self) -> usize {
        self.inner.work_calls.load(Ordering::SeqCst)
    }
}

impl ScheduleSource for FakeSource {
    fn fetch(
        &self,
        _from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        let response = self
            .inner
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(snapshot("2026-12-07", "2026-12-20", Vec::new())));
        async move { response }
    }

    fn fetch_work(
        &self,
        _from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<WorkUpdate, SourceError>> + Send {
        self.inner.work_calls.fetch_add(1, Ordering::SeqCst);
        let response = self
            .inner
            .work_responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(WorkUpdate::default()));
        async move { response }
    }
}

fn now() -> jiff::civil::DateTime {
    datetime("2026-12-07T08:00:00")
}

async fn drain(receiver: &mut mpsc::Receiver<PollMessage>) -> Vec<PollMessage> {
    let mut messages = Vec::new();
    while let Ok(message) = receiver.try_recv() {
        messages.push(message);
    }
    messages
}

#[tokio::test]
async fn microsoft_unauthorized_pauses_work_once_and_keeps_the_schedule_syncing() {
    let cache = Cache::open_in_memory().unwrap();
    let (messages, mut receiver) = mpsc::channel(16);
    let source = FakeSource::with(
        vec![
            Ok(snapshot(
                "2026-12-07",
                "2026-12-20",
                vec![lesson(
                    "lesson-1",
                    "2026-12-07T08:00:00",
                    "2026-12-07T08:45:00",
                )],
            )),
            Ok(snapshot(
                "2026-12-07",
                "2026-12-20",
                vec![lesson(
                    "lesson-1",
                    "2026-12-07T08:00:00",
                    "2026-12-07T08:45:00",
                )],
            )),
        ],
        vec![Err(SourceError::MicrosoftUnauthorized), Ok(work())],
    );
    let mut rng = StdRng::seed_from_u64(7);
    let mut poller = Poller::new(source.clone(), cache, messages);

    let outcome = poller.sync(now(), &mut rng).await.unwrap();
    assert!(matches!(outcome, PollOutcome::Baseline { .. }));
    let messages = drain(&mut receiver).await;
    assert_eq!(
        messages,
        vec![PollMessage::MicrosoftSessionExpired],
        "the first Microsoft 401 signals exactly once"
    );
    assert!(poller.is_work_paused());

    // The schedule keeps syncing while work is paused; no repeat of the expiry message.
    let outcome = poller.sync(now(), &mut rng).await.unwrap();
    assert!(matches!(outcome, PollOutcome::Synced { .. }));
    let messages = drain(&mut receiver).await;
    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, PollMessage::MicrosoftSessionExpired)),
        "no repeat expiry message"
    );
    assert_eq!(
        source.work_calls(),
        1,
        "no work fetch is attempted while paused"
    );

    // Re-authentication re-enables work syncing on the next step.
    poller.resume_work();
    let outcome = poller.sync(now(), &mut rng).await.unwrap();
    assert!(matches!(outcome, PollOutcome::Synced { .. }));
    assert_eq!(poller.cache().load_assignments().unwrap().len(), 2);
    assert_eq!(poller.cache().load_homeworks().unwrap().len(), 2);
}

#[tokio::test]
async fn homework_links_set_the_lesson_homework_flag_and_survive_work_failures() {
    let cache = Cache::open_in_memory().unwrap();
    let (messages, mut receiver) = mpsc::channel(16);
    let source = FakeSource::with(
        vec![
            Ok(snapshot(
                "2026-12-07",
                "2026-12-20",
                vec![
                    lesson("lesson-1", "2026-12-07T08:00:00", "2026-12-07T08:45:00"),
                    lesson("lesson-2", "2026-12-08T08:00:00", "2026-12-08T08:45:00"),
                ],
            )),
            Ok(snapshot(
                "2026-12-07",
                "2026-12-20",
                vec![
                    lesson("lesson-1", "2026-12-07T08:00:00", "2026-12-07T08:45:00"),
                    lesson("lesson-2", "2026-12-08T08:00:00", "2026-12-08T08:45:00"),
                ],
            )),
        ],
        vec![
            Ok(WorkUpdate {
                assignments: Vec::new(),
                homework: vec![homework("h-1", Some("lesson-2"), false)],
            }),
            Err(SourceError::Transient),
        ],
    );
    let mut rng = StdRng::seed_from_u64(11);
    let mut poller = Poller::new(source, cache, messages);

    poller.sync(now(), &mut rng).await.unwrap();
    let flags: Vec<(String, bool)> = poller
        .cache()
        .load_snapshot(date("2026-12-07"), date("2026-12-20"))
        .unwrap()
        .lessons
        .iter()
        .map(|lesson| (lesson.id.0.clone(), lesson.has_homework))
        .collect();
    assert_eq!(
        flags,
        vec![
            ("lesson-1".to_owned(), false),
            ("lesson-2".to_owned(), true)
        ],
        "the linked lesson carries the homework marker"
    );

    // A failed work fetch keeps the previously known markers instead of clearing them.
    poller.sync(now(), &mut rng).await.unwrap();
    let flags: Vec<(String, bool)> = poller
        .cache()
        .load_snapshot(date("2026-12-07"), date("2026-12-20"))
        .unwrap()
        .lessons
        .iter()
        .map(|lesson| (lesson.id.0.clone(), lesson.has_homework))
        .collect();
    assert_eq!(
        flags,
        vec![
            ("lesson-1".to_owned(), false),
            ("lesson-2".to_owned(), true)
        ],
        "markers survive a failed work sync"
    );
    let _ = drain(&mut receiver).await;
}

#[tokio::test]
async fn work_failures_never_fail_or_delay_the_schedule_sync() {
    let cache = Cache::open_in_memory().unwrap();
    let (messages, mut receiver) = mpsc::channel(16);
    let source = FakeSource::with(
        vec![Ok(snapshot(
            "2026-12-07",
            "2026-12-20",
            vec![lesson(
                "lesson-1",
                "2026-12-07T08:00:00",
                "2026-12-07T08:45:00",
            )],
        ))],
        vec![Err(SourceError::Transient)],
    );
    let mut rng = StdRng::seed_from_u64(3);
    let mut poller = Poller::new(source, cache, messages);
    let outcome = poller.sync(now(), &mut rng).await.unwrap();
    assert!(matches!(outcome, PollOutcome::Baseline { .. }));
    assert!(
        drain(&mut receiver).await.is_empty(),
        "a work failure produces no schedule failure message"
    );
}
