//! Time- and data-driven notifications beyond schedule changes: deadline reminders, new-grade
//! notices and the Sunday weekly preview.
//!
//! Everything here is pure and deterministic: callers pass `now` and the set of keys already
//! announced, and get back the alerts to show plus the keys to remember. The poller persists the
//! keys in the cache's `announced` table, which is what keeps an alert from repeating. Like
//! [`crate::notify`] this module is language-free; the app renders wording from its catalogs.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{Date, DateTime, Weekday};
use jiff::{SignedDuration, Span};
use serde::{Deserialize, Serialize};

use crate::model::{
    Assignment, AssignmentStatus, Exam, Grade, GradeKind, Homework, Lesson, ScheduleEvent,
};
use crate::notify::DayRelation;

/// `announced.kind` for deadline reminders.
pub const KIND_DEADLINE: &str = "deadline";
/// `announced.kind` for grade notices.
pub const KIND_GRADE: &str = "grade";
/// `announced.kind` for weekly previews.
pub const KIND_WEEKLY: &str = "weekly";

/// Local hour of the evening-before reminder.
pub const EVENING_HOUR: i8 = 18;
/// Hours before the deadline of the second reminder.
pub const SOON_HOURS: i64 = 3;
/// The second reminder is never earlier than this local hour on the deadline day.
pub const SOON_EARLIEST_HOUR: i8 = 7;
/// The second reminder is skipped when it would come less than this many minutes before the deadline.
pub const SOON_MIN_LEAD_MINUTES: i64 = 30;
/// Local hour on Sunday when the weekly preview becomes due.
pub const WEEKLY_HOUR: i8 = 19;
/// The weekly preview stays due until this local hour on Monday.
pub const WEEKLY_UNTIL_HOUR: i8 = 7;

/// Which of the extra notifications are on, and whether they are paused altogether.
///
/// All default to on and unpaused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlertOptions {
    pub deadlines: bool,
    pub grades: bool,
    pub weekly: bool,
    /// Notifications are muted by the person (a "do not disturb" switch, not a per-alert
    /// toggle): alerts coming due are neither shown nor recorded as announced, so turning
    /// notifications back on delivers what is still relevant and forgets what has passed.
    pub paused: bool,
}

impl Default for AlertOptions {
    fn default() -> Self {
        Self {
            deadlines: true,
            grades: true,
            weekly: true,
            paused: false,
        }
    }
}

/// Which reminder of a deadline an alert is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DeadlineStage {
    /// 18:00 the day before.
    Evening,
    /// A few hours before.
    Soon,
}

impl DeadlineStage {
    fn code(self) -> &'static str {
        match self {
            Self::Evening => "evening",
            Self::Soon => "soon",
        }
    }
}

/// Whether a deadline is a hand-in or homework.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DeadlineKind {
    Assignment,
    Homework,
}

/// One open item inside a deadline reminder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadlineItem {
    pub kind: DeadlineKind,
    pub class_name: String,
    /// The assignment's title; empty for homework, whose free text is never put in a toast.
    pub title: String,
    pub due: DateTime,
    /// The deadline's day relative to the moment the alert was produced.
    pub day: DayRelation,
}

/// One grade that was not there at the previous sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewGrade {
    pub subject: String,
    /// The grade as the wire sends it. Personal data: the app shows it only when allowed.
    pub label: String,
    pub kind: GradeKind,
}

/// The numbers of the Sunday preview of the coming week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyPreview {
    /// The Monday of the previewed week.
    pub week_start: Date,
    /// Lessons moved, re-roomed or added that are not cancelled.
    pub changes: usize,
    pub cancelled: usize,
    /// Open hand-ins and homework due in the week.
    pub deadlines: usize,
    pub exams: usize,
}

impl WeeklyPreview {
    pub fn is_empty(&self) -> bool {
        self.changes + self.cancelled + self.deadlines + self.exams == 0
    }
}

/// One extra toast, structured and language-free. `at` is the evaluation moment and makes the
/// notification identifier unique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alert {
    Deadlines {
        at: DateTime,
        stage: DeadlineStage,
        items: Vec<DeadlineItem>,
    },
    NewGrades {
        at: DateTime,
        grades: Vec<NewGrade>,
    },
    Weekly {
        at: DateTime,
        preview: WeeklyPreview,
    },
}

