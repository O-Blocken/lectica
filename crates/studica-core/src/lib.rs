//! Local state for Lectica: the schedule domain model, the deterministic schedule diff engine,
//! notification coalescing, the SQLite cache and the adaptive background poller.
//!
//! `model` is the contract the UI (`lectica`) and the diff engine share. Studica DTOs from
//! `studica-api` are mapped into it here, never used directly by the UI.

pub mod alerts;
pub mod cache;
pub mod calendar;
pub mod diff;
pub mod grade_whatif;
pub mod html;
pub mod model;
pub mod notify;
pub mod poller;
pub mod studica_source;
pub mod teams_source;
pub mod whatif;

pub use alerts::{
    Alert, AlertOptions, DeadlineItem, DeadlineKind, DeadlineStage, NewGrade, WeeklyPreview,
};
pub use cache::{Cache, ChangeLogEntry, CoreError, PruneReport, lookup_is_fresh};
pub use calendar::to_ical;
pub use diff::diff;
pub use model::{
    AbsenceSummary, Assignment, AssignmentId, AssignmentStatus, Attachment, AttachmentLinks,
    CalendarEvent, CalendarEventId, EvaluationForm, Exam, ExamActivity, ExamActivityKind, ExamId,
    ExamType, Grade, GradeKind, Homework, HomeworkId, Lesson, LessonId, LessonStatus, Priority,
    ScheduleEvent, ScheduleSnapshot, StatisticsUpdate, SubjectAbsence, SubjectLevel, TimeRange,
    WorkUpdate,
};
pub use notify::{
    ChangeKind, Content, DayRelation, Notification, RoomDetail, SingleChange, Summary, coalesce,
};
pub use poller::{
    PauseReason, PollCommand, PollMessage, PollOutcome, Poller, ScheduleSource, SourceError,
    base_interval, fetch_window, with_jitter,
};
pub use studica_source::StudicaSource;
pub use teams_source::TeamsSource;
