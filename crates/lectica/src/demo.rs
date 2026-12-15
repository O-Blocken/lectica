//! Obviously fake demo data that drives the UI until the Studica API is mapped: one school week
//! in the shape of `studica_core::model` and a change log exercising every `ScheduleEvent`
//! variant. (The sign-in demo's fake MitID flow lives in `ui::login_flow`.) Subjects are generic, teachers are three-letter
//! initials, and no real names appear anywhere.

use crate::app::ChangeEntry;
use crate::timeline;
use jiff::Span;
use jiff::civil::{Date, DateTime, datetime};
use studica_core::model::{
    AbsenceSummary, Assignment, AssignmentId, AssignmentStatus, Attachment, CalendarEvent,
    CalendarEventId, EvaluationForm, Exam, ExamActivity, ExamActivityKind, ExamId, ExamType, Grade,
    GradeKind, Homework, HomeworkId, Lesson, LessonId, LessonStatus, ScheduleEvent,
    ScheduleSnapshot, StatisticsUpdate, SubjectAbsence, SubjectLevel, TimeRange, WorkUpdate,
};

/// The fixed "now" of every headless snapshot: Wednesday of ISO week 50, mid-morning, so the
/// 10:05 Matematik A lesson is the current one.
pub fn fixed_now() -> DateTime {
    datetime(2026, 12, 9, 10, 20, 0, 0)
}

/// Monday of the week [`fixed_now`] falls in.
#[cfg(test)]
pub fn fixed_monday() -> Date {
    jiff::civil::date(2026, 12, 7)
}

/// A demo week plus the changes that "were detected" in the days before `now`.
pub struct Demo {
    pub snapshot: ScheduleSnapshot,
    pub changes: Vec<ChangeEntry>,
}

/// The four module slots of the demo school day.
const MODULES: [((i8, i8), (i8, i8)); 4] = [
    ((8, 15), (9, 45)),
    ((10, 5), (11, 35)),
    ((12, 10), (13, 40)),
    ((13, 55), (15, 25)),
];

struct Spec {
    day: i32,
    module: usize,
    subject: &'static str,
    room: &'static str,
    teacher: &'static str,
    note: Option<&'static str>,
    homework: bool,
}

const fn spec(
    day: i32,
    module: usize,
    subject: &'static str,
    room: &'static str,
    teacher: &'static str,
) -> Spec {
    Spec {
        day,
        module,
        subject,
        room,
        teacher,
        note: None,
        homework: false,
    }
}

impl Spec {
    const fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }
    const fn homework(mut self) -> Self {
        self.homework = true;
        self
    }
}

fn at(day: Date, (h, m): (i8, i8)) -> DateTime {
    day.at(h, m, 0, 0)
}

fn shift(day: Date, days: i32) -> Date {
    day.checked_add(Span::new().days(days)).unwrap_or(day)
}

pub fn lesson_id(day: i32, module: usize) -> LessonId {
    LessonId(format!("demo-{day}-{module}"))
}

fn lesson_from(monday: Date, s: &Spec) -> Lesson {
    let day = shift(monday, s.day);
    let (start, end) = MODULES.get(s.module).copied().unwrap_or(MODULES[0]);
    Lesson {
        id: lesson_id(s.day, s.module),
        subject: s.subject.to_owned(),
        time: TimeRange::new(at(day, start), at(day, end)),
        rooms: vec![s.room.to_owned()],
        teachers: vec![s.teacher.to_owned()],
        status: LessonStatus::Normal,
        note: s.note.map(str::to_owned),
        has_homework: s.homework,
    }
}

fn ago(now: DateTime, minutes: i64) -> DateTime {
    now.checked_sub(Span::new().minutes(minutes)).unwrap_or(now)
}

/// When the demo school week's last lesson ends: Friday 13:40, the last module slot.
fn week_end(monday: Date) -> DateTime {
    at(shift(monday, 4), (13, 40))
}

/// Monday of the demo week whose lessons are still ahead of `now`.
///
/// The demo school week runs Monday to Friday and ends at [`week_end`]; from Friday afternoon
/// through the weekend the next week's lessons are used instead, so demo data always has
/// upcoming lessons whatever the wall clock says and demo-driven tests do not depend on when
/// they run.
pub fn monday_for(now: DateTime) -> Date {
    let monday = timeline::week_start(timeline::school_day(now.date()));
    if now >= week_end(monday) {
        shift(monday, 7)
    } else {
        monday
    }
}