impl Alert {
    /// A stable toast identifier that differs between distinct alerts.
    pub fn id(&self) -> String {
        match self {
            Self::Deadlines { at, stage, .. } => format!("deadline-{}-{at}", stage.code()),
            Self::NewGrades { at, .. } => format!("grades-{at}"),
            Self::Weekly { preview, .. } => format!("weekly-{}", preview.week_start),
        }
    }
}

/// What a planning function wants persisted after its alerts were handed out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub alerts: Vec<Alert>,
    /// Keys to record in `announced` under the planner's kind.
    pub announce: Vec<String>,
}

fn at(date: Date, hour: i8) -> DateTime {
    date.at(hour, 0, 0, 0)
}

/// The local moments of a deadline's reminders: the evening before and, when it leaves a useful
/// lead, a few hours before (no earlier than 07:00 on the deadline day).
pub fn stage_times(due: DateTime) -> Option<(DateTime, Option<DateTime>)> {
    let evening = at(due.date().yesterday().ok()?, EVENING_HOUR);
    let earliest = at(due.date(), SOON_EARLIEST_HOUR);
    let three_before = due.checked_sub(Span::new().hours(SOON_HOURS)).ok()?;
    let soon = three_before.max(earliest);
    let lead = due.duration_since(soon);
    let soon = (lead >= SignedDuration::from_mins(SOON_MIN_LEAD_MINUTES)).then_some(soon);
    Some((evening, soon))
}

struct Open {
    kind: DeadlineKind,
    key: String,
    class_name: String,
    title: String,
    due: DateTime,
}

/// Hand-ins not yet handed in and homework not done, with their deadlines. Handed-in, late and
/// graded assignments and completed homework never produce reminders.
fn open_items(assignments: &[Assignment], homework: &[Homework]) -> Vec<Open> {
    let mut open: Vec<Open> = assignments
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::NotHandedIn)
        .map(|assignment| Open {
            kind: DeadlineKind::Assignment,
            key: format!("a:{}@{}", assignment.id.0, assignment.due),
            class_name: assignment.class_name.clone(),
            title: assignment.title.clone(),
            due: assignment.due,
        })
        .collect();
    open.extend(homework.iter().filter(|h| !h.completed).filter_map(|h| {
        let due = h.due?;
        Some(Open {
            kind: DeadlineKind::Homework,
            key: format!("h:{}@{due}", h.id.0),
            class_name: h.class_name.clone(),
            title: String::new(),
            due,
        })
    }));
    open.sort_by(|a, b| (a.due, &a.key).cmp(&(b.due, &b.key)));
    open
}

fn relation(day: Date, today: Date) -> DayRelation {
    if day == today {
        DayRelation::Today
    } else if today.tomorrow().is_ok_and(|tomorrow| day == tomorrow) {
        DayRelation::Tomorrow
    } else {
        DayRelation::Date(day)
    }
}

/// Deadline reminders due at `now`, one alert per stage with every due item coalesced.
///
/// An item is reminded when its stage time has passed, its deadline has not and the stage was not
/// announced before. When both stages are due at once (a late wake-up) only the later one is
/// shown and both are recorded, so the first can never follow it.
pub fn plan_deadlines(
    assignments: &[Assignment],
    homework: &[Homework],
    announced: &BTreeSet<String>,
    now: DateTime,
) -> Plan {
    let mut groups: BTreeMap<DeadlineStage, Vec<DeadlineItem>> = BTreeMap::new();
    let mut announce = Vec::new();
    for item in open_items(assignments, homework) {
        if item.due <= now {
            continue;
        }
        let Some((evening, soon)) = stage_times(item.due) else {
            continue;
        };
        let evening_key = format!("{}#evening", item.key);
        let soon_key = format!("{}#soon", item.key);
        let soon_due = soon.is_some_and(|time| time <= now) && !announced.contains(&soon_key);
        let evening_due = evening <= now && !announced.contains(&evening_key);
        let stage = if soon_due {
            DeadlineStage::Soon
        } else if evening_due {
            DeadlineStage::Evening
        } else {
            continue;
        };
        if !announced.contains(&evening_key) {
            announce.push(evening_key);
        }
        if soon_due {
            announce.push(soon_key);
        }
        groups.entry(stage).or_default().push(DeadlineItem {
            kind: item.kind,
            class_name: item.class_name,
            title: item.title,
            due: item.due,
            day: relation(item.due.date(), now.date()),
        });
    }
    Plan {
        alerts: groups
            .into_iter()
            .map(|(stage, items)| Alert::Deadlines {
                at: now,
                stage,
                items,
            })
            .collect(),
        announce,
    }
}

