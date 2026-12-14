//! The absence "what if" projection: how the total and per-subject absence percentages would
//! move if the student missed some of the coming lessons. Pure arithmetic over the cached
//! absence summary and the cached schedule; nothing here touches the network or the disk.
//!
//! # What the data says, and what is assumed
//!
//! Studica's statistics give, per class/subject, an absence percentage (`absenceInPercent`) and
//! an absence duration (`absenceInHours`, `HH:MM`), plus one total percentage for everything.
//! They never say what the percentage is *of*. The projection therefore rests on stated
//! assumptions, and every figure it produces is an **estimate**:
//!
//! 1. **Definition.** `percent = absent time / scheduled time held so far`, both in the same
//!    unit. The reported hours are taken to be clock hours, like [`lesson_hours`].
//! 2. **Held time is derived**, not known: `held = hours * 100 / percent` per subject, which
//!    needs both to be positive. A subject with no absence yet (0 % and 0 h) or with a missing
//!    figure has no derivable denominator, so it gets no per-subject projection. (The reported
//!    percentage is rounded, so a small percentage gives a rough denominator.)
//! 3. **The total's denominator** is derived the same way from the reported total absence hours
//!    (when they are positive) or else the summed per-subject absence hours, and the reported
//!    total percentage: `held = hours * 100 / total`. This assumes the total is the time-weighted
//!    figure over the same subjects, which is not verified.
//! 4. **The window counts as held.** Every non-cancelled lesson in the window adds its length to
//!    the denominator (the term goes on while the student decides), and only the lessons marked
//!    as missed add to the numerator. "Attend everything" is the same window with nothing
//!    marked, so the difference between the two is exactly the cost of the marked lessons.
//! 5. **A missed lesson is missed in full**, whatever Studica would register (a partial absence
//!    may count for less).
//! 6. **Subject matching** of a lesson to an absence row is by name: exact (ignoring case and
//!    surrounding space), else a unique whole-word prefix either way (`Matematik` and
//!    `Matematik A`). A lesson with no match still counts towards the total.

use crate::model::{AbsenceSummary, Lesson, SubjectAbsence};

/// A lesson of the window the student can mark as missed.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// The lesson's subject as the schedule names it.
    pub subject: String,
    /// Length in clock hours (see [`lesson_hours`]).
    pub hours: f64,
    /// Whether the student marked it as missed.
    pub missed: bool,
}

/// A lesson's length in clock hours; zero for an empty or reversed range.
pub fn lesson_hours(lesson: &Lesson) -> f64 {
    let minutes = lesson
        .time
        .start
        .until(lesson.time.end)
        .map_or(0.0, |span| {
            span.total(jiff::Unit::Minute)
                .map_or(0.0, |m: f64| m.max(0.0))
        });
    minutes / 60.0
}

/// One percentage in the three states the view compares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figure {
    /// The reported figure, as the statistics give it.
    pub current: f64,
    /// The estimate once the window has gone by with nothing missed.
    pub attend_all: f64,
    /// The estimate once the window has gone by with the marked lessons missed.
    pub with_missed: f64,
}

/// The projection for one row of [`AbsenceSummary::per_subject`].
#[derive(Debug, Clone, PartialEq)]
pub struct SubjectProjection {
    /// Index into `per_subject`.
    pub index: usize,
    /// Lessons of this subject in the window.
    pub window_lessons: usize,
    /// Of those, the marked ones.
    pub missed_lessons: usize,
    /// Length of the marked ones in hours.
    pub missed_hours: f64,
    /// `None` when the subject's denominator cannot be derived (see the module notes).
    pub figure: Option<Figure>,
}

/// The whole projection.
#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    /// Marked lessons in the window.
    pub missed_lessons: usize,
    /// Their length in hours.
    pub missed_hours: f64,
    /// Lessons in the window.
    pub window_lessons: usize,
    /// The total's figures, when its denominator can be derived.
    pub overall: Option<Figure>,
    /// One entry per `per_subject` row, in the same order.
    pub subjects: Vec<SubjectProjection>,
}

/// The name an absence row goes by (the subject, or the class when the subject is empty).
fn row_name(row: &SubjectAbsence) -> &str {
    let subject = row.subject.trim();
    if subject.is_empty() {
        row.class_name.trim()
    } else {
        subject
    }
}

/// Whether `short` is `long` or `long` starts with `short` followed by a space.
fn word_prefix(short: &str, long: &str) -> bool {
    short == long
        || long
            .strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(' '))
}

