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
    AbsenceSummary, Assignment, AssignmentId, AssignmentStatus, Attachment, Grade, GradeKind,
    Homework, HomeworkId, LessonId, StatisticsUpdate, SubjectAbsence, WorkUpdate,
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
        attachments: Vec::new(),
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
        attachments: Vec::new(),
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
        statistics: None,
    }
}

fn statistics() -> StatisticsUpdate {
    StatisticsUpdate {
        absence: AbsenceSummary {
            overall_percent: Some(5.5),
            overall_hours: None,
            overall_registrations: 12,
            overall_partial_registrations: 3,
            per_subject: vec![SubjectAbsence {
                class_name: "1.x".to_owned(),
                subject: "Matematik A".to_owned(),
                percent: Some(7.25),
                hours: Some(12.75),
                registrations: 8,
                partial_registrations: 2,
            }],
        },
        grades: vec![
            Grade {
                class_name: "Matematik A".to_owned(),
                subject: "Matematik".to_owned(),
                grade_label: "12".to_owned(),
                kind: GradeKind::Exam,
                exam_type: Some("EKS".to_owned()),
                given_at: Some(datetime("2026-05-20T00:00:00")),
                comment: Some("Flot indsats".to_owned()),
                level: None,
            },
            Grade {
                class_name: "Dansk A".to_owned(),
                subject: "Dansk".to_owned(),
                grade_label: "10".to_owned(),
                kind: GradeKind::Annual,
                exam_type: Some("STA".to_owned()),
                given_at: None,
                comment: None,
                level: None,
            },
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

fn with_file(mut item: Homework, id: &str, url: &str) -> Homework {
    item.attachments.push(Attachment {
        id: id.to_owned(),
        name: format!("{id}.pdf"),
        url: Some(url.to_owned()),
    });
    item
}

/// Attachment names are cached so the files show offline; their addresses are not (they can
/// grant access to the file), so a cached attachment has no link until a sync brings it back.
#[test]
fn attachment_names_are_cached_but_their_addresses_are_not() {
    let db = TestDb::new();
    let secret = "https://files.example.org/secret-token-123";
    {
        let cache = Cache::open(db.path()).unwrap();
        let mut item = assignment("a-1", "2026-12-10T10:00:00");
        item.attachments.push(Attachment {
            id: "file-a".to_owned(),
            name: "opgave.pdf".to_owned(),
            url: Some(secret.to_owned()),
        });
        cache
            .save_work(&WorkUpdate {
                assignments: vec![item],
                homework: vec![with_file(homework("h-1", None, false), "file-h", secret)],
                statistics: None,
            })
            .unwrap();
        let homework = cache.load_homeworks().unwrap();
        assert_eq!(homework[0].attachments[0].name, "file-h.pdf");
        assert_eq!(homework[0].attachments[0].url, None);
        let assignments = cache.load_assignments().unwrap();
        assert_eq!(assignments[0].attachments[0].id, "file-a");
        assert_eq!(assignments[0].attachments[0].url, None);
    }
    let connection = rusqlite::Connection::open(db.path()).unwrap();
    for table in ["assignments", "homeworks"] {
        let payload: String = connection
            .query_row(&format!("SELECT payload FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(payload.contains(".pdf"), "{table} keeps the file name");
        assert!(
            !payload.contains("secret-token"),
            "{table} stores no address"
        );
    }
}

/// Payloads cached before attachments existed still load, with none.
#[test]
fn work_cached_before_attachments_loads_without_them() {
    let db = TestDb::new();
    Cache::open(db.path()).unwrap();
    let connection = rusqlite::Connection::open(db.path()).unwrap();
    connection
        .execute(
            "INSERT INTO homeworks (homework_id, lesson_id, due_date, payload) VALUES (?1, NULL, NULL, ?2)",
            [
                "h-old",
                r#"{"id":"h-old","class_name":"Dansk A","text":"Læs","completed":false,"lesson_id":null,"due":null}"#,
            ],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO assignments (assignment_id, due_date, payload) VALUES (?1, ?2, ?3)",
            [
                "a-old",
                "2026-12-10T10:00:00",
                r#"{"id":"a-old","class_name":"Dansk A","title":"Opgave","due":"2026-12-10T10:00:00","status":"NotHandedIn","grade":null,"has_attachments":true}"#,
            ],
        )
        .unwrap();
    drop(connection);
    let cache = Cache::open(db.path()).unwrap();
    assert!(cache.load_homeworks().unwrap()[0].attachments.is_empty());
    assert!(cache.load_assignments().unwrap()[0].attachments.is_empty());
}

#[test]
fn saving_work_replaces_the_previous_sync() {
    let cache = Cache::open_in_memory().unwrap();
    cache.save_work(&work()).unwrap();
    cache
        .save_work(&WorkUpdate {
            assignments: vec![assignment("a-3", "2026-12-20T10:00:00")],
            homework: Vec::new(),
            statistics: None,
        })
        .unwrap();
    let assignments = cache.load_assignments().unwrap();
    assert_eq!(assignments.len(), 1);
    assert_eq!(assignments[0].id.0, "a-3");
    assert!(cache.load_homeworks().unwrap().is_empty());
}

#[test]
fn absence_and_grades_roundtrip_through_the_cache() {
    let cache = Cache::open_in_memory().unwrap();
    assert_eq!(
        cache.load_absence().unwrap(),
        None,
        "empty cache has no absence"
    );
    assert!(cache.load_grades().unwrap().is_empty());

    let mut update = work();
    update.statistics = Some(statistics());
    cache.save_work(&update).unwrap();

    let absence = cache.load_absence().unwrap().expect("absence");
    assert_eq!(absence.overall_percent, Some(5.5));
    assert_eq!(absence.overall_hours, None);
    assert_eq!(absence.overall_registrations, 12);
    assert_eq!(absence.overall_partial_registrations, 3);
    assert_eq!(absence.per_subject.len(), 1);
    let subject = &absence.per_subject[0];
    assert_eq!(subject.class_name, "1.x");
    assert_eq!(subject.subject, "Matematik A");
    assert_eq!(subject.percent, Some(7.25));
    assert_eq!(subject.hours, Some(12.75));
    assert_eq!(subject.registrations, 8);
    assert_eq!(subject.partial_registrations, 2);

    let grades = cache.load_grades().unwrap();
    assert_eq!(grades.len(), 2);
    assert_eq!(grades[0].grade_label, "12");
    assert_eq!(grades[0].kind, GradeKind::Exam);
    assert_eq!(grades[0].exam_type.as_deref(), Some("EKS"));
    assert_eq!(grades[0].given_at, Some(datetime("2026-05-20T00:00:00")));
    assert_eq!(grades[0].comment.as_deref(), Some("Flot indsats"));
    assert_eq!(grades[1].given_at, None);
    assert_eq!(grades[1].comment, None);
}

#[test]
fn a_work_sync_without_statistics_keeps_the_cached_absence_and_grades() {
    let cache = Cache::open_in_memory().unwrap();
    let mut update = work();
    update.statistics = Some(statistics());
    cache.save_work(&update).unwrap();

    // A later sync whose statistics call failed carries `statistics: None`.
    cache.save_work(&work()).unwrap();
    assert_eq!(
        cache.load_absence().unwrap(),
        Some(statistics().absence),
        "the cached absence survives a failed statistics call"
    );
    assert_eq!(cache.load_grades().unwrap(), statistics().grades);
}

#[test]
fn saving_statistics_replaces_the_previous_statistics() {
    let cache = Cache::open_in_memory().unwrap();
    let mut first = work();
    first.statistics = Some(statistics());
    cache.save_work(&first).unwrap();

    let mut empty = statistics();
    empty.grades = Vec::new();
    empty.absence.per_subject = Vec::new();
    let mut second = work();
    second.statistics = Some(empty);
    cache.save_work(&second).unwrap();

    assert!(cache.load_grades().unwrap().is_empty());
    let absence = cache.load_absence().unwrap().expect("absence");
    assert!(absence.per_subject.is_empty());
}

#[test]
fn purge_clears_assignments_and_homework() {
    let cache = Cache::open_in_memory().unwrap();
    let mut update = work();
    update.statistics = Some(statistics());
    cache.save_work(&update).unwrap();
    cache.purge().unwrap();
    assert!(cache.load_assignments().unwrap().is_empty());
    assert!(cache.load_homeworks().unwrap().is_empty());
    assert_eq!(cache.load_absence().unwrap(), None);
    assert!(cache.load_grades().unwrap().is_empty());
}

#[test]
fn clear_work_removes_every_teams_artefact_but_keeps_the_schedule() {
    let database = TestDb::new();
    let cache = Cache::open(database.path()).unwrap();
    let journal = database.path().with_extension("db-wal");
    let mut marked = lesson("lesson-1", "2026-12-07T08:00:00", "2026-12-07T08:45:00");
    marked.has_homework = true;
    cache
        .save_snapshot(&snapshot(
            "2026-12-07",
            "2026-12-20",
            vec![
                marked,
                lesson("lesson-2", "2026-12-08T08:00:00", "2026-12-08T08:45:00"),
            ],
        ))
        .unwrap();
    let mut update = work();
    update.statistics = Some(statistics());
    cache.save_work(&update).unwrap();
    assert!(std::fs::metadata(&journal).unwrap().len() > 0);

    cache.clear_work().unwrap();
    assert_eq!(std::fs::metadata(&journal).unwrap().len(), 0);

    assert!(cache.load_assignments().unwrap().is_empty());
    assert!(cache.load_homeworks().unwrap().is_empty());
    assert_eq!(cache.load_absence().unwrap(), None);
    assert!(cache.load_grades().unwrap().is_empty());
    let kept = cache
        .load_snapshot(date("2026-12-07"), date("2026-12-20"))
        .unwrap();
    let ids: Vec<&str> = kept
        .lessons
        .iter()
        .map(|lesson| lesson.id.0.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["lesson-1", "lesson-2"],
        "the schedule itself survives the Teams clear"
    );
    assert!(
        kept.lessons.iter().all(|lesson| !lesson.has_homework),
        "every lesson homework marker is reset"
    );
}

#[test]
fn migration_from_version_three_adds_the_work_tables() {
    // 0004 (teams work) and 0005 (absence/grades) apply on a database that already carries
    // 0003 (calendar/exams).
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
    assert_eq!(
        version, 7,
        "the migration chain bumps the tracked schema version"
    );
}

#[test]
fn migration_from_version_four_adds_the_absence_and_grade_tables() {
    // 0005 (absence/grades) applies on a database that already carries the 0004 teams-work
    // tables, without disturbing them.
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
        connection
            .execute_batch(include_str!("../migrations/0004_teams_work.sql"))
            .unwrap();
        connection.execute_batch("PRAGMA user_version = 4").unwrap();
    }
    let cache = Cache::open(database.path()).unwrap();
    let mut update = work();
    update.statistics = Some(statistics());
    cache.save_work(&update).unwrap();
    assert_eq!(cache.load_assignments().unwrap().len(), 2);
    assert!(cache.load_absence().unwrap().is_some());
    assert_eq!(cache.load_grades().unwrap().len(), 2);
    let connection = rusqlite::Connection::open(database.path()).unwrap();
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 7, "the migration bumps the tracked schema version");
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
        version, 7,
        "a fresh database reaches the latest schema version"
    );
    for table in [
        "lessons",
        "calendar_events",
        "exams",
        "assignments",
        "homeworks",
        "absence_summary",
        "grades",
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
    assert!(!poller.is_work_paused());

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
    assert!(!poller.is_work_paused());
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
                statistics: None,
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

/// The poller keeps the addresses of the latest successful work sync in memory: they fill the
/// attachments loaded from the cache, survive a failed work fetch like the cached work does,
/// are replaced by the next successful one and dropped by `forget_attachment_links`.
#[tokio::test]
async fn the_poller_holds_attachment_links_from_the_latest_work_sync() {
    let cache = Cache::open_in_memory().unwrap();
    let (messages, mut receiver) = mpsc::channel(16);
    let first = "https://files.example.org/first";
    let second = "https://files.example.org/second";
    let source = FakeSource::with(
        Vec::new(),
        vec![
            Ok(WorkUpdate {
                homework: vec![with_file(homework("h-1", None, false), "file-1", first)],
                ..WorkUpdate::default()
            }),
            Err(SourceError::Transient),
            Ok(WorkUpdate {
                homework: vec![with_file(homework("h-1", None, false), "file-1", second)],
                ..WorkUpdate::default()
            }),
        ],
    );
    let mut rng = StdRng::seed_from_u64(5);
    let mut poller = Poller::new(source, cache, messages);
    let link = |poller: &Poller<FakeSource>| {
        let mut homework = poller.cache().load_homeworks().unwrap();
        poller
            .attachment_links()
            .fill(homework.iter_mut().flat_map(|item| &mut item.attachments));
        homework[0].attachments[0].url.clone()
    };

    assert!(poller.attachment_links().is_empty());
    poller.sync(now(), &mut rng).await.unwrap();
    assert_eq!(link(&poller).as_deref(), Some(first));
    poller.sync(now(), &mut rng).await.unwrap();
    assert_eq!(
        link(&poller).as_deref(),
        Some(first),
        "kept across a failure"
    );
    poller.sync(now(), &mut rng).await.unwrap();
    assert_eq!(
        link(&poller).as_deref(),
        Some(second),
        "replaced by the next sync"
    );
    poller.forget_attachment_links();
    assert_eq!(link(&poller), None);
    let _ = drain(&mut receiver).await;
}

#[tokio::test]
async fn homework_markers_do_not_come_back_once_the_work_is_cleared() {
    let cache = Cache::open_in_memory().unwrap();
    let (messages, mut receiver) = mpsc::channel(16);
    let lessons = vec![
        lesson("lesson-1", "2026-12-07T08:00:00", "2026-12-07T08:45:00"),
        lesson("lesson-2", "2026-12-08T08:00:00", "2026-12-08T08:45:00"),
    ];
    let source = FakeSource::with(
        vec![
            Ok(snapshot("2026-12-07", "2026-12-20", lessons.clone())),
            Ok(snapshot("2026-12-07", "2026-12-20", lessons)),
        ],
        vec![
            Ok(WorkUpdate {
                assignments: Vec::new(),
                homework: vec![homework("h-1", Some("lesson-2"), false)],
                statistics: None,
            }),
            Err(SourceError::Transient),
        ],
    );
    let mut rng = StdRng::seed_from_u64(13);
    let mut poller = Poller::new(source, cache, messages);

    poller.sync(now(), &mut rng).await.unwrap();
    let flags = |poller: &Poller<FakeSource>| -> Vec<(String, bool)> {
        poller
            .cache()
            .load_snapshot(date("2026-12-07"), date("2026-12-20"))
            .unwrap()
            .lessons
            .iter()
            .map(|lesson| (lesson.id.0.clone(), lesson.has_homework))
            .collect()
    };
    assert_eq!(
        flags(&poller),
        vec![
            ("lesson-1".to_owned(), false),
            ("lesson-2".to_owned(), true)
        ]
    );

    // Microsoft sign-out clears the work data; the next sync cannot fetch work either.
    poller.cache().clear_work().unwrap();
    poller.sync(now(), &mut rng).await.unwrap();
    assert_eq!(
        flags(&poller),
        vec![
            ("lesson-1".to_owned(), false),
            ("lesson-2".to_owned(), false)
        ],
        "markers cleared with the work data never come back while work is unavailable"
    );
    assert!(poller.cache().load_homeworks().unwrap().is_empty());
    assert!(poller.cache().load_assignments().unwrap().is_empty());
    let _ = drain(&mut receiver).await;
}

#[tokio::test]
async fn stale_cached_homework_markers_are_not_reused_without_homework_rows() {
    // A cache where the lesson markers survived a disconnect that only cleared the work tables
    // (the pre-fix behaviour) must not have those markers re-applied on the next sync.
    let cache = Cache::open_in_memory().unwrap();
    let mut stale = lesson("lesson-1", "2026-12-07T08:00:00", "2026-12-07T08:45:00");
    stale.has_homework = true;
    cache
        .save_snapshot(&snapshot("2026-12-07", "2026-12-20", vec![stale]))
        .unwrap();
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
        vec![Err(SourceError::MicrosoftUnauthorized)],
    );
    let mut rng = StdRng::seed_from_u64(17);
    let mut poller = Poller::new(source, cache, messages);

    poller.sync(now(), &mut rng).await.unwrap();
    let snapshot = poller
        .cache()
        .load_snapshot(date("2026-12-07"), date("2026-12-20"))
        .unwrap();
    assert!(
        !snapshot.lessons[0].has_homework,
        "a stale marker with no homework row behind it is not reused"
    );
    let _ = drain(&mut receiver).await;
}

#[tokio::test]
async fn the_poller_persists_statistics_with_the_work_sync() {
    let cache = Cache::open_in_memory().unwrap();
    let (messages, mut receiver) = mpsc::channel(16);
    let mut update = work();
    update.statistics = Some(statistics());
    let source = FakeSource::with(
        vec![Ok(snapshot("2026-12-07", "2026-12-20", Vec::new()))],
        vec![Ok(update)],
    );
    let mut rng = StdRng::seed_from_u64(5);
    let mut poller = Poller::new(source, cache, messages);
    poller.sync(now(), &mut rng).await.unwrap();
    assert!(poller.cache().load_absence().unwrap().is_some());
    assert_eq!(poller.cache().load_grades().unwrap().len(), 2);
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
