use super::*;
use jiff::civil::{date, datetime};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use std::path::Path;
use studica_core as core;
use studica_core::Cache;

const NOW: DateTime = datetime(2026, 12, 9, 10, 0, 0, 0);
const TEACHER: &str = "TCHR";
const TEACHER_COMMENT: &str = "comment-from-teacher";

/// A Lectica installation in a temporary folder.
struct Install {
    dir: tempfile::TempDir,
    server: LecticaMcp,
}

impl Install {
    /// Nothing synced and no settings file.
    fn empty() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            cache_db: dir.path().join("cache.db"),
            settings_toml: dir.path().join("settings.toml"),
            signed_out_marker: Some(dir.path().join("signed-out")),
        };
        Self {
            server: LecticaMcp::new(paths),
            dir,
        }
    }

    /// One synced week, with the given lines in the settings file.
    fn synced(settings: &str) -> Self {
        let install = Self::empty();
        fill(&Cache::open(install.path("cache.db")).unwrap());
        install.settings(settings);
        install
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn settings(&self, text: &str) {
        std::fs::write(self.path("settings.toml"), text).unwrap();
    }
}

fn lesson(id: &str, start: DateTime) -> core::Lesson {
    core::Lesson {
        id: core::LessonId(id.to_owned()),
        subject: "Matematik A".to_owned(),
        time: core::TimeRange {
            start,
            end: start.saturating_add(Span::new().minutes(90)),
        },
        rooms: vec!["214".to_owned()],
        teachers: vec![TEACHER.to_owned()],
        status: core::LessonStatus::Normal,
        note: None,
        has_homework: false,
    }
}

fn assignment(id: &str, due: DateTime, status: AssignmentStatus) -> core::Assignment {
    core::Assignment {
        id: core::AssignmentId(id.to_owned()),
        class_name: "Dansk A".to_owned(),
        title: id.to_owned(),
        due,
        status,
        grade: (status == AssignmentStatus::Graded).then_some(10),
        has_attachments: false,
    }
}

fn homework(text: &str, due: Option<DateTime>, completed: bool) -> core::Homework {
    core::Homework {
        id: core::HomeworkId(text.to_owned()),
        class_name: "Dansk A".to_owned(),
        text: text.to_owned(),
        completed,
        lesson_id: None,
        due,
    }
}

fn fill(cache: &Cache) {
    let monday = date(2026, 12, 7);
    let shown = lesson("a", datetime(2026, 12, 9, 12, 0, 0, 0));
    cache
        .save_snapshot(&core::ScheduleSnapshot {
            from: monday,
            to: date(2026, 12, 13),
            lessons: vec![shown.clone()],
            calendar_events: vec![core::CalendarEvent {
                id: core::CalendarEventId("event".to_owned()),
                title: "Julefest".to_owned(),
                start_date: date(2026, 12, 11),
                end_date: date(2026, 12, 11),
            }],
            exams: vec![core::Exam {
                id: core::ExamId("exam".to_owned()),
                subject: "Fysik B".to_owned(),
                exam_type: core::ExamType::Exam,
                evaluation_form: core::EvaluationForm::Oral,
                examination_rooms: vec!["A1".to_owned()],
                preparation_rooms: Vec::new(),
                activities: vec![core::ExamActivity {
                    kind: core::ExamActivityKind::Exam,
                    time: core::TimeRange {
                        start: datetime(2026, 12, 12, 9, 0, 0, 0),
                        end: datetime(2026, 12, 12, 9, 30, 0, 0),
                    },
                }],
            }],
        })
        .unwrap();
    let events = [
        core::ScheduleEvent::TeacherChanged {
            lesson: shown.clone(),
            from: vec![TEACHER.to_owned()],
            to: vec![TEACHER.to_owned()],
        },
        core::ScheduleEvent::LessonCancelled { lesson: shown },
    ];
    cache
        .append_events(&events, datetime(2026, 12, 9, 8, 0, 0, 0))
        .unwrap();
    cache
        .save_work(&core::WorkUpdate {
            assignments: vec![
                assignment(
                    "late",
                    datetime(2026, 12, 8, 16, 0, 0, 0),
                    AssignmentStatus::NotHandedIn,
                ),
                assignment(
                    "open",
                    datetime(2026, 12, 11, 16, 0, 0, 0),
                    AssignmentStatus::NotHandedIn,
                ),
                assignment(
                    "graded",
                    datetime(2026, 12, 1, 16, 0, 0, 0),
                    AssignmentStatus::Graded,
                ),
            ],
            homework: vec![
                homework("undated", None, false),
                homework("today", Some(datetime(2026, 12, 9, 8, 0, 0, 0)), false),
                homework("done", Some(datetime(2026, 12, 10, 8, 0, 0, 0)), true),
                homework("yesterday", Some(datetime(2026, 12, 8, 8, 0, 0, 0)), false),
            ],
            statistics: Some(core::StatisticsUpdate {
                absence: core::AbsenceSummary {
                    overall_percent: Some(4.5),
                    overall_hours: None,
                    overall_registrations: 3,
                    overall_partial_registrations: 1,
                    per_subject: Vec::new(),
                },
                grades: vec![core::Grade {
                    class_name: "Dansk A".to_owned(),
                    subject: "Dansk".to_owned(),
                    grade_label: "10".to_owned(),
                    kind: core::GradeKind::Term,
                    exam_type: None,
                    given_at: Some(datetime(2026, 11, 2, 0, 0, 0, 0)),
                    comment: Some(TEACHER_COMMENT.to_owned()),
                    level: Some(core::SubjectLevel::A),
                }],
            }),
        })
        .unwrap();
    cache
        .set_last_successful_sync(datetime(2026, 12, 9, 9, 45, 0, 0))
        .unwrap();
}

