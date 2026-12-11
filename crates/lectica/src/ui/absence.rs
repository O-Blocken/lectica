//! Absence & grades view (DESIGN §6.5, IDEA v1.0 "Absence & Grades Overview"), with the
//! published exams that are coming up.
//!
//! Three sections share one scrolling page:
//!
//! * **Upcoming exams** come from the Studica schedule, not from the Microsoft (Teams) surface,
//!   so they show whether or not the Microsoft account is connected. They sit first because
//!   they are the only part of the page with a clock running on it.
//! * **Absence**: the total (large, with a bar and a neutral 10 % line), the registration
//!   counts, and a per-subject table sorted by percentage, highest first.
//! * **Grades**: per subject the latest grade large, then the earlier ones with kind, date and
//!   comment, plus an optional simple average that says what it is.
//!
//! Absence and grades need the Microsoft account. When there is nothing to show the view explains
//! why (not connected, session expired, sign-in pending, waiting for the first sync) and offers
//! the next step, exactly like Assignments. All wording comes from the message catalogs.

mod charts;
mod grades_whatif;
mod whatif;

use super::schedule::Size;
use super::theme::{Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, badge_sized, button, dot, glyph, muted_badge_sized, rule};
use crate::app::{App, MicrosoftStatus};
use crate::i18n::{self, I18n, k, p};
use crate::timeline;
use jiff::civil::{Date, DateTime};
use rune::{Align, El, ScrollSpec, col, el, row, text};
use std::cmp::Ordering;
use studica_core::model::{
    AbsenceSummary, EvaluationForm, Exam, ExamType, Grade, GradeKind, SubjectAbsence, TimeRange,
};

/// Absence at or above this many percent is marked. It is a fixed guide, not a rule: the view
/// says so next to the figure and never states what a school does about it.
pub const MARK_PERCENT: f64 = 10.0;

/// The gauge shows 0 to this many percent; anything above fills it.
const GAUGE_MAX: f64 = 30.0;

/// What stands in for a value the API did not give.
const DASH: &str = "–";

// --- formatting ---------------------------------------------------------------------------------

/// A percentage the data can be trusted to show: finite and not negative. (The scale of the
/// wire's percentage strings is not verified, so nothing is clamped or rescaled here.)
fn valid(percent: Option<f64>) -> Option<f64> {
    percent.filter(|v| v.is_finite() && *v >= 0.0)
}

/// Whether `percent` reaches the marked line.
pub fn is_marked(percent: f64) -> bool {
    percent >= MARK_PERCENT
}

/// `value` with `places` decimals and the language's decimal separator (`5.5` / `5,5`).
fn number(tr: &I18n, value: f64, places: usize) -> String {
    format!("{value:.places$}").replace('.', &i18n::t(tr, k::NUMBER_DECIMAL))
}

/// `5.5%` / `5,5 %`.
pub fn percent_text(tr: &I18n, value: f64) -> String {
    i18n::fmt(tr, k::ABSENCE_PERCENT, &[("value", &number(tr, value, 1))])
}

/// `10%` / `10 %`: a figure with no decimals (the marked line).
fn percent_whole(tr: &I18n, value: f64) -> String {
    i18n::fmt(tr, k::ABSENCE_PERCENT, &[("value", &number(tr, value, 0))])
}

/// `5.5 percent` / `5,5 procent`, for assistive technology.
fn percent_spoken(tr: &I18n, value: f64) -> String {
    i18n::fmt(
        tr,
        k::ABSENCE_PERCENT_SPOKEN,
        &[("value", &number(tr, value, 1))],
    )
}

/// Whole minutes in a fractional number of hours (`None` for a value that is not a duration).
fn minutes_of(hours: f64) -> Option<u64> {
    (hours.is_finite() && hours >= 0.0).then(|| (hours * 60.0).round() as u64)
}

/// `3 h 30 min` / `3 t 30 min`.
pub fn duration_text(tr: &I18n, hours: f64) -> Option<String> {
    let total = minutes_of(hours)?;
    let (h, m) = (total / 60, total % 60);
    Some(match (h, m) {
        (0, m) => i18n::fmt(tr, k::ABSENCE_DURATION_M, &[("minutes", &m)]),
        (h, 0) => i18n::fmt(tr, k::ABSENCE_DURATION_H, &[("hours", &h)]),
        (h, m) => i18n::fmt(
            tr,
            k::ABSENCE_DURATION_HM,
            &[("hours", &h), ("minutes", &m)],
        ),
    })
}

/// `3 hours 30 minutes`, for assistive technology.
fn duration_spoken(tr: &I18n, hours: f64) -> Option<String> {
    let total = minutes_of(hours)?;
    let (h, m) = (total / 60, total % 60);
    let hours_part = i18n::count(tr, p::ABSENCE_A11Y_HOURS, h, &[]);
    let minutes_part = i18n::count(tr, p::ABSENCE_A11Y_MINUTES, m, &[]);
    Some(match (h, m) {
        (0, _) => minutes_part,
        (_, 0) => hours_part,
        _ => format!("{hours_part} {minutes_part}"),
    })
}

fn count_of(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

// --- absence data ---------------------------------------------------------------------------------

/// The name a subject row shows: the subject, or the class when the subject is empty.
fn subject_name(row: &SubjectAbsence) -> &str {
    if row.subject.trim().is_empty() {
        row.class_name.trim()
    } else {
        row.subject.trim()
    }
}

/// The class label under the subject, when it adds something.
fn class_note(row: &SubjectAbsence) -> Option<&str> {
    let class = row.class_name.trim();
    (!class.is_empty() && !row.subject.trim().is_empty() && class != row.subject.trim())
        .then_some(class)
}

/// Every subject with its original index (the stable element key), sorted by absence
/// percentage, highest first. Subjects without a percentage come last; ties by name.
pub fn ranked(absence: &AbsenceSummary) -> Vec<(usize, &SubjectAbsence)> {
    let mut rows: Vec<(usize, &SubjectAbsence)> = absence.per_subject.iter().enumerate().collect();
    rows.sort_by(|(_, a), (_, b)| {
        match (valid(a.percent), valid(b.percent)) {
            (Some(x), Some(y)) => y.total_cmp(&x),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| {
            subject_name(a)
                .to_lowercase()
                .cmp(&subject_name(b).to_lowercase())
        })
    });
    rows
}

// --- grade data -----------------------------------------------------------------------------------

/// The value of a Danish 7-step grade label, or `None` for anything else (pass/fail words,
/// an empty label, a number off the scale).
pub fn grade_value(label: &str) -> Option<i32> {
    match label.trim().replace('\u{2212}', "-").as_str() {
        "12" => Some(12),
        "10" => Some(10),
        "7" | "07" => Some(7),
        "4" | "04" => Some(4),
        "2" | "02" => Some(2),
        "0" | "00" => Some(0),
        "-3" => Some(-3),
        _ => None,
    }
}

/// The label as the scale writes it (`02`, `00`, `-3`); a label off the scale is shown as sent,
/// and an empty one as a dash.
pub fn grade_text(label: &str) -> String {
    if let Some(value) = grade_value(label) {
        return match value {
            2 => "02".to_owned(),
            0 => "00".to_owned(),
            v => v.to_string(),
        };
    }
    let label = label.trim();
    if label.is_empty() {
        DASH.to_owned()
    } else {
        label.to_owned()
    }
}

/// One subject's grades, newest first.
#[derive(Debug)]
pub struct SubjectGrades<'a> {
    pub subject: &'a str,
    pub grades: Vec<&'a Grade>,
}

fn grade_subject(g: &Grade) -> &str {
    if g.subject.trim().is_empty() {
        g.class_name.trim()
    } else {
        g.subject.trim()
    }
}

