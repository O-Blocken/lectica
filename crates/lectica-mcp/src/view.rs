//! The JSON an assistant receives. Built field by field from the domain model, so a field added
//! there is not shared until someone adds it here.
//!
//! Left out on purpose: teacher initials, teacher comments on grades and every internal id.

use jiff::civil::{Date, DateTime};
use schemars::JsonSchema;
use serde::Serialize;
use studica_core as core;

/// When the answer was read and how old the data is. All times are Danish local time.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Freshness {
    pub now: String,
    /// The last successful schedule sync. Assignments, homework, absence and grades sync
    /// separately and can be older than this.
    pub last_schedule_sync: String,
}

impl Freshness {
    pub fn new(now: DateTime, last_sync: DateTime) -> Self {
        Self {
            now: minute(now),
            last_schedule_sync: minute(last_sync),
        }
    }
}

/// An inclusive range of dates (YYYY-MM-DD).
#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct DateRange {
    pub from: String,
    pub to: String,
}

impl DateRange {
    pub fn new(from: Date, to: Date) -> Self {
        Self {
            from: from.to_string(),
            to: to.to_string(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Schedule {
    pub freshness: Freshness,
    pub period: DateRange,
    /// Dates Lectica has not fetched. No lessons there means unknown, not free.
    pub not_synced: Vec<DateRange>,
    pub lessons: Vec<Lesson>,
    pub school_events: Vec<SchoolEvent>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Lesson {
    pub subject: String,
    pub start: String,
    pub end: String,
    pub rooms: Vec<String>,
    pub cancelled: bool,
    pub has_homework: bool,
    /// Written by a teacher.
    pub note: Option<String>,
}

impl From<core::Lesson> for Lesson {
    fn from(lesson: core::Lesson) -> Self {
        Self {
            cancelled: lesson.is_cancelled(),
            subject: lesson.subject,
            start: minute(lesson.time.start),
            end: minute(lesson.time.end),
            rooms: lesson.rooms,
            has_homework: lesson.has_homework,
            note: lesson.note,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SchoolEvent {
    pub title: String,
    pub first_day: String,
    pub last_day: String,
}

impl From<core::CalendarEvent> for SchoolEvent {
    fn from(event: core::CalendarEvent) -> Self {
        Self {
            title: event.title,
            first_day: event.start_date.to_string(),
            last_day: event.end_date.to_string(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Changes {
    pub freshness: Freshness,
    /// Newest first.
    pub changes: Vec<Change>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Change {
    pub detected_at: String,
    /// cancelled, room_changed, moved, added, teacher_changed or note_changed.
    pub kind: &'static str,
    /// The lesson as it was after this change.
    pub lesson: Lesson,
    /// The value before the change: rooms, start time or note.
    pub before: Option<String>,
}

impl From<core::ChangeLogEntry> for Change {
    fn from(entry: core::ChangeLogEntry) -> Self {
        use core::ScheduleEvent as Event;
        let (kind, lesson, before) = match entry.event {
            // A lesson that vanished from the schedule is stored as it last was.
            Event::LessonCancelled { mut lesson } => {
                lesson.status = core::LessonStatus::Cancelled;
                ("cancelled", lesson, None)
            }
            Event::RoomChanged { lesson, from, .. } => {
                ("room_changed", lesson, Some(from.join(", ")))
            }
            Event::TimeShifted { lesson, from, .. } => ("moved", lesson, Some(minute(from.start))),
            Event::LessonAdded { lesson } => ("added", lesson, None),
            Event::TeacherChanged { lesson, .. } => ("teacher_changed", lesson, None),
            Event::NoteUpdated { lesson, from, .. } => ("note_changed", lesson, from),
        };
        Self {
            detected_at: minute(entry.detected_at),
            kind,
            lesson: lesson.into(),
            before,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Exams {
    pub freshness: Freshness,
    pub exams: Vec<Exam>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Exam {
    /// Empty when Studica did not say which subject.
    pub subject: String,
    /// exam, internal_test or unknown.
    pub kind: &'static str,
    /// oral, written or unknown.
    pub form: &'static str,
    pub rooms: Vec<String>,
    pub preparation_rooms: Vec<String>,
    pub times: Vec<ExamTime>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExamTime {
    /// False for another activity of the exam, such as preparation.
    pub is_exam: bool,
    pub start: String,
    pub end: String,
}

impl From<core::Exam> for Exam {
    fn from(exam: core::Exam) -> Self {
        Self {
            subject: exam.subject,
            kind: match exam.exam_type {
                core::ExamType::Exam => "exam",
                core::ExamType::InternalTest => "internal_test",
                core::ExamType::Unknown => "unknown",
            },
            form: match exam.evaluation_form {
                core::EvaluationForm::Oral => "oral",
                core::EvaluationForm::Written => "written",
                core::EvaluationForm::Unknown => "unknown",
            },
            rooms: exam.examination_rooms,
            preparation_rooms: exam.preparation_rooms,
            times: exam
                .activities
                .into_iter()
                .map(|activity| ExamTime {
                    is_exam: activity.kind == core::ExamActivityKind::Exam,
                    start: minute(activity.time.start),
                    end: minute(activity.time.end),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Assignments {
    pub freshness: Freshness,
    /// Earliest deadline first.
    pub assignments: Vec<Assignment>,
    /// Set when Lectica has no assignments at all.
    pub notice: Option<&'static str>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Assignment {
    pub class: String,
    pub title: String,
    pub due: String,
    /// not_handed_in, handed_in, handed_in_late or graded.
    pub status: &'static str,
    pub overdue: bool,
    pub has_attachments: bool,
    /// Only present when the student shares grades.
    pub grade: Option<i64>,
}

impl Assignment {
    pub fn new(assignment: core::Assignment, now: DateTime, share_grade: bool) -> Self {
        use core::AssignmentStatus as Status;
        Self {
            class: assignment.class_name,
            title: assignment.title,
            due: minute(assignment.due),
            status: match assignment.status {
                Status::NotHandedIn => "not_handed_in",
                Status::HandedIn => "handed_in",
                Status::Late => "handed_in_late",
                Status::Graded => "graded",
            },
            overdue: assignment.status == Status::NotHandedIn && assignment.due < now,
            has_attachments: assignment.has_attachments,
            grade: assignment.grade.filter(|_| share_grade),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct HomeworkList {
    pub freshness: Freshness,
    pub homework: Vec<Homework>,
    /// Set when Lectica has no homework at all.
    pub notice: Option<&'static str>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Homework {
    pub class: String,
    /// Written by a teacher.
    pub text: String,
    pub due: Option<String>,
    pub completed: bool,
}

impl From<core::Homework> for Homework {
    fn from(homework: core::Homework) -> Self {
        Self {
            class: homework.class_name,
            text: homework.text,
            due: homework.due.map(minute),
            completed: homework.completed,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Absence {
    pub freshness: Freshness,
    /// 0 to 100; null when Studica reports none.
    pub total_percent: Option<f64>,
    pub full_absences: i64,
    pub partial_absences: i64,
    pub subjects: Vec<SubjectAbsence>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SubjectAbsence {
    pub class: String,
    pub subject: String,
    pub percent: Option<f64>,
    pub hours: Option<f64>,
    pub full_absences: i64,
    pub partial_absences: i64,
}

impl Absence {
    pub fn new(freshness: Freshness, summary: core::AbsenceSummary) -> Self {
        Self {
            freshness,
            total_percent: summary.overall_percent,
            full_absences: summary.overall_registrations,
            partial_absences: summary.overall_partial_registrations,
            subjects: summary
                .per_subject
                .into_iter()
                .map(|subject| SubjectAbsence {
                    class: subject.class_name,
                    subject: subject.subject,
                    percent: subject.percent,
                    hours: subject.hours,
                    full_absences: subject.registrations,
                    partial_absences: subject.partial_registrations,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Grades {
    pub freshness: Freshness,
    pub grades: Vec<Grade>,
    /// Set when Lectica has no grades at all.
    pub notice: Option<&'static str>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Grade {
    pub subject: String,
    /// A, B or C when known.
    pub level: Option<&'static str>,
    /// As Studica writes it, on the Danish 7-step scale.
    pub grade: String,
    /// term, annual, exam or other.
    pub kind: &'static str,
    pub date: Option<String>,
}

impl From<core::Grade> for Grade {
    fn from(grade: core::Grade) -> Self {
        Self {
            subject: grade.subject,
            level: grade.level.map(|level| match level {
                core::SubjectLevel::A => "A",
                core::SubjectLevel::B => "B",
                core::SubjectLevel::C => "C",
            }),
            grade: grade.grade_label,
            kind: match grade.kind {
                core::GradeKind::Term => "term",
                core::GradeKind::Annual => "annual",
                core::GradeKind::Exam => "exam",
                core::GradeKind::Other => "other",
            },
            date: grade.given_at.map(|at| at.date().to_string()),
        }
    }
}

/// `2026-12-07T08:15`: nothing in a timetable needs seconds.
fn minute(at: DateTime) -> String {
    at.strftime("%Y-%m-%dT%H:%M").to_string()
}