/// A synthetic attachment whose address points at the reserved `example.org` domain.
fn demo_file(item: &str, index: usize, name: &str) -> Attachment {
    Attachment {
        id: format!("{item}#{index}"),
        name: name.to_owned(),
        url: Some(format!("https://example.org/lectica-demo/{item}/{index}")),
    }
}

/// Synthetic Teams work around the demo week starting at `monday`: hand-ins in every status
/// and homework linked to the demo lessons that carry the homework marker. Relative to the
/// demo week so every group of the Assignments view (overdue, today, this week, upcoming, done)
/// has something at the fixed demo "now" (Wednesday 10:20). `_now` keeps the signature aligned
/// with [`build`].
pub fn work(monday: Date, _now: DateTime) -> WorkUpdate {
    let due = |day: i32, h: i8, m: i8| at(shift(monday, day), (h, m));
    let assignment = |id: &str,
                      class: &str,
                      title: &str,
                      due: DateTime,
                      status: AssignmentStatus,
                      grade: Option<i64>,
                      attachments: bool| Assignment {
        id: AssignmentId(id.to_owned()),
        class_name: class.to_owned(),
        title: title.to_owned(),
        due,
        status,
        grade,
        attachments: if attachments {
            vec![demo_file(id, 0, "Opgavebeskrivelse.pdf")]
        } else {
            Vec::new()
        },
    };
    let homework = |id: &str,
                    class: &str,
                    text: &str,
                    completed: bool,
                    lesson: Option<LessonId>,
                    due: Option<DateTime>| Homework {
        id: HomeworkId(id.to_owned()),
        class_name: class.to_owned(),
        text: text.to_owned(),
        completed,
        lesson_id: lesson,
        due,
        attachments: match id {
            "demo-h-1" => vec![demo_file(id, 0, "Opgaver kapitel 3.pdf")],
            "demo-h-3" => vec![
                demo_file(id, 0, "Forsøgsvejledning – pendul.pdf"),
                demo_file(id, 1, "Måleskema.xlsx"),
            ],
            _ => Vec::new(),
        },
    };
    use AssignmentStatus::{Graded, HandedIn, Late, NotHandedIn};
    WorkUpdate {
        assignments: vec![
            assignment(
                "demo-a-1",
                "Dansk A",
                "Novelleanalyse: tema og virkemidler",
                due(0, 16, 0),
                NotHandedIn,
                None,
                true,
            ),
            assignment(
                "demo-a-2",
                "Matematik A",
                "Aflevering 4: differentialregning",
                due(2, 14, 0),
                NotHandedIn,
                None,
                true,
            ),
            assignment(
                "demo-a-3",
                "Fysik B",
                "Journal: pendulforsøg",
                due(4, 12, 0),
                HandedIn,
                None,
                false,
            ),
            assignment(
                "demo-a-4",
                "Historie B",
                "Synopsis: den kolde krig, udkast",
                due(8, 12, 0),
                NotHandedIn,
                None,
                true,
            ),
            assignment(
                "demo-a-5",
                "Dansk A",
                "Læsereflektion: romanuddrag",
                due(10, 23, 59),
                NotHandedIn,
                None,
                false,
            ),
            assignment(
                "demo-a-6",
                "Engelsk B",
                "Essay: the climate debate",
                due(-3, 12, 0),
                Graded,
                Some(10),
                false,
            ),
            assignment(
                "demo-a-7",
                "Kemi C",
                "Rapport: syretitrering",
                due(-4, 16, 0),
                Late,
                None,
                true,
            ),
        ],
        homework: vec![
            homework(
                "demo-h-1",
                "Matematik A",
                "Opgave 3.4–3.9",
                false,
                Some(lesson_id(0, 1)),
                Some(due(0, 10, 5)),
            ),
            homework(
                "demo-h-2",
                "Matematik A",
                "Opgave 4.12–4.18. Medbring lommeregner.",
                true,
                Some(lesson_id(2, 1)),
                Some(due(2, 10, 5)),
            ),
            homework(
                "demo-h-3",
                "Fysik B",
                "Læs side 112–118 og forbered forsøget med pendulet.",
                false,
                Some(lesson_id(2, 2)),
                Some(due(2, 12, 10)),
            ),
            homework(
                "demo-h-4",
                "Matematik A",
                "Lav opgave 5.3 og læs afsnit 5.4.",
                false,
                Some(lesson_id(3, 3)),
                Some(due(3, 13, 55)),
            ),
            homework(
                "demo-h-5",
                "Engelsk B",
                "Read chapter 6 and note five key words.",
                false,
                None,
                Some(due(7, 8, 15)),
            ),
            homework(
                "demo-h-6",
                "Dansk A",
                "Skriv et resumé af novellen.",
                true,
                None,
                None,
            ),
            homework(
                "demo-h-7",
                "Historie B",
                "Forbered en kort fremlæggelse af kilderne.",
                false,
                None,
                None,
            ),
        ],
        statistics: Some(statistics(monday)),
    }
}

