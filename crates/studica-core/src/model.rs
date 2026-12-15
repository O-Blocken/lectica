//! Schedule domain model shared by the diff engine, the cache and the UI.
//!
//! All times are Danish wall-clock times (`Europe/Copenhagen`), stored as `jiff::civil`
//! values: a school's timetable is defined in local time, and the UI shows local time.

use jiff::civil::{Date, DateTime, Time};
use serde::{Deserialize, Serialize};

/// Stable identifier Studica assigns to a lesson occurrence. Diffing matches lessons by it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LessonId(pub String);

/// Half-open wall-clock interval `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: DateTime,
    pub end: DateTime,
}

impl TimeRange {
    pub fn new(start: DateTime, end: DateTime) -> Self {
        Self { start, end }
    }

    pub fn date(&self) -> Date {
        self.start.date()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LessonStatus {
    #[default]
    Normal,
    Cancelled,
}

/// One scheduled lesson (a "modul") as the user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Lesson {
    pub id: LessonId,
    /// Display name, e.g. "Matematik A".
    pub subject: String,
    pub time: TimeRange,
    /// Room codes, e.g. `["214"]`. Usually one; may be empty or several.
    pub rooms: Vec<String>,
    /// Teacher initials, e.g. `["ABC"]`.
    pub teachers: Vec<String>,
    pub status: LessonStatus,
    /// Free-text lesson note from the teacher, if any.
    pub note: Option<String>,
    /// Whether homework is attached to this lesson.
    pub has_homework: bool,
}

impl Lesson {
    pub fn is_cancelled(&self) -> bool {
        self.status == LessonStatus::Cancelled
    }
}

/// Everything fetched for one date window. Diffing only compares lessons inside the overlap of
/// two snapshots' windows, so sliding the window never reports lessons as added or removed.
///
/// `calendar_events` and `exams` ride along with the lessons of the same window; the diff engine
/// ignores them (see [`diff`](crate::diff)) and the UI reads them as parallel lists.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScheduleSnapshot {
    /// First day covered (inclusive).
    pub from: Date,
    /// Last day covered (inclusive).
    pub to: Date,
    pub lessons: Vec<Lesson>,
    /// School calendar events overlapping the window.
    #[serde(default)]
    pub calendar_events: Vec<CalendarEvent>,
    /// Published exams with at least one scheduled activity in the window.
    #[serde(default)]
    pub exams: Vec<Exam>,
}

/// Stable identifier Studica assigns to a school calendar event.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CalendarEventId(pub String);

/// A school-wide calendar event (assemblies, project days, exam periods) spanning whole days.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: CalendarEventId,
    /// Display title as the school wrote it.
    pub title: String,
    /// First day of the event (inclusive).
    pub start_date: Date,
    /// Last day of the event (inclusive).
    pub end_date: Date,
}

/// Stable identifier Studica assigns to a published exam (its exam team).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ExamId(pub String);

/// What kind of exam an exam record describes. Unknown wire values map to
/// [`ExamType::Unknown`] instead of failing deserialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExamType {
    Exam,
    InternalTest,
    #[serde(other)]
    Unknown,
}

/// How an exam is evaluated. Unknown wire values map to [`EvaluationForm::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EvaluationForm {
    Oral,
    Written,
    #[serde(other)]
    Unknown,
}

/// What a scheduled exam activity is. Unknown wire values map to [`ExamActivityKind::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExamActivityKind {
    Exam,
    #[serde(other)]
    Unknown,
}

/// One scheduled slot of an exam, e.g. the written part or the oral part.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExamActivity {
    pub kind: ExamActivityKind,
    /// Danish wall-clock time of the slot.
    pub time: TimeRange,
}

/// One published exam, with its rooms resolved to display designations.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Exam {
    pub id: ExamId,
    /// Display name of the subject, resolved through the SessionPlan's subject courses.
    /// Empty when the exam's course is not part of the fetched plan.
    pub subject: String,
    pub exam_type: ExamType,
    pub evaluation_form: EvaluationForm,
    /// Room designations where the exam takes place, e.g. `["A1.12"]`.
    pub examination_rooms: Vec<String>,
    /// Room designations where preparation takes place.
    pub preparation_rooms: Vec<String>,
    /// Every scheduled slot of the exam, ordered as returned by Studica.
    pub activities: Vec<ExamActivity>,
}