/// Grades grouped per subject (subjects alphabetical), each group newest first; a grade with no
/// date sorts last in its group. Order within the same date is the order the API sent.
pub fn by_subject(grades: &[Grade]) -> Vec<SubjectGrades<'_>> {
    let mut groups: Vec<SubjectGrades<'_>> = Vec::new();
    for grade in grades {
        let subject = grade_subject(grade);
        match groups.iter_mut().find(|g| g.subject == subject) {
            Some(group) => group.grades.push(grade),
            None => groups.push(SubjectGrades {
                subject,
                grades: vec![grade],
            }),
        }
    }
    groups.sort_by_key(|g| g.subject.to_lowercase());
    for group in &mut groups {
        group.grades.sort_by(|a, b| match (a.given_at, b.given_at) {
            (Some(x), Some(y)) => y.cmp(&x),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        });
    }
    groups
}

/// The simple average of the newest 7-step grade in each subject, rounded to one decimal; `None`
/// below two subjects with such a grade (one number is not an average).
pub fn average(groups: &[SubjectGrades<'_>]) -> Option<f64> {
    let values: Vec<i32> = groups
        .iter()
        .filter_map(|g| g.grades.iter().find_map(|gr| grade_value(&gr.grade_label)))
        .collect();
    if values.len() < 2 {
        return None;
    }
    let sum: i32 = values.iter().sum();
    let mean = f64::from(sum) / values.len() as f64;
    Some((mean * 10.0).round() / 10.0)
}

fn kind_label(tr: &I18n, grade: &Grade) -> String {
    match grade.kind {
        GradeKind::Term => i18n::t(tr, k::ABSENCE_KIND_TERM),
        GradeKind::Annual => i18n::t(tr, k::ABSENCE_KIND_ANNUAL),
        GradeKind::Exam => i18n::t(tr, k::ABSENCE_KIND_EXAM),
        // An unmapped kind shows the code the API sent rather than a guess.
        GradeKind::Other => grade
            .exam_type
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map_or_else(|| i18n::t(tr, k::ABSENCE_KIND_OTHER), str::to_owned),
    }
}

/// `Dec 4, 2026` / `4. dec. 2026`.
fn date_text(tr: &I18n, date: Date) -> String {
    i18n::fmt(
        tr,
        k::ABSENCE_DATE,
        &[
            ("month", &timeline::short_month(tr, date)),
            ("day", &date.day()),
            ("year", &date.year()),
        ],
    )
}

fn grade_date(tr: &I18n, grade: &Grade) -> Option<String> {
    grade.given_at.map(|at| date_text(tr, at.date()))
}

fn comment_of(grade: &Grade) -> Option<&str> {
    grade
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
}

// --- exam data ------------------------------------------------------------------------------------

/// The start of the first slot of `exam` that has not ended at `now`.
fn next_slot(exam: &Exam, now: DateTime) -> Option<&TimeRange> {
    exam.activities
        .iter()
        .map(|a| &a.time)
        .filter(|t| t.end > now)
        .min_by_key(|t| t.start)
}

/// Exams with a slot that has not ended yet, the soonest first.
pub fn upcoming(exams: &[Exam], now: DateTime) -> Vec<&Exam> {
    let mut list: Vec<&Exam> = exams
        .iter()
        .filter(|e| next_slot(e, now).is_some())
        .collect();
    list.sort_by_key(|e| next_slot(e, now).map(|t| t.start));
    list
}

fn days_until(from: Date, to: Date) -> i32 {
    from.until(to).map_or(0, |span| span.get_days())
}

/// A slot as `Thu Dec 10, 13:55–15:25`. Always the date: an exam is planned well ahead, and the
/// column on the right already says how far off it is.
fn slot_text(tr: &I18n, slot: &TimeRange) -> String {
    let time = timeline::clock_range(slot);
    let day = slot.start.date();
    i18n::fmt(
        tr,
        k::STAMP_DATE,
        &[
            ("weekday", &timeline::short_weekday(tr, day)),
            ("month", &timeline::short_month(tr, day)),
            ("day", &day.day()),
            ("time", &time),
        ],
    )
}

/// How far off the next slot is: `Now`, `Today`, `Tomorrow`, `in 5 days`.
fn relative_text(tr: &I18n, now: DateTime, slot: &TimeRange) -> String {
    if slot.start <= now {
        return i18n::t(tr, k::ABSENCE_EXAM_NOW);
    }
    match days_until(now.date(), slot.start.date()) {
        n if n <= 0 => i18n::t(tr, k::DAY_TODAY),
        1 => i18n::t(tr, k::DAY_TOMORROW),
        n => i18n::count(tr, p::ASSIGNMENTS_IN_DAYS, u64::from(n.unsigned_abs()), &[]),
    }
}

fn exam_subject(tr: &I18n, exam: &Exam) -> String {
    let subject = exam.subject.trim();
    if subject.is_empty() {
        i18n::t(tr, k::ABSENCE_EXAM_UNNAMED)
    } else {
        subject.to_owned()
    }
}

fn exam_type_label(tr: &I18n, exam: &Exam) -> Option<String> {
    match exam.exam_type {
        ExamType::Exam => Some(i18n::t(tr, k::ABSENCE_EXAM_TYPE_EXAM)),
        ExamType::InternalTest => Some(i18n::t(tr, k::ABSENCE_EXAM_TYPE_TEST)),
        ExamType::Unknown => None,
    }
}

fn exam_form_label(tr: &I18n, exam: &Exam) -> Option<String> {
    match exam.evaluation_form {
        EvaluationForm::Oral => Some(i18n::t(tr, k::ABSENCE_EXAM_FORM_ORAL)),
        EvaluationForm::Written => Some(i18n::t(tr, k::ABSENCE_EXAM_FORM_WRITTEN)),
        EvaluationForm::Unknown => None,
    }
}

/// The titles of the exams with a slot on `day`, in schedule order (for the day marker).
pub fn exam_subjects_on(tr: &I18n, exams: &[Exam], day: Date) -> Vec<String> {
    exams
        .iter()
        .filter(|e| e.activities.iter().any(|a| a.time.start.date() == day))
        .map(|e| exam_subject(tr, e))
        .collect()
}

// --- what the page shows --------------------------------------------------------------------------

/// Why absence and grades cannot be shown, which decides the explanation and its button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    /// No Microsoft session was ever set up.
    Connect,
    /// The session ran out.
    Expired,
    /// A sign-in code is waiting.
    Pending,
    /// Connected, and the first statistics sync has not delivered anything yet.
    Waiting,
}

/// The empty state when there are neither absence figures nor grades, else `None`.
pub fn empty_state(s: &App) -> Option<Empty> {
    if s.absence.is_some() || !s.grades.is_empty() {
        return None;
    }
    Some(match &s.microsoft {
        MicrosoftStatus::AwaitingCode { .. } => Empty::Pending,
        MicrosoftStatus::SignedIn => Empty::Waiting,
        MicrosoftStatus::SignedOut if s.microsoft_expired => Empty::Expired,
        MicrosoftStatus::SignedOut => Empty::Connect,
    })
}

// --- metrics --------------------------------------------------------------------------------------

/// Every size the view lays out with, from the window class and the room left for the page.
#[derive(Debug, Clone, Copy)]
struct Metrics {
    max_w: f32,
    pad_x: f32,
    title_px: f32,
    meta_px: f32,
    chip_px: f32,
    heading_px: f32,
    tile: f32,
    glyph: f32,
    row_py: f32,
    /// The big total-absence figure.
    figure_px: f32,
    /// The big registration counts.
    stat_px: f32,
    /// The latest grade's tile and its type size.
    disc: f32,
    grade_px: f32,
    /// Column widths of the per-subject table.
    col_badge: f32,
    col_percent: f32,
    col_hours: f32,
    col_regs: f32,
    col_partial: f32,
    when_w: f32,
    /// The page is too narrow for columns: each row stacks.
    narrow: bool,
    /// The phone layout: tighter margins, and an exam's countdown under its subject.
    phone: bool,
}