/// Whether each tool answers, in listing order.
fn allowed(server: &LecticaMcp) -> [bool; 7] {
    [
        server.schedule(&Default::default(), NOW).is_ok(),
        server.changes(&Default::default(), NOW).is_ok(),
        server.exams(NOW).is_ok(),
        server.assignments(&Default::default(), NOW).is_ok(),
        server.homework(&Default::default(), NOW).is_ok(),
        server.absence(NOW).is_ok(),
        server.grades(NOW).is_ok(),
    ]
}

#[test]
fn nothing_is_shared_until_it_is_turned_on_and_switches_apply_at_once() {
    let install = Install::synced("");
    let server = &install.server;
    assert_eq!(allowed(server), [false; 7], "off by default");
    install.settings("ai_absence = true\nai_grades = true\n");
    assert_eq!(
        allowed(server),
        [false; 7],
        "the categories need the main switch"
    );
    install.settings("ai_access = true\n");
    let basic = [true, true, true, true, true, false, false];
    assert_eq!(allowed(server), basic);
    install.settings("ai_access = true\nai_absence = true\n");
    assert_eq!(allowed(server), [true, true, true, true, true, true, false]);
    install.settings("ai_access = true\nai_grades = true\n");
    assert_eq!(allowed(server), [true, true, true, true, true, false, true]);
    install.settings("ai_access = maybe");
    assert_eq!(allowed(server), [false; 7], "a damaged file grants nothing");
    std::fs::remove_file(install.path("settings.toml")).unwrap();
    assert_eq!(allowed(server), [false; 7], "so does a missing one");
}

#[test]
fn signed_out_unsynced_and_mismatched_caches_say_so() {
    let install = Install::synced("ai_access = true");
    std::fs::write(install.path("signed-out"), b"").unwrap();
    assert!(matches!(
        install.server.exams(NOW),
        Err(ReadError::SignedOut)
    ));

    let install = Install::empty();
    install.settings("ai_access = true");
    assert!(matches!(install.server.exams(NOW), Err(ReadError::NoData)));
    assert!(
        !install.path("cache.db").exists(),
        "asking never creates a cache"
    );
    drop(Cache::open(install.path("cache.db")).unwrap());
    assert!(matches!(install.server.exams(NOW), Err(ReadError::NoData)));

    std::fs::write(install.path("cache.db"), b"not a database, just text").unwrap();
    assert!(matches!(
        install.server.exams(NOW),
        Err(ReadError::Unreadable)
    ));
}

#[test]
fn signing_out_is_not_blocked_by_an_earlier_question() {
    let install = Install::synced("ai_access = true");
    let app = Cache::open(install.path("cache.db")).unwrap();
    install.server.exams(NOW).unwrap();
    app.purge().unwrap();
    assert!(matches!(install.server.exams(NOW), Err(ReadError::NoData)));
}

#[test]
fn the_schedule_defaults_to_a_week_and_marks_unknown_days() {
    let install = Install::synced("ai_access = true");
    let ask = |from: Option<&str>, to: Option<&str>| {
        let params = ScheduleParams {
            from: from.map(str::to_owned),
            to: to.map(str::to_owned),
        };
        install.server.schedule(&params, NOW)
    };
    let week = ask(None, None).unwrap();
    assert_eq!(
        week.period,
        view::DateRange::new(date(2026, 12, 9), date(2026, 12, 15))
    );
    assert_eq!(
        week.not_synced,
        [view::DateRange::new(date(2026, 12, 14), date(2026, 12, 15))]
    );
    assert_eq!(week.lessons.len(), 1);
    assert_eq!(week.lessons[0].start, "2026-12-09T12:00");
    assert_eq!(week.school_events[0].title, "Julefest");
    assert_eq!(week.freshness.last_schedule_sync, "2026-12-09T09:45");

    let known = ask(Some("2026-12-07"), Some("2026-12-13")).unwrap();
    assert!(known.not_synced.is_empty());
    assert!(ask(Some("2026-12-01"), Some("2027-03-02")).is_ok());
    for (from, to) in [
        ("2026-12-01", "2027-03-03"),
        ("2026-12-09", "2026-12-08"),
        ("9 December", "2026-12-10"),
    ] {
        assert!(
            matches!(
                ask(Some(from), Some(to)),
                Err(ReadError::InvalidArgument(_))
            ),
            "{from} to {to}"
        );
    }
}