/// The identity of a grade for de-duplication, before its occurrence is taken into account.
///
/// See [`grade_keys`] for the per-grade keys actually stored: two grades a school can record
/// with the same subject, exam type and label on one day share this key and are told apart by
/// their occurrence number.
pub fn grade_key(grade: &Grade) -> String {
    format!(
        "{}|{:?}|{}|{}|{}",
        grade.subject,
        grade.kind,
        grade.exam_type.as_deref().unwrap_or(""),
        grade
            .given_at
            .map(|given| given.to_string())
            .unwrap_or_default(),
        grade.grade_label
    )
}

/// A total, value-only order over grades: everything [`grade_key`] covers plus the teacher
/// comment. Two grades that look identical also compare equal here, and are then
/// interchangeable, so any order of them yields the same keys and the same alert.
fn grade_order(
    grade: &Grade,
) -> (
    &str,
    GradeKind,
    Option<&str>,
    Option<DateTime>,
    &str,
    Option<&str>,
) {
    (
        grade.subject.as_str(),
        grade.kind,
        grade.exam_type.as_deref(),
        grade.given_at,
        grade.grade_label.as_str(),
        grade.comment.as_deref(),
    )
}

/// The de-duplication key of every grade, in input order, disambiguated by occurrence.
///
/// [`grade_key`] alone merges two grades that a school legitimately records on the same day
/// (the same subject, kind, exam type and label twice over, e.g. a written and an oral grade
/// entered identically): once the first was announced the second would look announced too and
/// would never be shown. Equal keys therefore gain an occurrence number in the deterministic
/// order of [`grade_order`]: the first keeps the bare key, the second becomes `…#2`, the third
/// `…#3`, and so on. The first occurrence staying suffix-free is what lets an `announced` table
/// written before occurrences existed still suppress the grade it announced.
pub fn grade_keys(grades: &[Grade]) -> Vec<String> {
    let mut order: Vec<usize> = (0..grades.len()).collect();
    order.sort_by(|&left, &right| grade_order(&grades[left]).cmp(&grade_order(&grades[right])));
    let mut keys = vec![String::new(); grades.len()];
    let mut previous: Option<String> = None;
    let mut occurrence = 0_usize;
    for index in order {
        let base = grade_key(&grades[index]);
        occurrence = if previous.as_deref() == Some(base.as_str()) {
            occurrence.saturating_add(1)
        } else {
            0
        };
        keys[index] = if occurrence == 0 {
            base.clone()
        } else {
            format!("{base}#{}", occurrence + 1)
        };
        previous = Some(base);
    }
    keys
}

/// New-grade alert for grades whose key was not announced yet.
///
/// While `notify` is false or the baseline was never taken (`seeded` false) every grade is
/// recorded silently, which is what stops a first sync, a re-sign-in or turning the setting on
/// from flooding the person with their whole history. All new grades of one sync are one alert,
/// ordered by the total [`grade_order`] so the same grades always produce the same alert.
pub fn plan_grades(
    grades: &[Grade],
    announced: &BTreeSet<String>,
    seeded: bool,
    notify: bool,
    now: DateTime,
) -> Plan {
    let mut fresh: Vec<(&Grade, String)> = grades
        .iter()
        .zip(grade_keys(grades))
        .filter(|(_, key)| !announced.contains(key))
        .collect();
    fresh.sort_by(|(left, _), (right, _)| grade_order(left).cmp(&grade_order(right)));
    let announce: BTreeSet<String> = fresh.iter().map(|(_, key)| key.clone()).collect();
    let alerts = if notify && seeded && !fresh.is_empty() {
        let new: Vec<NewGrade> = fresh
            .iter()
            .map(|(grade, _)| NewGrade {
                subject: grade.subject.clone(),
                label: grade.grade_label.clone(),
                kind: grade.kind,
            })
            .collect();
        vec![Alert::NewGrades {
            at: now,
            grades: new,
        }]
    } else {
        Vec::new()
    };
    Plan {
        alerts,
        announce: announce.into_iter().collect(),
    }
}