impl Exam {
    /// The whole-day span `[first, last]` covered by the exam's activities, if any.
    ///
    /// The last day is the day the final activity *starts* on; an activity ending exactly at
    /// midnight still belongs to the day it was scheduled on.
    pub fn span(&self) -> Option<(Date, Date)> {
        let mut span: Option<(Date, Date)> = None;
        for activity in &self.activities {
            let start = activity.time.start.date();
            let end = activity.time.end.date();
            let end = if activity.time.end.time() == Time::midnight() {
                end.yesterday().ok()?
            } else {
                end
            };
            span = Some(match span {
                None => (start, end),
                Some((first, last)) => (
                    if start < first { start } else { first },
                    if end > last { end } else { last },
                ),
            });
        }
        span
    }
}

impl From<&str> for ExamType {
    fn from(value: &str) -> Self {
        match value {
            "Exam" => Self::Exam,
            "InternalTest" => Self::InternalTest,
            _ => Self::Unknown,
        }
    }
}

impl From<&str> for EvaluationForm {
    fn from(value: &str) -> Self {
        match value {
            "Oral" => Self::Oral,
            "Written" => Self::Written,
            _ => Self::Unknown,
        }
    }
}

impl From<&str> for ExamActivityKind {
    fn from(value: &str) -> Self {
        match value {
            "Exam" => Self::Exam,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Priority {
    Low,
    High,
}

/// A change between two schedule snapshots. Each variant carries the lesson as it is *now*
/// (for cancellations of lessons that vanished, as it last was) plus what changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScheduleEvent {
    LessonCancelled {
        lesson: Lesson,
    },
    RoomChanged {
        lesson: Lesson,
        from: Vec<String>,
        to: Vec<String>,
    },
    TimeShifted {
        lesson: Lesson,
        from: TimeRange,
        to: TimeRange,
    },
    LessonAdded {
        lesson: Lesson,
    },
    TeacherChanged {
        lesson: Lesson,
        from: Vec<String>,
        to: Vec<String>,
    },
    NoteUpdated {
        lesson: Lesson,
        from: Option<String>,
        to: Option<String>,
    },
}

impl ScheduleEvent {
    pub fn lesson(&self) -> &Lesson {
        match self {
            Self::LessonCancelled { lesson }
            | Self::RoomChanged { lesson, .. }
            | Self::TimeShifted { lesson, .. }
            | Self::LessonAdded { lesson }
            | Self::TeacherChanged { lesson, .. }
            | Self::NoteUpdated { lesson, .. } => lesson,
        }
    }

    pub fn priority(&self) -> Priority {
        match self {
            Self::LessonCancelled { .. }
            | Self::RoomChanged { .. }
            | Self::TimeShifted { .. }
            | Self::LessonAdded { .. } => Priority::High,
            Self::TeacherChanged { .. } | Self::NoteUpdated { .. } => Priority::Low,
        }
    }
}

/// Stable identifier the Teams API assigns to an assignment.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AssignmentId(pub String);

/// Where an assignment stands for the current student.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AssignmentStatus {
    /// Nothing handed in yet (and no grade).
    #[default]
    NotHandedIn,
    /// Handed in before the deadline, not graded yet.
    HandedIn,
    /// Handed in after the deadline, not graded yet.
    Late,
    /// The teacher posted a grade.
    Graded,
}

/// One assignment as the user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub id: AssignmentId,
    /// Class or subject display name, e.g. "Matematik A".
    pub class_name: String,
    pub title: String,
    /// Danish wall-clock deadline.
    pub due: DateTime,
    pub status: AssignmentStatus,
    /// The posted grade, when the assignment is graded.
    pub grade: Option<i64>,
    /// Files the teacher attached to the assignment.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

impl Assignment {
    pub fn has_attachments(&self) -> bool {
        !self.attachments.is_empty()
    }
}

/// Stable identifier for a homework entry (Teams `id`, or a derived fallback).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HomeworkId(pub String);

/// One homework entry as the user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Homework {
    pub id: HomeworkId,
    /// Class or subject display name the homework belongs to.
    pub class_name: String,
    /// The homework text.
    pub text: String,
    /// Whether the student marked it completed.
    pub completed: bool,
    /// The lesson this homework is attached to (Teams `LessonEventId`), when derivable.
    pub lesson_id: Option<LessonId>,
    /// Danish wall-clock due moment (Teams `lessonDue`), when given.
    pub due: Option<DateTime>,
    /// Files the teacher attached to the homework.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// A file attached to homework or an assignment.
///
/// The cache keeps the id and the file name; `url` is never written to disk or logged (see
/// [`AttachmentLinks`]), so attachments loaded from the cache have none until a work sync
/// supplies it again.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// Teams attachment id, or `"<item id>#<index>"` when the wire carries none. Unique within
    /// one work sync.
    pub id: String,
    /// File name as the teacher uploaded it (may be empty).
    pub name: String,
    /// The `https://` address that opens the file, held in memory only.
    #[serde(skip)]
    pub url: Option<String>,
}