impl Metrics {
    fn of(window: (f32, f32), sidebar_w: f32, phone: bool) -> Metrics {
        let size = Size::of(window.0, window.1);
        let (max_w, title_px, meta_px, chip_px, heading_px, tile, row_py) = match size {
            Size::Regular => (900.0, 14.0, 13.0, 12.0, 16.0, 32.0, 12.0),
            Size::Large => (1040.0, 16.0, 14.0, 13.0, 18.0, 36.0, 14.0),
            Size::Huge => (1240.0, 18.0, 16.0, 14.0, 20.0, 40.0, 16.0),
        };
        let (figure_px, stat_px, disc, grade_px) = match size {
            Size::Regular => (40.0, 24.0, 56.0, 26.0),
            Size::Large => (46.0, 28.0, 64.0, 30.0),
            Size::Huge => (54.0, 32.0, 72.0, 34.0),
        };
        let wide: f32 = match size {
            Size::Regular => 1.0,
            Size::Large => 1.15,
            Size::Huge => 1.3,
        };
        let pad_x = if phone {
            space::S4
        } else if size == Size::Regular {
            space::S6
        } else {
            space::S6 + space::S4
        };
        let content = (window.0 - sidebar_w - 2.0 * pad_x).min(max_w);
        Metrics {
            max_w,
            pad_x,
            title_px,
            meta_px,
            chip_px,
            heading_px,
            tile,
            glyph: (tile * 0.5).round(),
            row_py,
            figure_px,
            stat_px,
            disc,
            grade_px,
            col_badge: (104.0 * wide).round(),
            col_percent: (60.0 * wide).round(),
            col_hours: (92.0 * wide).round(),
            col_regs: (104.0 * wide).round(),
            col_partial: (84.0 * wide).round(),
            when_w: (150.0 * wide).round(),
            narrow: content < 680.0,
            phone,
        }
    }
}

// --- the page -------------------------------------------------------------------------------------

pub fn absence(s: &App, t: &Theme, window: (f32, f32), sidebar_w: f32, phone: bool) -> El {
    let tr = s.tr();
    let m = Metrics::of(window, sidebar_w, phone);
    let empty = empty_state(s);

    let mut page = col()
        .key("absence/page")
        .w_full()
        .grow(1.0)
        .max_w(m.max_w)
        .px(m.pad_x)
        .py(space::S4)
        .gap(space::S6);

    if empty.is_none() && s.microsoft_expired && s.microsoft == MicrosoftStatus::SignedOut {
        page = page.child(expired_banner(tr, t));
    }
    let exams = upcoming(&s.snapshot.exams, s.now);
    if !exams.is_empty() {
        page = page.child(exams_section(s, t, &m, &exams));
    }
    page = match empty {
        Some(reason) => page.child(empty_view(s, t, reason)),
        None => {
            page = match &s.absence {
                Some(summary) => {
                    page = page.child(absence_section(s, t, &m, summary));
                    match whatif::whatif_section(s, t, &m, summary) {
                        Some(section) => page.child(section),
                        None => page,
                    }
                }
                None => page.child(missing_section(
                    t,
                    "absence/none",
                    &i18n::t(tr, k::ABSENCE_HEADING),
                    &i18n::t(tr, k::ABSENCE_NONE_TITLE),
                    &i18n::t(tr, k::ABSENCE_NONE_BODY),
                    &m,
                )),
            };
            if s.grades.is_empty() {
                page.child(missing_section(
                    t,
                    "grades/none",
                    &i18n::t(tr, k::ABSENCE_GRADES_HEADING),
                    &i18n::t(tr, k::ABSENCE_GRADES_NONE_TITLE),
                    &i18n::t(tr, k::ABSENCE_GRADES_NONE_BODY),
                    &m,
                ))
            } else {
                let page = page.child(grades_section(s, t, &m));
                match grades_whatif::section(s, t, &m) {
                    Some(section) => page.child(section),
                    None => page,
                }
            }
        }
    };

    col()
        .key("absence")
        .role("region")
        .label(i18n::t(tr, k::VIEW_ABSENCE))
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .items_center()
        .child(page)
}

fn section_heading(t: &Theme, m: &Metrics, key: &str, title: &str) -> El {
    text(title.to_owned())
        .key(key)
        .role("heading")
        .level(2)
        .font(ty::sized(m.heading_px, 650.0))
        .color(t.text_primary)
}

