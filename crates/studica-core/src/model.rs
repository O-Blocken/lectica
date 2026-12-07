//! Schedule domain model shared by the diff engine, the cache and the UI.
//!
//! All times are Danish wall-clock times (`Europe/Copenhagen`), stored as `jiff::civil`
//! values: a school's timetable is defined in local time, and the UI shows local time.

use jiff::civil::{Date, DateTime};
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleSnapshot {
    /// First day covered (inclusive).
    pub from: Date,
    /// Last day covered (inclusive).
    pub to: Date,
    pub lessons: Vec<Lesson>,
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