#[test]
fn gaps_are_what_the_covered_ranges_leave_out() {
    let day = |n| date(2026, 12, n);
    let range = |a, b| view::DateRange::new(day(a), day(b));
    assert_eq!(gaps(day(1), day(9), &[]), [range(1, 9)]);
    assert_eq!(gaps(day(1), day(9), &[(day(1), day(9))]), []);
    assert_eq!(
        gaps(day(1), day(9), &[(day(2), day(3)), (day(5), day(8))]),
        [range(1, 1), range(4, 4), range(9, 9)]
    );
}

#[test]
fn work_shows_what_is_open_unless_asked_for_more() {
    let install = Install::synced("ai_access = true");
    let assignments = |include_finished| {
        let params = AssignmentParams { include_finished };
        install
            .server
            .assignments(&params, NOW)
            .unwrap()
            .assignments
    };
    let open = assignments(false);
    let seen: Vec<_> = open.iter().map(|a| (a.title.as_str(), a.overdue)).collect();
    assert_eq!(seen, [("late", true), ("open", false)]);
    assert_eq!(assignments(true).len(), 3);

    let homework = |include_past| {
        let params = HomeworkParams { include_past };
        let list = install.server.homework(&params, NOW).unwrap().homework;
        list.into_iter().map(|h| h.text).collect::<Vec<_>>()
    };
    assert_eq!(homework(false), ["today", "undated"]);
    assert_eq!(homework(true).len(), 4);
}

#[test]
fn an_assignment_grade_follows_the_grades_switch() {
    let install = Install::synced("ai_access = true");
    let grades = || {
        let params = AssignmentParams {
            include_finished: true,
        };
        let list = install.server.assignments(&params, NOW).unwrap();
        list.assignments
            .iter()
            .filter_map(|a| a.grade)
            .collect::<Vec<_>>()
    };
    assert_eq!(grades(), [0_i64; 0]);
    install.settings("ai_access = true\nai_grades = true\n");
    assert_eq!(grades(), [10]);
}

#[test]
fn changes_are_newest_first_and_limited() {
    let install = Install::synced("ai_access = true");
    let ask = |limit| {
        let params = ChangesParams { limit };
        install.server.changes(&params, NOW).unwrap().changes
    };
    let all = ask(None);
    assert_eq!(all[0].kind, "cancelled");
    assert!(all[0].lesson.cancelled, "even if last seen as normal");
    assert_eq!(all[1].kind, "teacher_changed");
    assert_eq!(ask(Some(1)).len(), 1);
    assert_eq!(ask(Some(0)).len(), 1);
    assert_eq!(ask(Some(usize::MAX)).len(), 2);
}

/// Through the real protocol, with everything turned on.
#[tokio::test]
async fn a_client_sees_read_only_tools_that_leave_teachers_out() {
    let install = Install::synced("ai_access = true\nai_absence = true\nai_grades = true\n");
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let server = install.server.clone();
    let running =
        tokio::spawn(async move { server.serve(server_io).await.unwrap().waiting().await });
    let client = ().serve(client_io).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|tool| tool.name.to_string()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "get_absence",
            "get_assignments",
            "get_exams",
            "get_grades",
            "get_homework",
            "get_schedule",
            "get_schedule_changes",
        ]
    );
    let mut said = String::new();
    for tool in &tools {
        let hints = tool.annotations.as_ref().unwrap();
        assert_eq!(hints.read_only_hint, Some(true), "{}", tool.name);
        let mut arguments = json!({});
        if tool.name == "get_schedule" {
            arguments = json!({"from": "2026-12-07", "to": "2026-12-13"});
        }
        let result = call(&client, &tool.name, arguments).await;
        assert_ne!(result["isError"], json!(true), "{}: {result}", tool.name);
        assert!(result["structuredContent"]["freshness"]["now"].is_string());
        said.push_str(&result.to_string());
    }
    assert!(said.contains("Matematik A") && said.contains("4.5"));
    assert!(!said.contains(TEACHER) && !said.contains(TEACHER_COMMENT));

    install.settings("ai_access = true\n");
    let refused = call(&client, "get_grades", json!({})).await;
    assert_eq!(refused["isError"], json!(true));
    assert!(refused.to_string().contains("Settings > AI assistants"));

    client.cancel().await.unwrap();
    running.await.unwrap().unwrap();
}

async fn call(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    name: &str,
    arguments: Value,
) -> Value {
    let mut request = CallToolRequestParams::new(name.to_owned());
    request.arguments = arguments.as_object().cloned();
    serde_json::to_value(client.call_tool(request).await.unwrap()).unwrap()
}

#[test]
fn errors_never_name_a_local_path() {
    let install = Install::empty();
    install.settings("ai_access = true");
    let error = install.server.exams(NOW).unwrap_err().to_string();
    let folder: &Path = install.dir.path();
    assert!(!error.contains(&*folder.to_string_lossy()), "{error}");
}