/// Synthetic absence and grades for the Absence & grades view, dated relative to the demo week
/// starting at `monday`. The figures are invented: two subjects sit above the 10 % line while
/// the total stays below it, one subject has no percentage or hours at all (the "–" case), and
/// every grade kind plus an empty label and an unmapped code appear in the histories.
pub fn statistics(monday: Date) -> StatisticsUpdate {
    let subject = |name: &str, percent: Option<f64>, hours: Option<f64>, full: i64, part: i64| {
        SubjectAbsence {
            class_name: name.to_owned(),
            subject: name.to_owned(),
            percent,
            hours,
            registrations: full,
            partial_registrations: part,
        }
    };
    let grade = |name: &str,
                 label: &str,
                 kind: GradeKind,
                 code: Option<&str>,
                 days_back: i32,
                 comment: Option<&str>| Grade {
        class_name: name.to_owned(),
        subject: name.to_owned(),
        grade_label: label.to_owned(),
        kind,
        exam_type: code.map(str::to_owned),
        given_at: Some(shift(monday, -days_back).at(0, 0, 0, 0)),
        comment: comment.map(str::to_owned),
        level: SubjectLevel::from_subject_name(name),
    };
    use GradeKind::{Annual, Exam as ExamGrade, Other, Term};
    StatisticsUpdate {
        absence: AbsenceSummary {
            overall_percent: Some(8.1),
            overall_hours: None,
            overall_registrations: 14,
            overall_partial_registrations: 5,
            per_subject: vec![
                subject("Dansk A", Some(7.5), Some(6.0), 3, 1),
                subject("Matematik A", Some(12.4), Some(9.5), 5, 2),
                subject("Engelsk B", Some(3.2), Some(2.25), 1, 0),
                subject("Kemi C", Some(14.8), Some(7.0), 3, 1),
                subject("Fysik B", Some(5.0), Some(3.75), 2, 1),
                subject("Historie B", Some(0.0), Some(0.0), 0, 0),
                subject("Idræt C", None, None, 0, 0),
            ],
        },
        grades: vec![
            grade("Matematik A", "7", Term, Some("GST"), 52, None),
            grade(
                "Matematik A",
                "10",
                Term,
                Some("GST"),
                3,
                Some("God fremgang i algebra. Øv gerne flere opgaver uden hjælpemidler."),
            ),
            grade(
                "Matematik A",
                "10",
                ExamGrade,
                Some("EKS"),
                178,
                Some("Mundtlig prøve i andet semester."),
            ),
            grade(
                "Dansk A",
                "12",
                Term,
                Some("GST"),
                19,
                Some("Meget sikker analyse og et stærkt sprog."),
            ),
            grade("Dansk A", "7", Term, Some("GST"), 67, None),
            grade("Dansk A", "10", Annual, Some("STA"), 170, None),
            grade("Engelsk B", "10", Term, Some("GST"), 12, None),
            grade(
                "Fysik B",
                "4",
                Term,
                Some("GST"),
                26,
                Some("Øv opstilling af forsøgsrapporter."),
            ),
            grade("Historie B", "02", Term, Some("GST"), 33, None),
            grade("Kemi C", "7", Term, Some("GST"), 40, None),
            grade(
                "Kemi C",
                "",
                Other,
                Some("IPR"),
                82,
                Some("Journal afleveret til tiden."),
            ),
        ],
    }
}