impl std::fmt::Debug for Attachment {
    // File names can carry personal names and the address can carry access tokens.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Attachment")
            .field("id", &self.id)
            .field("url", &self.url.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

/// Attachment addresses from the latest work sync, by attachment id.
///
/// They live only in memory: the cache stores attachments without them, and
/// [`AttachmentLinks::fill`] puts them back on what is loaded from it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AttachmentLinks(std::collections::HashMap<String, String>);

impl AttachmentLinks {
    /// The addresses carried by one work sync.
    pub fn from_work(work: &WorkUpdate) -> Self {
        let attachments = work
            .assignments
            .iter()
            .flat_map(|assignment| &assignment.attachments)
            .chain(
                work.homework
                    .iter()
                    .flat_map(|homework| &homework.attachments),
            );
        Self(
            attachments
                .filter_map(|attachment| Some((attachment.id.clone(), attachment.url.clone()?)))
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Puts the known addresses back on attachments loaded from the cache.
    pub fn fill<'a>(&self, attachments: impl IntoIterator<Item = &'a mut Attachment>) {
        for attachment in attachments {
            if attachment.url.is_none() {
                attachment.url = self.0.get(&attachment.id).cloned();
            }
        }
    }
}

impl std::fmt::Debug for AttachmentLinks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "AttachmentLinks({} redacted)", self.0.len())
    }
}

/// Everything fetched by one work sync (assignments + homework + statistics), in domain form.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WorkUpdate {
    pub assignments: Vec<Assignment>,
    pub homework: Vec<Homework>,
    /// Grades and absence from the statistics call. `None` means that call failed or was not
    /// attempted and the previously cached copy must be kept (like the homework flags).
    #[serde(default)]
    pub statistics: Option<StatisticsUpdate>,
}

/// Grades and absence fetched by one `StudentStatisticalAnalytics` call, in domain form.
///
/// Values are personal data (grades, teacher comments, absence rates); never log them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatisticsUpdate {
    pub absence: AbsenceSummary,
    pub grades: Vec<Grade>,
}

/// Absence overview for the current student over the statistics range (one school year).
///
/// Percentages are on the 0–100 scale the wire names claim (`absenceInPercent` /
/// `totalAbsensePercentage`); durations are fractional hours parsed from the wire's
/// `HH:MM` strings. See `docs/research/STUDICA_API.md` for the evidence and the assumptions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbsenceSummary {
    /// Total absence percentage across all subjects, 0–100 (`None` when the wire sends null).
    pub overall_percent: Option<f64>,
    /// Total absence duration in fractional hours. The statistics response carries no total
    /// absence duration (only per-class `HH:MM` values that overlap), so this stays `None`.
    pub overall_hours: Option<f64>,
    /// Total full-absence registrations across all subjects.
    pub overall_registrations: i64,
    /// Total partial-absence registrations across all subjects.
    pub overall_partial_registrations: i64,
    /// Per class/subject absence, ordered as the API returns it.
    pub per_subject: Vec<SubjectAbsence>,
}

/// Absence for one class/subject.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectAbsence {
    /// Class display name, e.g. "2.x".
    pub class_name: String,
    /// Subject display name, e.g. "Matematik".
    pub subject: String,
    /// Absence percentage for the subject, 0–100.
    pub percent: Option<f64>,
    /// Absence duration in fractional hours (from the wire's `HH:MM` value).
    pub hours: Option<f64>,
    /// Full-absence registrations in the subject.
    pub registrations: i64,
    /// Partial-absence registrations in the subject.
    pub partial_registrations: i64,
}