/// The Monday of the week the preview is due for at `now`: Sunday from 19:00 (the next week) until
/// Monday 07:00 (the week that is just starting). `None` at any other time.
pub fn weekly_due(now: DateTime) -> Option<Date> {
    match now.weekday() {
        Weekday::Sunday if now.hour() >= WEEKLY_HOUR => now.date().tomorrow().ok(),
        Weekday::Monday if now.hour() < WEEKLY_UNTIL_HOUR => Some(now.date()),
        _ => None,
    }
}

/// The next Sunday 19:00 strictly after `now`.
fn next_weekly_moment(now: DateTime) -> Option<DateTime> {
    let mut date = now.date();
    for _ in 0..8 {
        if date.weekday() == Weekday::Sunday {
            let moment = at(date, WEEKLY_HOUR);
            if moment > now {
                return Some(moment);
            }
        }
        date = date.tomorrow().ok()?;
    }
    None
}

/// Counts for the preview of the week starting `week_start`. `lessons` and `exams` are the cached
/// ones of that week, `events` the known change log.
pub fn weekly_preview(
    week_start: Date,
    lessons: &[Lesson],
    events: &[ScheduleEvent],
    assignments: &[Assignment],
    homework: &[Homework],
    exams: &[Exam],
) -> WeeklyPreview {
    let week_end = week_start
        .checked_add(Span::new().days(6))
        .unwrap_or(week_start);
    let in_week = |date: Date| date >= week_start && date <= week_end;
    let cancelled: BTreeSet<&str> = lessons
        .iter()
        .filter(|lesson| lesson.is_cancelled() && in_week(lesson.time.date()))
        .map(|lesson| lesson.id.0.as_str())
        .collect();
    let changed: BTreeSet<&str> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                ScheduleEvent::RoomChanged { .. }
                    | ScheduleEvent::TimeShifted { .. }
                    | ScheduleEvent::LessonAdded { .. }
            )
        })
        .map(ScheduleEvent::lesson)
        .filter(|lesson| in_week(lesson.time.date()) && !cancelled.contains(lesson.id.0.as_str()))
        .map(|lesson| lesson.id.0.as_str())
        .collect();
    let deadlines = open_items(assignments, homework)
        .iter()
        .filter(|item| in_week(item.due.date()))
        .count();
    let exams = exams
        .iter()
        .filter(|exam| {
            exam.span()
                .is_some_and(|(first, last)| first <= week_end && last >= week_start)
        })
        .count();
    WeeklyPreview {
        week_start,
        changes: changed.len(),
        cancelled: cancelled.len(),
        deadlines,
        exams,
    }
}

/// The weekly alert for a computed preview, unless it was announced or has nothing to say.
pub fn plan_weekly(preview: WeeklyPreview, announced: &BTreeSet<String>, now: DateTime) -> Plan {
    let key = preview.week_start.to_string();
    if announced.contains(&key) || preview.is_empty() {
        return Plan::default();
    }
    Plan {
        alerts: vec![Alert::Weekly { at: now, preview }],
        announce: vec![key],
    }
}

/// The earliest future moment at which an enabled alert becomes due, so the poller can be awake
/// for it instead of waiting out a long idle interval.
pub fn next_wakeup(
    assignments: &[Assignment],
    homework: &[Homework],
    announced_deadlines: &BTreeSet<String>,
    announced_weekly: &BTreeSet<String>,
    options: AlertOptions,
    now: DateTime,
) -> Option<DateTime> {
    let mut best: Option<DateTime> = None;
    let mut consider = |moment: DateTime| {
        if moment > now && best.is_none_or(|current| moment < current) {
            best = Some(moment);
        }
    };
    if options.deadlines {
        for item in open_items(assignments, homework) {
            let Some((evening, soon)) = stage_times(item.due) else {
                continue;
            };
            if !announced_deadlines.contains(&format!("{}#evening", item.key)) {
                consider(evening);
            }
            if let Some(soon) = soon
                && !announced_deadlines.contains(&format!("{}#soon", item.key))
            {
                consider(soon);
            }
        }
    }
    if options.weekly
        && let Some(moment) = next_weekly_moment(now)
    {
        let covered = moment
            .date()
            .tomorrow()
            .is_ok_and(|monday| announced_weekly.contains(&monday.to_string()));
        if !covered {
            consider(moment);
        }
    }
    best
}