/// Builds the demo week starting at `monday`, with change timestamps measured back from `now`.
pub fn build(monday: Date, now: DateTime) -> Demo {
    let specs = [
        // Monday
        spec(0, 0, "Dansk A", "A101", "KLM").note("Medbring novellen udskrevet."),
        spec(0, 1, "Matematik A", "214", "ABC").homework(),
        spec(0, 2, "Engelsk B", "B12", "GHI"),
        spec(0, 3, "Kemi C", "Lab 2", "JKL"),
        // Tuesday
        spec(1, 0, "Fysik B", "Lab 2", "DEF"),
        spec(1, 1, "Historie B", "112", "MNO"),
        spec(1, 2, "Matematik A", "214", "ABC"),
        // Wednesday
        spec(2, 0, "Dansk A", "A101", "KLM"),
        spec(2, 1, "Matematik A", "214", "ABC")
            .note("Opgave 4.12–4.18. Medbring lommeregner.")
            .homework(),
        spec(2, 2, "Fysik B", "C04", "DEF")
            .note("Forsøg: pendul. Husk kittel.")
            .homework(),
        spec(2, 3, "Idræt C", "Hal 1", "PQR"),
        // Thursday
        spec(3, 0, "Engelsk B", "B12", "GHI"),
        spec(3, 1, "Kemi C", "Lab 2", "JKL"),
        spec(3, 2, "Dansk A", "A101", "KLM"),
        spec(3, 3, "Matematik A", "214", "ABC")
            .note("Ekstra modul før prøven.")
            .homework(),
        // Friday
        spec(4, 0, "Fysik B", "Lab 2", "DEF"),
        spec(4, 1, "Historie B", "112", "STU"),
        spec(4, 2, "Kemi C", "Lab 2", "JKL"),
    ];
    let mut lessons: Vec<Lesson> = specs.iter().map(|s| lesson_from(monday, s)).collect();

    // Tuesday's English lesson starts 15 minutes late; Thursday's Kemi C is cancelled.
    let tue_english = Lesson {
        id: lesson_id(1, 3),
        subject: "Engelsk B".to_owned(),
        time: TimeRange::new(
            at(shift(monday, 1), (14, 10)),
            at(shift(monday, 1), (15, 40)),
        ),
        rooms: vec!["B12".to_owned()],
        teachers: vec!["GHI".to_owned()],
        status: LessonStatus::Normal,
        note: None,
        has_homework: false,
    };
    lessons.push(tue_english);
    for l in &mut lessons {
        if l.id == lesson_id(3, 1) {
            l.status = LessonStatus::Cancelled;
        }
    }
    lessons.sort_by(|a, b| a.time.start.cmp(&b.time.start).then(a.id.cmp(&b.id)));

    let find = |day: i32, module: usize| -> Option<Lesson> {
        let id = lesson_id(day, module);
        lessons.iter().find(|l| l.id == id).cloned()
    };
    let entry = |minutes_ago: i64, event: Option<ScheduleEvent>| {
        event.map(|event| ChangeEntry {
            detected_at: ago(now, minutes_ago),
            event,
            seen: false,
        })
    };
    let strings = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();

    let changes: Vec<ChangeEntry> = [
        entry(
            138,
            find(2, 2).map(|lesson| ScheduleEvent::RoomChanged {
                lesson,
                from: strings(&["B12"]),
                to: strings(&["C04"]),
            }),
        ),
        entry(
            138,
            find(2, 2).map(|lesson| ScheduleEvent::NoteUpdated {
                lesson,
                from: None,
                to: Some("Forsøg: pendul. Husk kittel.".to_owned()),
            }),
        ),
        entry(
            1053,
            find(3, 1).map(|lesson| ScheduleEvent::LessonCancelled { lesson }),
        ),
        entry(
            1053,
            find(3, 3).map(|lesson| ScheduleEvent::LessonAdded { lesson }),
        ),
        entry(
            1053,
            find(2, 1).map(|lesson| ScheduleEvent::NoteUpdated {
                lesson,
                from: Some("Opgave 4.12–4.15.".to_owned()),
                to: Some("Opgave 4.12–4.18. Medbring lommeregner.".to_owned()),
            }),
        ),
        entry(
            2590,
            find(1, 3).map(|lesson| ScheduleEvent::TimeShifted {
                from: TimeRange::new(
                    at(shift(monday, 1), MODULES[3].0),
                    at(shift(monday, 1), MODULES[3].1),
                ),
                to: lesson.time,
                lesson,
            }),
        ),
        entry(
            2760,
            find(4, 1).map(|lesson| ScheduleEvent::TeacherChanged {
                lesson,
                from: strings(&["MNO"]),
                to: strings(&["STU"]),
            }),
        ),
        entry(
            3015,
            find(0, 0).map(|lesson| ScheduleEvent::NoteUpdated {
                lesson,
                from: None,
                to: Some("Medbring novellen udskrevet.".to_owned()),
            }),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();

    // One school calendar event and one published exam, so the schedule's parallel lists have
    // demo content for the UI to render.
    let calendar_events = vec![CalendarEvent {
        id: CalendarEventId("demo-cal-1".to_owned()),
        title: "Projektuge".to_owned(),
        start_date: shift(monday, 2),
        end_date: shift(monday, 3),
    }];
    let exams = vec![
        Exam {
            id: ExamId("demo-exam-1".to_owned()),
            subject: "Matematik A".to_owned(),
            exam_type: ExamType::Exam,
            evaluation_form: EvaluationForm::Written,
            examination_rooms: vec!["214".to_owned()],
            preparation_rooms: vec!["112".to_owned()],
            activities: vec![
                ExamActivity {
                    kind: ExamActivityKind::Exam,
                    time: TimeRange::new(
                        at(shift(monday, 3), (13, 55)),
                        at(shift(monday, 3), (15, 25)),
                    ),
                },
                ExamActivity {
                    kind: ExamActivityKind::Exam,
                    time: TimeRange::new(
                        at(shift(monday, 4), (8, 15)),
                        at(shift(monday, 4), (8, 45)),
                    ),
                },
            ],
        },
        Exam {
            id: ExamId("demo-exam-2".to_owned()),
            subject: "Engelsk B".to_owned(),
            exam_type: ExamType::InternalTest,
            evaluation_form: EvaluationForm::Oral,
            examination_rooms: vec!["B12".to_owned()],
            preparation_rooms: Vec::new(),
            activities: vec![ExamActivity {
                kind: ExamActivityKind::Exam,
                time: TimeRange::new(
                    at(shift(monday, 4), (10, 0)),
                    at(shift(monday, 4), (10, 30)),
                ),
            }],
        },
    ];

    Demo {
        snapshot: ScheduleSnapshot {
            from: monday,
            to: shift(monday, 4),
            lessons,
            calendar_events,
            exams,
        },
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studica_core::model::Priority;

    #[test]
    fn demo_week_exercises_every_event_variant() {
        let demo = build(fixed_monday(), fixed_now());
        let mut seen = [false; 6];
        for c in &demo.changes {
            let i = match c.event {
                ScheduleEvent::LessonCancelled { .. } => 0,
                ScheduleEvent::RoomChanged { .. } => 1,
                ScheduleEvent::TimeShifted { .. } => 2,
                ScheduleEvent::LessonAdded { .. } => 3,
                ScheduleEvent::TeacherChanged { .. } => 4,
                ScheduleEvent::NoteUpdated { .. } => 5,
            };
            seen[i] = true;
        }
        assert!(seen.iter().all(|s| *s), "every variant is demoed: {seen:?}");
        assert!(
            demo.changes
                .iter()
                .any(|c| c.event.priority() == Priority::Low)
        );
        assert!(
            demo.changes
                .windows(2)
                .all(|w| w[0].detected_at >= w[1].detected_at),
            "newest first"
        );
    }

    #[test]
    fn demo_week_rolls_forward_once_this_one_has_no_lessons_left() {
        let wednesday = datetime(2026, 12, 9, 10, 20, 0, 0);
        assert_eq!(monday_for(wednesday), fixed_monday());
        let monday_morning = datetime(2026, 12, 7, 8, 0, 0, 0);
        assert_eq!(monday_for(monday_morning), fixed_monday());
        // The last demo lesson ends Friday 13:40; after that the next week carries the
        // future lessons demo mutations and toasts need.
        let friday_late = datetime(2026, 12, 11, 15, 0, 0, 0);
        assert_eq!(monday_for(friday_late), jiff::civil::date(2026, 12, 14));
        let saturday = datetime(2026, 12, 12, 9, 0, 0, 0);
        assert_eq!(monday_for(saturday), jiff::civil::date(2026, 12, 14));
        let sunday = datetime(2026, 12, 13, 22, 0, 0, 0);
        assert_eq!(monday_for(sunday), jiff::civil::date(2026, 12, 14));
    }

    #[test]
    fn demo_lessons_stay_inside_the_week_and_never_overlap() {
        let demo = build(fixed_monday(), fixed_now());
        let snap = &demo.snapshot;
        assert!(
            snap.lessons
                .iter()
                .all(|l| l.time.date() >= snap.from && l.time.date() <= snap.to)
        );
        for pair in snap.lessons.windows(2) {
            if pair[0].time.date() == pair[1].time.date() {
                assert!(pair[0].time.end <= pair[1].time.start, "{pair:?}");
            }
        }
        assert!(
            snap.lessons
                .iter()
                .any(|l| l.time.start <= fixed_now() && fixed_now() < l.time.end)
        );
    }
}