/// What kind of evaluation a grade came from. The wire's `examType` codes are mapped onto the
/// Danish grade-type vocabulary (`docs/research/STUDICA_API.md`); anything not derivable maps
/// to [`GradeKind::Other`] and the raw code stays on [`Grade::exam_type`].
///
/// `Ord` is the declaration order (term, annual, exam, other): it exists so grade lists have one
/// deterministic order, not because one kind ranks above another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GradeKind {
    /// Mid-course evaluation (wire `GST` non-final standpoint, `TER` term grade).
    Term,
    /// Final/annual evaluation (wire `STA` final standpoint, `ÅRS` annual grade).
    Annual,
    /// Exam grade (wire `EKS`).
    Exam,
    /// Unknown or unmapped code (e.g. `IPR`).
    Other,
}

impl From<&str> for GradeKind {
    fn from(value: &str) -> Self {
        match value.trim().to_uppercase().as_str() {
            "EKS" => Self::Exam,
            "STA" | "ÅRS" | "ARS" => Self::Annual,
            "GST" | "TER" => Self::Term,
            _ => Self::Other,
        }
    }
}

/// A subject's level in the Danish upper-secondary programmes (stx, hhx, htx, hf).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubjectLevel {
    A,
    B,
    C,
}

impl SubjectLevel {
    /// A level as Studica's `subjectLevel` might spell it: `A`, `a`, `A-niveau`, `Niveau A`,
    /// `A niveau`. Anything else (including `D`, empty, or several letters) is `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        let letters: Vec<char> = raw
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.eq_ignore_ascii_case("niveau"))
            .flat_map(str::chars)
            .collect();
        match letters.as_slice() {
            ['A' | 'a'] => Some(Self::A),
            ['B' | 'b'] => Some(Self::B),
            ['C' | 'c'] => Some(Self::C),
            _ => None,
        }
    }

    /// The level a subject name ends in, as in `Dansk A` or `Engelsk B`: the last word must be
    /// exactly the capital letter, so `Fysik` or `Matematik Ab` give `None`.
    pub fn from_subject_name(name: &str) -> Option<Self> {
        match name.split_whitespace().last()? {
            "A" => Some(Self::A),
            "B" => Some(Self::B),
            "C" => Some(Self::C),
            _ => None,
        }
    }
}

/// One grade as the user sees it. Values are personal data; never log them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grade {
    /// Class or subject display name. The grades payload carries no class name and its
    /// `subjectCourseId` does not join the statistics models, so the subject display name
    /// doubles as the class label.
    pub class_name: String,
    /// Subject display name, e.g. "Matematik".
    pub subject: String,
    /// The label exactly as the wire sends it (Danish 7-step scale: "12", "10", "7", "4",
    /// "02", "00", "-3"; empty when the wire omitted it).
    pub grade_label: String,
    pub kind: GradeKind,
    /// The wire's raw `examType` code ("EKS", "STA", "GST", "IPR", ...), when present.
    pub exam_type: Option<String>,
    /// Danish wall-clock date the grade was given (date-only on the wire -> midnight).
    pub given_at: Option<DateTime>,
    /// Teacher comment, when present.
    pub comment: Option<String>,
    /// The subject's level, from the wire's `subjectLevel` or else the subject name's last word.
    /// Absent from grades cached before it was read.
    #[serde(default)]
    pub level: Option<SubjectLevel>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, datetime};

    fn activity(day: i8) -> ExamActivity {
        ExamActivity {
            kind: ExamActivityKind::Exam,
            time: TimeRange::new(
                datetime(2026, 12, day, 8, 0, 0, 0),
                datetime(2026, 12, day, 9, 0, 0, 0),
            ),
        }
    }

    fn exam(activities: Vec<ExamActivity>) -> Exam {
        Exam {
            id: ExamId("exam-1".to_owned()),
            subject: "Matematik A".to_owned(),
            exam_type: ExamType::Exam,
            evaluation_form: EvaluationForm::Oral,
            examination_rooms: Vec::new(),
            preparation_rooms: Vec::new(),
            activities,
        }
    }

    #[test]
    fn an_exam_spans_its_earliest_to_its_latest_activity_in_any_order() {
        let expected = Some((date(2026, 12, 8), date(2026, 12, 12)));
        assert_eq!(exam(Vec::new()).span(), None);
        assert_eq!(
            exam(vec![activity(10), activity(8), activity(12)]).span(),
            expected
        );
        assert_eq!(
            exam(vec![activity(12), activity(10), activity(8)]).span(),
            expected
        );
    }
}