/// The absence row a lesson's subject belongs to, if exactly one does.
pub fn match_subject(rows: &[SubjectAbsence], lesson_subject: &str) -> Option<usize> {
    let wanted = lesson_subject.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let names: Vec<String> = rows.iter().map(|r| row_name(r).to_lowercase()).collect();
    let exact: Vec<usize> = (0..rows.len()).filter(|&i| names[i] == wanted).collect();
    if let [only] = exact.as_slice() {
        return Some(*only);
    }
    if !exact.is_empty() {
        return None;
    }
    let loose: Vec<usize> = (0..rows.len())
        .filter(|&i| {
            !names[i].is_empty()
                && (word_prefix(&names[i], &wanted) || word_prefix(&wanted, &names[i]))
        })
        .collect();
    match loose.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// Positive and finite, the only values a denominator can be derived from.
fn positive(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

/// `(absent + extra_absent) / (held + extra_held)` as a percentage.
fn percent_of(absent: f64, held: f64, extra_absent: f64, extra_held: f64) -> f64 {
    (absent + extra_absent) / (held + extra_held) * 100.0
}

/// Projects `summary` over the lessons of `window`. Deterministic and total: odd input (NaN,
/// negative hours, no lessons) yields `None` figures rather than a made-up number.
pub fn project(summary: &AbsenceSummary, window: &[Planned]) -> Projection {
    let rows = &summary.per_subject;
    let mut subjects: Vec<SubjectProjection> = (0..rows.len())
        .map(|index| SubjectProjection {
            index,
            window_lessons: 0,
            missed_lessons: 0,
            missed_hours: 0.0,
            figure: None,
        })
        .collect();
    // Hours per row: the whole window and the marked part.
    let mut window_hours = vec![0.0_f64; rows.len()];
    let (mut all_hours, mut all_missed_hours) = (0.0_f64, 0.0_f64);
    let mut missed_lessons = 0;
    for lesson in window {
        let hours = if lesson.hours.is_finite() {
            lesson.hours.max(0.0)
        } else {
            0.0
        };
        all_hours += hours;
        if lesson.missed {
            all_missed_hours += hours;
            missed_lessons += 1;
        }
        if let Some(i) = match_subject(rows, &lesson.subject) {
            window_hours[i] += hours;
            let entry = &mut subjects[i];
            entry.window_lessons += 1;
            if lesson.missed {
                entry.missed_lessons += 1;
                entry.missed_hours += hours;
            }
        }
    }

    for (row, entry) in rows.iter().zip(subjects.iter_mut()) {
        let (Some(percent), Some(absent)) = (positive(row.percent), positive(row.hours)) else {
            continue;
        };
        let held = absent * 100.0 / percent;
        entry.figure = Some(Figure {
            current: percent,
            attend_all: percent_of(absent, held, 0.0, window_hours[entry.index]),
            with_missed: percent_of(absent, held, entry.missed_hours, window_hours[entry.index]),
        });
    }

    // The total: the reported total absence hours when they are positive, else every subject's
    // reported absence hours summed, over the held time they imply.
    let absent_sum: f64 = rows
        .iter()
        .filter_map(|r| r.hours)
        .filter(|h| h.is_finite() && *h > 0.0)
        .sum();
    let absent = positive(summary.overall_hours).or(positive(Some(absent_sum)));
    let overall = positive(summary.overall_percent)
        .zip(absent)
        .map(|(percent, absent)| {
            let held = absent * 100.0 / percent;
            Figure {
                current: percent,
                attend_all: percent_of(absent, held, 0.0, all_hours),
                with_missed: percent_of(absent, held, all_missed_hours, all_hours),
            }
        });

    Projection {
        missed_lessons,
        missed_hours: all_missed_hours,
        window_lessons: window.len(),
        overall,
        subjects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LessonId, LessonStatus, TimeRange};
    use jiff::civil::datetime;

    fn row(name: &str, percent: Option<f64>, hours: Option<f64>) -> SubjectAbsence {
        SubjectAbsence {
            class_name: name.to_owned(),
            subject: name.to_owned(),
            percent,
            hours,
            registrations: 0,
            partial_registrations: 0,
        }
    }

    fn summary(overall: Option<f64>, rows: Vec<SubjectAbsence>) -> AbsenceSummary {
        AbsenceSummary {
            overall_percent: overall,
            overall_hours: None,
            overall_registrations: 0,
            overall_partial_registrations: 0,
            per_subject: rows,
        }
    }

    fn planned(subject: &str, hours: f64, missed: bool) -> Planned {
        Planned {
            subject: subject.to_owned(),
            hours,
            missed,
        }
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn a_lesson_is_as_long_as_its_range() {
        let lesson = Lesson {
            id: LessonId("a".into()),
            subject: "Dansk".into(),
            time: TimeRange::new(
                datetime(2026, 12, 9, 8, 15, 0, 0),
                datetime(2026, 12, 9, 9, 45, 0, 0),
            ),
            rooms: vec![],
            teachers: vec![],
            status: LessonStatus::Normal,
            note: None,
            has_homework: false,
        };
        near(lesson_hours(&lesson), 1.5);
        let reversed = Lesson {
            time: TimeRange::new(lesson.time.end, lesson.time.start),
            ..lesson
        };
        near(lesson_hours(&reversed), 0.0);
    }

    #[test]
    fn nothing_marked_and_nothing_in_the_window_changes_nothing() {
        let s = summary(Some(10.0), vec![row("Dansk", Some(10.0), Some(5.0))]);
        let p = project(&s, &[]);
        let f = p.subjects[0].figure.expect("derivable");
        near(f.current, 10.0);
        near(f.attend_all, 10.0);
        near(f.with_missed, 10.0);
        let o = p.overall.expect("derivable");
        near(o.with_missed, 10.0);
        assert_eq!((p.missed_lessons, p.window_lessons), (0, 0));
    }

    #[test]
    fn a_subject_projection_follows_the_stated_definition() {
        // 5 h absent at 10 % means 50 h held. A 10 h window: attending all gives 5/60,
        // missing 3 h of it gives 8/60.
        let s = summary(Some(10.0), vec![row("Dansk", Some(10.0), Some(5.0))]);
        let window = [planned("Dansk", 3.0, true), planned("dansk ", 7.0, false)];
        let p = project(&s, &window);
        let sub = &p.subjects[0];
        assert_eq!((sub.window_lessons, sub.missed_lessons), (2, 1));
        near(sub.missed_hours, 3.0);
        let f = sub.figure.expect("derivable");
        near(f.attend_all, 5.0 / 60.0 * 100.0);
        near(f.with_missed, 8.0 / 60.0 * 100.0);
        assert!(f.with_missed > f.current.min(f.attend_all));
    }

    #[test]
    fn marking_more_never_lowers_the_figure() {
        let s = summary(
            Some(8.0),
            vec![
                row("Dansk", Some(7.5), Some(6.0)),
                row("Matematik", Some(12.0), Some(9.0)),
            ],
        );
        let mut window = vec![
            planned("Dansk", 1.5, false),
            planned("Matematik", 1.5, false),
            planned("Matematik", 1.5, false),
        ];
        let mut last = project(&s, &window).overall.expect("derivable").with_missed;
        for i in 0..window.len() {
            window[i].missed = true;
            let now = project(&s, &window).overall.expect("derivable").with_missed;
            assert!(now > last, "{now} <= {last}");
            last = now;
        }
    }

    #[test]
    fn the_total_uses_the_summed_hours_and_the_reported_percentage() {
        // 6 h + 4 h absent at 5 % total: 200 h held. Missing 2 h of a 10 h window.
        let s = summary(
            Some(5.0),
            vec![
                row("Dansk", Some(6.0), Some(6.0)),
                row("Fysik", Some(4.0), Some(4.0)),
            ],
        );
        let window = [planned("Dansk", 2.0, true), planned("Fysik", 8.0, false)];
        let o = project(&s, &window).overall.expect("derivable");
        near(o.current, 5.0);
        near(o.attend_all, 10.0 / 210.0 * 100.0);
        near(o.with_missed, 12.0 / 210.0 * 100.0);
    }

    #[test]
    fn the_total_prefers_the_reported_total_hours() {
        // The subjects report 6 h + 4 h, but the summary reports 20 h in total: the total's
        // denominator follows the reported figure (20 h at 5 % is 400 h held), not the sum.
        let mut s = summary(
            Some(5.0),
            vec![
                row("Dansk", Some(6.0), Some(6.0)),
                row("Fysik", Some(4.0), Some(4.0)),
            ],
        );
        s.overall_hours = Some(20.0);
        let window = [planned("Dansk", 2.0, true), planned("Fysik", 8.0, false)];
        let o = project(&s, &window).overall.expect("derivable");
        near(o.current, 5.0);
        near(o.attend_all, 20.0 / 410.0 * 100.0);
        near(o.with_missed, 22.0 / 410.0 * 100.0);
        // A non-positive reported total falls back to the summed hours (10 h at 5 % is 200 h).
        s.overall_hours = Some(0.0);
        let o = project(&s, &window).overall.expect("derivable");
        near(o.attend_all, 10.0 / 210.0 * 100.0);
    }

    #[test]
    fn the_summed_total_skips_negative_and_non_finite_subject_hours() {
        // Only Dansk's 6 h count: 6 h at 5 % is 120 h held. Missing 2 h of it gives 8/122.
        let s = summary(
            Some(5.0),
            vec![
                row("Dansk", Some(6.0), Some(6.0)),
                row("Fysik", Some(4.0), Some(-2.0)),
                row("Kemi", Some(4.0), Some(f64::INFINITY)),
            ],
        );
        let o = project(&s, &[planned("Dansk", 2.0, true)])
            .overall
            .expect("derivable");
        near(o.attend_all, 6.0 / 122.0 * 100.0);
        near(o.with_missed, 8.0 / 122.0 * 100.0);
    }

    #[test]
    fn unmatched_lessons_still_count_towards_the_total_only() {
        let s = summary(Some(5.0), vec![row("Dansk", Some(5.0), Some(5.0))]);
        let window = [planned("Samfundsfag", 2.0, true)];
        let p = project(&s, &window);
        assert_eq!(p.subjects[0].window_lessons, 0);
        near(p.subjects[0].figure.expect("derivable").with_missed, 5.0);
        near(
            p.overall.expect("derivable").with_missed,
            7.0 / 102.0 * 100.0,
        );
        assert_eq!(p.missed_lessons, 1);
    }

    #[test]
    fn a_subject_without_absence_has_no_estimate_but_still_counts_in_the_total() {
        let s = summary(
            Some(5.0),
            vec![
                row("Dansk", Some(5.0), Some(5.0)),
                row("Historie", Some(0.0), Some(0.0)),
                row("Idræt", None, None),
            ],
        );
        let window = [planned("Historie", 1.5, true)];
        let p = project(&s, &window);
        assert!(p.subjects[1].figure.is_none());
        assert!(p.subjects[2].figure.is_none());
        assert_eq!(p.subjects[1].missed_lessons, 1);
        near(
            p.overall.expect("derivable").with_missed,
            6.5 / 101.5 * 100.0,
        );
    }

    #[test]
    fn no_absence_at_all_has_no_denominator_to_derive() {
        let s = summary(Some(0.0), vec![row("Dansk", Some(0.0), Some(0.0))]);
        let p = project(&s, &[planned("Dansk", 1.5, true)]);
        assert!(p.overall.is_none());
        assert!(p.subjects[0].figure.is_none());
        near(p.missed_hours, 1.5);
        let s = summary(None, vec![row("Dansk", Some(5.0), Some(5.0))]);
        assert!(project(&s, &[]).overall.is_none());
    }

    #[test]
    fn odd_input_never_produces_a_number() {
        let s = summary(
            Some(f64::NAN),
            vec![
                row("A", Some(f64::INFINITY), Some(1.0)),
                row("B", Some(5.0), Some(-1.0)),
                row("C", Some(-5.0), Some(f64::NAN)),
            ],
        );
        let p = project(
            &s,
            &[planned("A", f64::NAN, true), planned("B", -2.0, true)],
        );
        assert!(p.overall.is_none());
        assert!(p.subjects.iter().all(|s| s.figure.is_none()));
        near(p.missed_hours, 0.0);
    }

    #[test]
    fn subjects_match_by_name_then_by_a_unique_word_prefix() {
        let rows = vec![
            row("Matematik", None, None),
            row("Dansk A", None, None),
            row("Fysik", None, None),
            row("Fysik B", None, None),
        ];
        assert_eq!(match_subject(&rows, "  matematik A "), Some(0));
        assert_eq!(match_subject(&rows, "Dansk"), Some(1));
        assert_eq!(match_subject(&rows, "Dansk A"), Some(1));
        // `Fysik` is exact for one row, so it does not also claim `Fysik B`.
        assert_eq!(match_subject(&rows, "Fysik"), Some(2));
        assert_eq!(match_subject(&rows, "Fysik B"), Some(3));
        // A level the rows do not list falls back to the one row that is its word prefix.
        assert_eq!(match_subject(&rows, "Fysik C"), Some(2));
        // Two rows match loosely: ambiguous, so none.
        let levels = vec![row("Kemi A", None, None), row("Kemi B", None, None)];
        assert_eq!(match_subject(&levels, "Kemi"), None);
        assert_eq!(match_subject(&rows, "Matematikk"), None);
        assert_eq!(match_subject(&rows, ""), None);
    }

    #[test]
    fn a_row_without_a_subject_goes_by_its_class_name() {
        let mut r = row("2.x", Some(5.0), Some(5.0));
        r.subject = String::new();
        assert_eq!(match_subject(&[r], "2.x"), Some(0));
    }
}