fn expired_banner(tr: &I18n, t: &Theme) -> El {
    row()
        .key("absence/expired-banner")
        .w_full()
        .gap(space::S3)
        .center_y()
        .px(space::S4)
        .py(space::S3)
        .radius(radius::LG - 2.0)
        .fill(t.bg_surface.mix(t.status_changed, 0.1))
        .border(1.0, t.status_changed.alpha(0.4))
        .child(
            el().a11y_hidden()
                .child(glyph(Glyph::Alert, 16.0, t.status_changed_text)),
        )
        .child(
            text(i18n::t(tr, k::ABSENCE_EXPIRED_BANNER))
                .font(ty::sm(500.0))
                .color(t.text_primary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            button(
                t,
                "absence/reconnect",
                &i18n::t(tr, k::ASSIGNMENTS_RECONNECT_BUTTON),
                ButtonKind::Ghost,
            )
            .border(1.0, t.border_subtle)
            .on_press(|s: &mut App| s.connect_microsoft()),
        )
}

/// A card surface shared by every block of the page.
fn card() -> El {
    col().w_full().px(space::S4).radius(radius::LG - 2.0)
}

fn surface(t: &Theme, el: El) -> El {
    el.fill(t.bg_surface).border(1.0, t.border_subtle)
}

/// A section that has nothing to list yet: its heading with a short note under it.
fn missing_section(
    t: &Theme,
    key: &str,
    heading: &str,
    title: &str,
    body: &str,
    m: &Metrics,
) -> El {
    col()
        .key(key)
        .w_full()
        .gap(space::S3)
        .child(section_heading(t, m, &format!("{key}/heading"), heading))
        .child(surface(
            t,
            card()
                .py(space::S4)
                .gap(space::S1)
                .child(
                    text(title.to_owned())
                        .font(ty::sized(m.title_px, 650.0))
                        .color(t.text_primary)
                        .wrap(),
                )
                .child(
                    text(body.to_owned())
                        .font(ty::sized(m.meta_px, 400.0))
                        .color(t.text_secondary)
                        .wrap(),
                ),
        ))
}

// --- exams ----------------------------------------------------------------------------------------

fn exams_section(s: &App, t: &Theme, m: &Metrics, exams: &[&Exam]) -> El {
    let tr = s.tr();
    let mut list = col()
        .key("absence/exams")
        .role("list")
        .label(i18n::t(tr, k::ABSENCE_EXAMS_LIST_LABEL))
        .w_full()
        .gap(space::S2);
    for exam in exams {
        list = list.child(exam_row(s, t, m, exam));
    }
    col()
        .key("absence/exams-section")
        .w_full()
        .gap(space::S3)
        .child(section_heading(
            t,
            m,
            "absence/exams-heading",
            &i18n::t(tr, k::ABSENCE_EXAMS_HEADING),
        ))
        .child(list)
}

fn exam_row(s: &App, t: &Theme, m: &Metrics, exam: &Exam) -> El {
    let tr = s.tr();
    let subject = exam_subject(tr, exam);
    let slots: Vec<&TimeRange> = exam.activities.iter().map(|a| &a.time).collect();
    let next = next_slot(exam, s.now);
    let kind = exam_type_label(tr, exam);
    let form = exam_form_label(tr, exam);
    let rooms = (!exam.examination_rooms.is_empty()).then(|| {
        i18n::fmt(
            tr,
            k::ABSENCE_EXAM_ROOM,
            &[("rooms", &exam.examination_rooms.join(", "))],
        )
    });
    let prep = (!exam.preparation_rooms.is_empty()).then(|| {
        i18n::fmt(
            tr,
            k::ABSENCE_EXAM_PREP_ROOM,
            &[("rooms", &exam.preparation_rooms.join(", "))],
        )
    });
    let when = next.map(|slot| relative_text(tr, s.now, slot));
    let slot_lines: Vec<String> = slots.iter().map(|slot| slot_text(tr, slot)).collect();

    // Spoken: kind, subject, form, every slot, rooms.
    let mut spoken = vec![format!(
        "{}: {subject}",
        kind.clone()
            .unwrap_or_else(|| i18n::t(tr, k::ABSENCE_EXAM_UNNAMED))
    )];
    spoken.extend(form.clone());
    spoken.extend(slot_lines.iter().map(|l| timeline::speakable(tr, l)));
    spoken.extend(rooms.clone());
    spoken.extend(prep.clone());

    let tile = row()
        .size(m.tile, m.tile)
        .min_w(m.tile)
        .center()
        .radius(radius::LG - 2.0)
        .fill(t.status_changed.alpha(0.16))
        .a11y_hidden()
        .child(glyph(Glyph::ClipboardList, m.glyph, t.status_changed_text));

    let mut badges = row().gap(space::S2).center_y().flex_wrap();
    if let Some(kind) = &kind {
        badges = badges.child(muted_badge_sized(t, kind, m.chip_px));
    }
    if let Some(form) = &form {
        badges = badges.child(muted_badge_sized(t, form, m.chip_px));
    }
    let when_text = |when: String| {
        text(when)
            .a11y_hidden()
            .font(ty::sized(m.meta_px, 650.0))
            .color(t.status_changed_text)
    };
    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S1)
        .a11y_hidden()
        .children(m.phone.then(|| when.clone().map(when_text)).flatten())
        .child(
            row()
                .gap(space::S2)
                .center_y()
                .flex_wrap()
                .child(dot(8.0, t.subject_hue(&subject)))
                .child(
                    text(subject.clone())
                        .font(ty::sized(m.title_px, 650.0))
                        .color(t.text_primary)
                        .wrap(),
                )
                .child(badges),
        );
    for line in &slot_lines {
        body = body.child(
            text(line.clone())
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_primary)
                .wrap(),
        );
    }
    let place: Vec<String> = rooms.iter().chain(prep.iter()).cloned().collect();
    if !place.is_empty() {
        body = body.child(
            text(place.join(" · "))
                .font(ty::sized(m.meta_px, 400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }

    let mut r = surface(
        t,
        row()
            .key(format!("absence/exam/{}", exam.id.0))
            .role("listitem")
            .label(spoken.join(". "))
            .w_full()
            .gap(space::S3)
            .px(space::S4)
            .py(m.row_py)
            .center_y()
            .radius(radius::LG - 2.0),
    )
    .child(tile)
    .child(body);
    if let Some(when) = when.filter(|_| !m.phone) {
        r = r.child(
            when_text(when)
                .align(Align::End)
                .w(m.when_w)
                .min_w(m.when_w * 0.6)
                .wrap(),
        );
    }
    r
}

// --- absence --------------------------------------------------------------------------------------

fn absence_section(s: &App, t: &Theme, m: &Metrics, summary: &AbsenceSummary) -> El {
    let tr = s.tr();
    let mut section = col()
        .key("absence/section")
        .w_full()
        .gap(space::S3)
        .child(section_heading(
            t,
            m,
            "absence/heading",
            &i18n::t(tr, k::ABSENCE_HEADING),
        ))
        .child(overall_card(s, t, m, summary));
    if !summary.per_subject.is_empty() {
        section = section
            .child(charts::subject_chart(
                s,
                t,
                m,
                summary,
                None,
                "absence/chart",
                false,
            ))
            .child(subject_table(s, t, m, summary));
    }
    section
}

/// The spoken form of the total, for the card's accessible name.
fn overall_spoken(tr: &I18n, summary: &AbsenceSummary) -> String {
    let mark = percent_whole(tr, MARK_PERCENT);
    let mut parts = Vec::new();
    match valid(summary.overall_percent) {
        Some(v) => {
            parts.push(format!(
                "{} {}",
                i18n::t(tr, k::ABSENCE_OVERALL_LABEL),
                percent_spoken(tr, v)
            ));
            parts.push(i18n::fmt(
                tr,
                if is_marked(v) {
                    k::ABSENCE_ABOVE_SPOKEN
                } else {
                    k::ABSENCE_BELOW_SPOKEN
                },
                &[("mark", &mark)],
            ));
        }
        None => parts.push(i18n::t(tr, k::ABSENCE_OVERALL_UNKNOWN)),
    }
    parts.push(i18n::count(
        tr,
        p::ABSENCE_A11Y_REGISTRATIONS,
        count_of(summary.overall_registrations),
        &[],
    ));
    parts.push(i18n::count(
        tr,
        p::ABSENCE_A11Y_PARTIAL,
        count_of(summary.overall_partial_registrations),
        &[],
    ));
    if let Some(hours) = summary.overall_hours.and_then(|h| duration_spoken(tr, h)) {
        parts.push(hours);
    }
    parts.join(". ")
}

/// A thin gauge from 0 to [`GAUGE_MAX`] percent with the marked line ticked on it. The fill is
/// exactly its share of the track (like the chart's `bar`): a minimum width would break the
/// fill/remainder proportion and pull the fill off the marked line.
fn gauge(t: &Theme, tr: &I18n, percent: f64) -> El {
    let marked = is_marked(percent);
    let ink = if marked {
        t.status_changed
    } else {
        t.accent_primary
    };
    let filled = percent.clamp(0.0, GAUGE_MAX);
    let mut fill_layer = row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    if filled > 0.0 {
        fill_layer = fill_layer.child(
            el().key("absence/gauge/fill")
                .grow(filled as f32)
                .h_full()
                .radius(4.0)
                .fill(ink),
        );
    }
    fill_layer = fill_layer.child(
        el().key("absence/gauge/rest")
            .grow((GAUGE_MAX - filled) as f32)
            .h_full(),
    );
    // The tick: a hairline at the marked line, drawn by splitting the track into the two spans.
    let tick_layer = row()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(el().grow(MARK_PERCENT as f32).h_full())
        .child(el().w(2.0).h_full().fill(t.text_secondary))
        .child(el().grow((GAUGE_MAX - MARK_PERCENT) as f32).h_full());
    let track = row()
        .w_full()
        .h(8.0)
        .radius(4.0)
        .fill(t.bg_elevated)
        .border(1.0, t.border_subtle)
        .a11y_hidden()
        .child(fill_layer)
        .child(tick_layer);
    // Its caption sits under the tick, ending where the tick is.
    let caption = row()
        .w_full()
        .a11y_hidden()
        .child(
            row()
                .grow(MARK_PERCENT as f32)
                .justify_end()
                .pr(space::S1)
                .child(
                    text(percent_whole(tr, MARK_PERCENT))
                        .font(ty::xs(500.0))
                        .color(t.text_secondary),
                ),
        )
        .child(el().grow((GAUGE_MAX - MARK_PERCENT) as f32));
    col().w_full().gap(space::S1).child(track).child(caption)
}

fn stat_block(t: &Theme, m: &Metrics, key: &str, value: String, label: String) -> El {
    col()
        .gap(2.0)
        .a11y_hidden()
        .child(
            text(value)
                .key(key)
                .font(ty::sized(m.stat_px, 700.0))
                .color(t.text_primary),
        )
        .child(
            text(label)
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary),
        )
}

fn overall_card(s: &App, t: &Theme, m: &Metrics, summary: &AbsenceSummary) -> El {
    let tr = s.tr();
    let percent = valid(summary.overall_percent);
    let marked = percent.is_some_and(is_marked);
    let mark = percent_whole(tr, MARK_PERCENT);

    let figure = text(percent.map_or_else(|| DASH.to_owned(), |v| percent_text(tr, v)))
        .key("absence/total")
        .font(ty::sized(m.figure_px, 700.0))
        .color(if marked {
            t.status_changed_text
        } else {
            t.text_primary
        });
    let mut head = row().gap(space::S3).center_y().flex_wrap().child(figure);
    if let Some(v) = percent {
        head = head.child(if is_marked(v) {
            badge_sized(
                &i18n::fmt(tr, k::ABSENCE_ABOVE, &[("mark", &mark)]),
                t.status_changed,
                t.status_changed_text,
                m.chip_px,
            )
        } else {
            muted_badge_sized(
                t,
                &i18n::fmt(tr, k::ABSENCE_BELOW, &[("mark", &mark)]),
                m.chip_px,
            )
        });
    } else {
        head = head.child(muted_badge_sized(
            t,
            &i18n::t(tr, k::ABSENCE_TOTAL_UNKNOWN),
            m.chip_px,
        ));
    }
    let mut left = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S2)
        .a11y_hidden()
        .child(
            text(i18n::t(tr, k::ABSENCE_TOTAL))
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.text_secondary),
        )
        .child(head);
    if let Some(v) = percent {
        left = left.child(gauge(t, tr, v));
    }
    left = left.child(
        text(i18n::fmt(tr, k::ABSENCE_MARK_NOTE, &[("mark", &mark)]))
            .font(ty::sized(m.meta_px - 1.0, 400.0))
            .color(t.text_secondary)
            .wrap(),
    );

    let mut stats = row()
        .gap(space::S6)
        .flex_wrap()
        .a11y_hidden()
        .child(stat_block(
            t,
            m,
            "absence/stat/registrations",
            summary.overall_registrations.to_string(),
            i18n::t(tr, k::ABSENCE_STAT_REGISTRATIONS),
        ));
    stats = stats.child(stat_block(
        t,
        m,
        "absence/stat/partial",
        summary.overall_partial_registrations.to_string(),
        i18n::t(tr, k::ABSENCE_STAT_PARTIAL),
    ));
    if let Some(hours) = summary.overall_hours.and_then(|h| duration_text(tr, h)) {
        stats = stats.child(stat_block(
            t,
            m,
            "absence/stat/hours",
            hours,
            i18n::t(tr, k::ABSENCE_STAT_HOURS),
        ));
    }

    let body = if m.narrow {
        col().gap(space::S4).child(left).child(stats)
    } else {
        row()
            .gap(space::S6)
            .items_start()
            .child(left)
            .child(stats.shrink())
    };
    surface(
        t,
        card()
            .key("absence/overall")
            .role("group")
            .label(overall_spoken(tr, summary))
            .py(space::S4)
            .child(body),
    )
}

/// One subject row in words: absence, hours, registrations and whether it is marked.
fn subject_spoken(tr: &I18n, row: &SubjectAbsence) -> String {
    let mut parts = vec![subject_name(row).to_owned()];
    parts.push(match valid(row.percent) {
        Some(v) => i18n::fmt(
            tr,
            k::ABSENCE_A11Y_ABSENCE,
            &[("value", &percent_spoken(tr, v))],
        ),
        None => i18n::t(tr, k::ABSENCE_A11Y_ABSENCE_UNKNOWN),
    });
    if valid(row.percent).is_some_and(is_marked) {
        parts.push(i18n::fmt(
            tr,
            k::ABSENCE_ABOVE_SPOKEN,
            &[("mark", &percent_whole(tr, MARK_PERCENT))],
        ));
    }
    parts.push(
        row.hours
            .and_then(|h| duration_spoken(tr, h))
            .unwrap_or_else(|| i18n::t(tr, k::ABSENCE_A11Y_HOURS_UNKNOWN)),
    );
    parts.push(i18n::count(
        tr,
        p::ABSENCE_A11Y_REGISTRATIONS,
        count_of(row.registrations),
        &[],
    ));
    parts.push(i18n::count(
        tr,
        p::ABSENCE_A11Y_PARTIAL,
        count_of(row.partial_registrations),
        &[],
    ));
    parts.join(". ")
}

fn cell(t: &Theme, m: &Metrics, width: f32, label: String, strong: bool) -> El {
    text(label)
        .font(ty::sized(m.meta_px, if strong { 650.0 } else { 500.0 }))
        .color(if strong {
            t.text_primary
        } else {
            t.text_secondary
        })
        .align(Align::End)
        .w(width)
        .min_w(width)
}

fn head_cell(t: &Theme, m: &Metrics, width: f32, label: String) -> El {
    text(label)
        .font(ty::sized(m.meta_px - 1.0, 600.0))
        .color(t.text_secondary)
        .align(Align::End)
        .w(width)
        .min_w(width)
        .wrap()
}

fn subject_table(s: &App, t: &Theme, m: &Metrics, summary: &AbsenceSummary) -> El {
    let tr = s.tr();
    let mut list = col()
        .key("absence/subjects")
        .role("list")
        .label(i18n::t(tr, k::ABSENCE_SUBJECTS_LIST_LABEL))
        .w_full()
        .gap(space::S2);
    if !m.narrow {
        let percent_w = m.col_badge + space::S2 + m.col_percent;
        list = list.child(
            row()
                .key("absence/subjects/head")
                .a11y_hidden()
                .w_full()
                .px(space::S4)
                .gap(space::S3)
                .items_end()
                .child(
                    text(i18n::t(tr, k::ABSENCE_COL_SUBJECT))
                        .font(ty::sized(m.meta_px - 1.0, 600.0))
                        .color(t.text_secondary)
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(head_cell(
                    t,
                    m,
                    percent_w,
                    i18n::t(tr, k::ABSENCE_COL_ABSENCE),
                ))
                .child(head_cell(
                    t,
                    m,
                    m.col_hours,
                    i18n::t(tr, k::ABSENCE_COL_HOURS),
                ))
                .child(head_cell(
                    t,
                    m,
                    m.col_regs,
                    i18n::t(tr, k::ABSENCE_COL_REGISTRATIONS),
                ))
                .child(head_cell(
                    t,
                    m,
                    m.col_partial,
                    i18n::t(tr, k::ABSENCE_COL_PARTIAL),
                )),
        );
    }
    for (index, entry) in ranked(summary) {
        list = list.child(subject_row(s, t, m, index, entry));
    }
    col()
        .key("absence/subjects-section")
        .w_full()
        .gap(space::S2)
        .child(
            text(i18n::t(tr, k::ABSENCE_SUBJECTS_HEADING))
                .key("absence/subjects-heading")
                .role("heading")
                .level(3)
                .font(ty::sized(m.meta_px, 650.0))
                .color(t.text_secondary)
                .px(space::S1),
        )
        .child(list)
}

fn subject_row(s: &App, t: &Theme, m: &Metrics, index: usize, entry: &SubjectAbsence) -> El {
    let tr = s.tr();
    let name = subject_name(entry).to_owned();
    let percent = valid(entry.percent);
    let marked = percent.is_some_and(is_marked);
    let percent_label = percent.map_or_else(|| DASH.to_owned(), |v| percent_text(tr, v));
    let hours_label = entry
        .hours
        .and_then(|h| duration_text(tr, h))
        .unwrap_or_else(|| DASH.to_owned());
    let flag = marked.then(|| {
        badge_sized(
            &i18n::fmt(
                tr,
                k::ABSENCE_ABOVE,
                &[("mark", &percent_whole(tr, MARK_PERCENT))],
            ),
            t.status_changed,
            t.status_changed_text,
            m.chip_px,
        )
    });

    let mut label = row()
        .gap(space::S2)
        .center_y()
        .grow(1.0)
        .min_w(0.0)
        .child(dot(8.0, t.subject_hue(&name)));
    let mut names = col().gap(2.0).grow(1.0).min_w(0.0).child(
        text(name)
            .font(ty::sized(m.title_px, 650.0))
            .color(t.text_primary)
            .wrap(),
    );
    if let Some(class) = class_note(entry) {
        names = names.child(
            text(class.to_owned())
                .font(ty::sized(m.meta_px - 1.0, 400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }
    label = label.child(names);

    let body = if m.narrow {
        // One column: the name and the figure, then the counts in words.
        let counts = [
            hours_label,
            i18n::count(
                tr,
                p::ABSENCE_A11Y_REGISTRATIONS,
                count_of(entry.registrations),
                &[],
            ),
            i18n::count(
                tr,
                p::ABSENCE_A11Y_PARTIAL,
                count_of(entry.partial_registrations),
                &[],
            ),
        ];
        let mut figure = row().gap(space::S2).center_y();
        figure = figure.children(flag);
        figure = figure.child(
            text(percent_label)
                .font(ty::sized(m.title_px, 700.0))
                .color(if marked {
                    t.status_changed_text
                } else {
                    t.text_primary
                }),
        );
        col()
            .a11y_hidden()
            .grow(1.0)
            .min_w(0.0)
            .gap(space::S1)
            .child(row().gap(space::S3).center_y().child(label).child(figure))
            .child(
                text(counts.join(" · "))
                    .font(ty::sized(m.meta_px, 500.0))
                    .color(t.text_secondary)
                    .wrap(),
            )
    } else {
        let mut percent_cell = row()
            .gap(space::S2)
            .center_y()
            .justify_end()
            .w(m.col_badge + space::S2 + m.col_percent)
            .min_w(m.col_badge + space::S2 + m.col_percent);
        percent_cell = percent_cell.children(flag);
        percent_cell = percent_cell.child(
            text(percent_label)
                .font(ty::sized(m.meta_px, 700.0))
                .color(if marked {
                    t.status_changed_text
                } else {
                    t.text_primary
                })
                .align(Align::End)
                .w(m.col_percent)
                .min_w(m.col_percent),
        );
        row()
            .a11y_hidden()
            .grow(1.0)
            .min_w(0.0)
            .gap(space::S3)
            .center_y()
            .child(label)
            .child(percent_cell)
            .child(cell(t, m, m.col_hours, hours_label, false))
            .child(cell(
                t,
                m,
                m.col_regs,
                entry.registrations.to_string(),
                false,
            ))
            .child(cell(
                t,
                m,
                m.col_partial,
                entry.partial_registrations.to_string(),
                false,
            ))
    };

    let mut r = surface(
        t,
        row()
            .key(format!("absence/subject/{index}"))
            .role("listitem")
            .label(subject_spoken(tr, entry))
            .w_full()
            .px(space::S4)
            .py(m.row_py)
            .center_y()
            .radius(radius::LG - 2.0),
    )
    .child(body);
    if marked {
        r = r.child(accent_bar(t.status_changed));
    }
    r
}

fn accent_bar(color: rune::Color) -> El {
    el().pin(Some(0.0), Some(10.0), None, Some(10.0))
        .w(3.0)
        .radius(1.5)
        .fill(color)
}

// --- grades ---------------------------------------------------------------------------------------

/// One grade in words: the value, its kind, the date and the comment.
fn grade_spoken(tr: &I18n, grade: &Grade, latest: bool) -> String {
    let value = if grade.grade_label.trim().is_empty() {
        i18n::t(tr, k::ABSENCE_GRADE_NONE)
    } else {
        grade_text(&grade.grade_label)
    };
    let mut parts = vec![if latest {
        i18n::fmt(tr, k::ABSENCE_LATEST_SPOKEN, &[("grade", &value)])
    } else {
        value
    }];
    parts.push(kind_label(tr, grade));
    parts.extend(grade_date(tr, grade));
    if let Some(comment) = comment_of(grade) {
        parts.push(i18n::fmt(
            tr,
            k::ABSENCE_COMMENT_SPOKEN,
            &[("comment", &comment)],
        ));
    }
    parts.join(". ")
}

fn grades_section(s: &App, t: &Theme, m: &Metrics) -> El {
    let tr = s.tr();
    let groups = by_subject(&s.grades);
    let mut section = col()
        .key("grades/section")
        .w_full()
        .gap(space::S3)
        .child(section_heading(
            t,
            m,
            "grades/heading",
            &i18n::t(tr, k::ABSENCE_GRADES_HEADING),
        ));
    if let Some(mean) = average(&groups) {
        section = section.child(average_card(s, t, m, mean));
    }
    let mut list = col()
        .key("grades/list")
        .role("list")
        .label(i18n::t(tr, k::ABSENCE_GRADES_LIST_LABEL))
        .w_full()
        .gap(space::S3);
    for (index, group) in groups.iter().enumerate() {
        list = list.child(subject_card(s, t, m, index, group));
    }
    section.child(list)
}

fn average_card(s: &App, t: &Theme, m: &Metrics, mean: f64) -> El {
    let tr = s.tr();
    let value = number(tr, mean, 1);
    let title = i18n::t(tr, k::ABSENCE_AVERAGE_TITLE);
    let note = i18n::t(tr, k::ABSENCE_AVERAGE_NOTE);
    surface(
        t,
        card()
            .key("grades/average")
            .role("group")
            .label(i18n::fmt(
                tr,
                k::ABSENCE_AVERAGE_SPOKEN,
                &[("value", &value), ("note", &note)],
            ))
            .py(space::S3)
            .child(
                row()
                    .gap(space::S4)
                    .center_y()
                    .a11y_hidden()
                    .child(
                        text(value)
                            .font(ty::sized(m.stat_px, 700.0))
                            .color(t.text_primary),
                    )
                    .child(
                        col()
                            .gap(2.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                text(title)
                                    .font(ty::sized(m.meta_px, 650.0))
                                    .color(t.text_primary),
                            )
                            .child(
                                text(note)
                                    .font(ty::sized(m.meta_px - 1.0, 400.0))
                                    .color(t.text_secondary)
                                    .wrap(),
                            ),
                    ),
            ),
    )
}

/// The grade's label in its disc; a long label (a pass/fail word) drops to a smaller size.
fn grade_disc(t: &Theme, m: &Metrics, grade: &Grade, key: String) -> El {
    let label = grade_text(&grade.grade_label);
    let on_scale = grade_value(&grade.grade_label).is_some();
    let px = if label.chars().count() <= 3 {
        m.grade_px
    } else {
        (m.grade_px * 0.55).round()
    };
    let w = if on_scale || label == DASH {
        m.disc
    } else {
        m.disc * 1.5
    };
    row()
        .size(w, m.disc)
        .min_w(w)
        .center()
        .radius(radius::LG)
        .fill(t.bg_elevated)
        .border(1.0, t.border_subtle)
        .a11y_hidden()
        .child(
            text(label)
                .key(key)
                .font(ty::sized(px, 700.0))
                .color(if on_scale {
                    t.text_primary
                } else {
                    t.text_secondary
                })
                .align(Align::Center),
        )
}

fn kind_and_date(t: &Theme, m: &Metrics, tr: &I18n, grade: &Grade) -> El {
    let mut line = row()
        .gap(space::S2)
        .center_y()
        .flex_wrap()
        .child(muted_badge_sized(t, &kind_label(tr, grade), m.chip_px));
    if let Some(date) = grade_date(tr, grade) {
        line = line.child(
            text(date)
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary),
        );
    }
    line
}

fn subject_card(s: &App, t: &Theme, m: &Metrics, index: usize, group: &SubjectGrades<'_>) -> El {
    let tr = s.tr();
    let Some((latest, earlier)) = group.grades.split_first() else {
        return el();
    };
    let latest_block = row()
        .key(format!("grades/{index}/latest"))
        .role("group")
        .label(grade_spoken(tr, latest, true))
        .w_full()
        .gap(space::S4)
        .items_start()
        .child(
            col()
                .a11y_hidden()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::S2)
                .child(
                    row()
                        .gap(space::S2)
                        .center_y()
                        .child(dot(8.0, t.subject_hue(group.subject)))
                        .child(
                            text(group.subject.to_owned())
                                .font(ty::sized(m.title_px + 2.0, 650.0))
                                .color(t.text_primary)
                                .wrap()
                                .grow(1.0)
                                .min_w(0.0),
                        ),
                )
                .child(kind_and_date(t, m, tr, latest))
                .children(comment_of(latest).map(|c| {
                    text(c.to_owned())
                        .font(ty::sized(m.meta_px, 400.0))
                        .color(t.text_primary.mix(t.text_secondary, 0.35))
                        .wrap()
                })),
        )
        .child(
            col()
                .a11y_hidden()
                .items_center()
                .gap(2.0)
                .child(grade_disc(
                    t,
                    m,
                    latest,
                    format!("grades/{index}/latest-disc"),
                ))
                .child(
                    text(i18n::t(tr, k::ABSENCE_LATEST))
                        .font(ty::xs(500.0))
                        .color(t.text_secondary),
                ),
        );

    let mut card_el = surface(
        t,
        col()
            .key(format!("grades/{index}"))
            .role("group")
            .label(group.subject.to_owned())
            .w_full()
            .px(space::S4)
            .py(space::S3)
            .gap(space::S3)
            .radius(radius::LG - 2.0),
    )
    .child(latest_block);

    if let Some(chart) = charts::trend_chart(t, m, tr, group, format!("grades/{index}/trend")) {
        card_el = card_el.child(chart);
    }

    if !earlier.is_empty() {
        let mut history = col()
            .key(format!("grades/{index}/history"))
            .role("list")
            .label(i18n::fmt(
                tr,
                k::ABSENCE_GRADES_HISTORY_LABEL,
                &[("subject", &group.subject)],
            ))
            .w_full()
            .gap(space::S2);
        for (n, grade) in earlier.iter().enumerate() {
            history = history.child(history_row(t, m, tr, index, n, grade));
        }
        card_el = card_el.child(rule(t)).child(history);
    }
    card_el
}

fn history_row(t: &Theme, m: &Metrics, tr: &I18n, index: usize, n: usize, grade: &Grade) -> El {
    let label = grade_text(&grade.grade_label);
    let on_scale = grade_value(&grade.grade_label).is_some();
    let value = text(label)
        .font(ty::sized(m.title_px + 2.0, 700.0))
        .color(if on_scale {
            t.text_primary
        } else {
            t.text_secondary
        })
        .align(Align::Center)
        .w(m.disc * 0.7)
        .min_w(m.disc * 0.7);
    let mut body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(kind_and_date(t, m, tr, grade));
    if let Some(comment) = comment_of(grade) {
        body = body.child(
            text(comment.to_owned())
                .font(ty::sized(m.meta_px, 400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }
    row()
        .key(format!("grades/{index}/history/{n}"))
        .role("listitem")
        .label(grade_spoken(tr, grade, false))
        .w_full()
        .gap(space::S3)
        .items_start()
        .child(row().a11y_hidden().child(value))
        .child(body.a11y_hidden())
}

// --- empty states ---------------------------------------------------------------------------------

/// Icon, title, body, optional hint and button (label and key) of an empty state.
struct EmptyText {
    glyph: Glyph,
    title: String,
    body: String,
    hint: Option<String>,
    action: Option<String>,
}

fn empty_text(tr: &I18n, empty: Empty) -> EmptyText {
    let connect_hint = || Some(i18n::t(tr, k::ASSIGNMENTS_CONNECT_HINT));
    match empty {
        Empty::Connect => EmptyText {
            glyph: Glyph::GraduationCap,
            title: i18n::t(tr, k::ABSENCE_CONNECT_TITLE),
            body: i18n::t(tr, k::ABSENCE_CONNECT_BODY),
            hint: connect_hint(),
            action: Some(i18n::t(tr, k::ASSIGNMENTS_CONNECT_BUTTON)),
        },
        Empty::Expired => EmptyText {
            glyph: Glyph::Alert,
            title: i18n::t(tr, k::ASSIGNMENTS_EXPIRED_TITLE),
            body: i18n::t(tr, k::ABSENCE_EXPIRED_BODY),
            hint: connect_hint(),
            action: Some(i18n::t(tr, k::ASSIGNMENTS_RECONNECT_BUTTON)),
        },
        Empty::Pending => EmptyText {
            glyph: Glyph::Lock,
            title: i18n::t(tr, k::ASSIGNMENTS_PENDING_TITLE),
            body: i18n::t(tr, k::ASSIGNMENTS_PENDING_BODY),
            hint: None,
            action: Some(i18n::t(tr, k::ASSIGNMENTS_PENDING_BUTTON)),
        },
        Empty::Waiting => EmptyText {
            glyph: Glyph::Clock,
            title: i18n::t(tr, k::ABSENCE_WAITING_TITLE),
            body: i18n::t(tr, k::ABSENCE_WAITING_BODY),
            hint: None,
            action: None,
        },
    }
}

fn empty_view(s: &App, t: &Theme, empty: Empty) -> El {
    let text_of = empty_text(s.tr(), empty);
    let mut card_el = col()
        .key("absence/empty")
        .w_full()
        .max_w(520.0)
        .items_center()
        .gap(space::S3)
        .py(space::S6)
        .child(
            row()
                .size(64.0, 64.0)
                .center()
                .radius(radius::LG + 6.0)
                .fill(t.bg_surface)
                .border(1.0, t.border_subtle)
                .a11y_hidden()
                .child(glyph(text_of.glyph, 28.0, t.text_secondary)),
        )
        .child(
            text(text_of.title)
                .key("absence/empty-title")
                .role("heading")
                .level(2)
                .font(ty::lg(650.0))
                .color(t.text_primary)
                .align(Align::Center)
                .w_full()
                .wrap()
                .mt(space::S2),
        )
        .child(
            text(text_of.body)
                .font(ty::base(400.0))
                .color(t.text_secondary)
                .align(Align::Center)
                .w_full()
                .wrap(),
        );
    if let Some(label) = text_of.action {
        let primary = button(t, "absence/connect", &label, ButtonKind::Primary).mt(space::S2);
        card_el = card_el.child(match empty {
            Empty::Pending => primary.on_press(|s: &mut App| s.show_microsoft_code()),
            _ => primary.on_press(|s: &mut App| s.connect_microsoft()),
        });
    }
    if let Some(hint) = text_of.hint {
        card_el = card_el.child(
            text(hint)
                .font(ty::sm(400.0))
                .color(t.text_secondary.alpha(0.85))
                .align(Align::Center)
                .w_full()
                .wrap()
                .mt(space::S1),
        );
    }
    // Centred in the room the exams (if any) leave.
    col()
        .w_full()
        .grow(1.0)
        .min_h(320.0)
        .center()
        .child(card_el)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn en() -> I18n {
        i18n::translator()
    }

    fn da() -> I18n {
        let tr = i18n::translator();
        tr.set_locale(tr.find_locale("da").unwrap_or(0));
        tr
    }

    #[test]
    fn percentages_use_the_language_s_decimal_mark() {
        assert_eq!(percent_text(&en(), 5.5), "5.5%");
        assert_eq!(percent_text(&da(), 5.5), "5,5\u{a0}%");
        assert_eq!(percent_whole(&en(), MARK_PERCENT), "10%");
        assert_eq!(percent_whole(&da(), MARK_PERCENT), "10\u{a0}%");
        assert_eq!(percent_spoken(&da(), 12.0), "12,0 procent");
    }

    #[test]
    fn durations_split_into_hours_and_minutes() {
        let tr = en();
        assert_eq!(duration_text(&tr, 3.5).as_deref(), Some("3 h 30 min"));
        assert_eq!(duration_text(&tr, 2.0).as_deref(), Some("2 h"));
        assert_eq!(duration_text(&tr, 0.25).as_deref(), Some("15 min"));
        assert_eq!(duration_text(&tr, 0.0).as_deref(), Some("0 min"));
        assert_eq!(duration_text(&tr, f64::NAN), None);
        assert_eq!(duration_text(&tr, -1.0), None);
        assert_eq!(
            duration_spoken(&tr, 1.0 + 1.0 / 60.0).as_deref(),
            Some("1 hour 1 minute")
        );
        assert_eq!(duration_text(&da(), 9.5).as_deref(), Some("9 t 30 min"));
    }

    #[test]
    fn subjects_are_ranked_by_percent_with_missing_values_last() {
        let work = demo::statistics(jiff::civil::date(2026, 12, 7));
        let order: Vec<&str> = ranked(&work.absence)
            .into_iter()
            .map(|(_, r)| r.subject.as_str())
            .collect();
        assert_eq!(
            order,
            [
                "Kemi C",
                "Matematik A",
                "Dansk A",
                "Fysik B",
                "Engelsk B",
                "Historie B",
                "Idræt C"
            ]
        );
        // The element key follows the position the API sent, not the rank.
        let first = ranked(&work.absence)[0].0;
        assert_eq!(work.absence.per_subject[first].subject, "Kemi C");
    }

    #[test]
    fn an_impossible_percentage_counts_as_missing() {
        assert_eq!(valid(Some(f64::NAN)), None);
        assert_eq!(valid(Some(-1.0)), None);
        assert_eq!(valid(Some(0.0)), Some(0.0));
        assert_eq!(valid(None), None);
        assert!(is_marked(10.0));
        assert!(!is_marked(9.99));
    }

    #[test]
    fn the_seven_step_scale_is_recognised_and_written_canonically() {
        for (label, value) in [
            ("12", 12),
            ("10", 10),
            ("7", 7),
            ("4", 4),
            ("02", 2),
            ("2", 2),
            ("00", 0),
            ("-3", -3),
            ("\u{2212}3", -3),
            (" 7 ", 7),
        ] {
            assert_eq!(grade_value(label), Some(value), "{label:?}");
        }
        assert_eq!(grade_value(""), None);
        assert_eq!(grade_value("Bestået"), None);
        assert_eq!(grade_value("11"), None);
        assert_eq!(grade_text("2"), "02");
        assert_eq!(grade_text("0"), "00");
        assert_eq!(grade_text("\u{2212}3"), "-3");
        assert_eq!(grade_text("Bestået"), "Bestået");
        assert_eq!(grade_text("  "), DASH);
    }

    #[test]
    fn grades_group_per_subject_newest_first() {
        let work = demo::statistics(jiff::civil::date(2026, 12, 7));
        let groups = by_subject(&work.grades);
        let subjects: Vec<&str> = groups.iter().map(|g| g.subject).collect();
        assert_eq!(
            subjects,
            [
                "Dansk A",
                "Engelsk B",
                "Fysik B",
                "Historie B",
                "Kemi C",
                "Matematik A"
            ]
        );
        let maths = &groups[5];
        let labels: Vec<&str> = maths
            .grades
            .iter()
            .map(|g| g.grade_label.as_str())
            .collect();
        assert_eq!(
            labels,
            ["10", "7", "10"],
            "newest first: Dec, Oct, last June"
        );
        assert!(
            maths
                .grades
                .windows(2)
                .all(|w| w[0].given_at >= w[1].given_at)
        );
    }

    #[test]
    fn the_average_covers_only_scale_grades_and_needs_two_subjects() {
        let work = demo::statistics(jiff::civil::date(2026, 12, 7));
        let groups = by_subject(&work.grades);
        // 10 (Matematik), 12 (Dansk), 10 (Engelsk), 4 (Fysik), 2 (Historie), 7 (Kemi: the newest
        // grade has no label, the one before it counts).
        assert_eq!(average(&groups), Some(7.5));

        let one: Vec<Grade> = work.grades.iter().take(1).cloned().collect();
        assert_eq!(
            average(&by_subject(&one)),
            None,
            "one subject is no average"
        );

        let words = vec![
            Grade {
                grade_label: "Bestået".to_owned(),
                ..work.grades[0].clone()
            },
            Grade {
                grade_label: String::new(),
                subject: "Fag".to_owned(),
                class_name: "Fag".to_owned(),
                ..work.grades[0].clone()
            },
        ];
        assert_eq!(average(&by_subject(&words)), None);
    }

    #[test]
    fn an_unmapped_grade_kind_shows_its_raw_code() {
        let work = demo::statistics(jiff::civil::date(2026, 12, 7));
        let tr = en();
        let other = work
            .grades
            .iter()
            .find(|g| g.kind == GradeKind::Other)
            .expect("demo has an unmapped grade");
        assert_eq!(kind_label(&tr, other), "IPR");
        let no_code = Grade {
            exam_type: None,
            ..other.clone()
        };
        assert_eq!(kind_label(&tr, &no_code), "Other");
    }

    #[test]
    fn exams_are_upcoming_until_their_last_slot_ends() {
        let work = demo::build(jiff::civil::date(2026, 12, 7), demo::fixed_now());
        let exams = &work.snapshot.exams;
        let now = demo::fixed_now();
        let soon: Vec<&str> = upcoming(exams, now)
            .into_iter()
            .map(|e| e.id.0.as_str())
            .collect();
        // Thursday 13:55 (maths) comes before Friday 10:00 (English).
        assert_eq!(soon, ["demo-exam-1", "demo-exam-2"]);
        let after = jiff::civil::datetime(2026, 12, 11, 9, 0, 0, 0);
        let later: Vec<&str> = upcoming(exams, after)
            .into_iter()
            .map(|e| e.id.0.as_str())
            .collect();
        assert_eq!(later, ["demo-exam-2"], "maths is over by Friday 08:45");
        let done = jiff::civil::datetime(2026, 12, 11, 12, 0, 0, 0);
        assert!(upcoming(exams, done).is_empty());
    }

    #[test]
    fn exam_times_read_in_both_languages() {
        let now = demo::fixed_now();
        let work = demo::build(jiff::civil::date(2026, 12, 7), now);
        let slot = &work.snapshot.exams[0].activities[0].time;
        assert_eq!(slot_text(&en(), slot), "Thu Dec 10, 13:55–15:25");
        assert_eq!(slot_text(&da(), slot), "tor. 10. dec., 13:55–15:25");
        assert_eq!(relative_text(&en(), now, slot), "Tomorrow");
        assert_eq!(relative_text(&da(), now, slot), "I morgen");
        let friday = &work.snapshot.exams[0].activities[1].time;
        assert_eq!(relative_text(&en(), now, friday), "in 2 days");
        let during = jiff::civil::datetime(2026, 12, 10, 14, 0, 0, 0);
        assert_eq!(relative_text(&en(), during, slot), "Now");
    }
}
