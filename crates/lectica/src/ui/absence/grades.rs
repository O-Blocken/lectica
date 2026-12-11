//! The Grades view (DESIGN §6.6): the upcoming tests and exams (from the Studica schedule, so
//! they show without the Microsoft account), then the grades per subject with each subject's
//! trend chart across the card's width, the unweighted average, and the "What if I get…"
//! calculator. Shares the statistics module's metrics, cards and empty states with Absence.

use super::{
    DASH, Empty, Metrics, SubjectGrades, average, by_subject, card, charts, comment_of,
    empty_state, empty_view, exam_form_label, exam_subject, exam_type_label, expired_banner,
    grade_date, grade_text, grade_value, grades_whatif, kind_label, missing_section, next_slot,
    number, page, relative_text, scroller, section_heading, slot_text, surface,
};
use crate::app::{App, MicrosoftStatus};
use crate::i18n::{self, I18n, k};
use crate::timeline;
use crate::ui::theme::{Theme, radius, space, ty};
use crate::ui::widgets::{Glyph, dot, glyph, muted_badge_sized, rule};
use rune::{Align, El, col, el, row, text};
use studica_core::model::{Exam, ExamActivityKind, Grade};

/// The Grades view.
pub fn grades(s: &App, t: &Theme, window: (f32, f32), sidebar_w: f32, phone: bool) -> El {
    let tr = s.tr();
    let m = Metrics::of(window, sidebar_w, phone);
    let empty: Option<Empty> = empty_state(s);

    let mut page = page(&m, "grades/page");
    if empty.is_none() && s.microsoft_expired && s.microsoft == MicrosoftStatus::SignedOut {
        page = page.child(expired_banner(tr, t, "grades"));
    }
    let exams = super::upcoming(&s.snapshot.exams, s.now);
    if !exams.is_empty() {
        page = page.child(exams_section(s, t, &m, &exams));
    }
    page = match empty {
        Some(reason) => page.child(empty_view(s, t, reason, "grades")),
        // The statistics synced with absence figures but no grades.
        None if s.grades.is_empty() => page.child(missing_section(
            t,
            "grades/none",
            &i18n::t(tr, k::ABSENCE_GRADES_HEADING),
            &i18n::t(tr, k::ABSENCE_GRADES_NONE_TITLE),
            &i18n::t(tr, k::ABSENCE_GRADES_NONE_BODY),
            &m,
        )),
        None => {
            let page = page.child(grades_section(s, t, &m));
            match grades_whatif::section(s, t, &m) {
                Some(section) => page.child(section),
                None => page,
            }
        }
    };
    scroller(s, t, "grades", k::VIEW_GRADES, page)
}

/// What an exam slot is: the exam itself, or another activity Studica does not name.
fn activity_label(tr: &I18n, kind: ExamActivityKind) -> String {
    i18n::t(
        tr,
        match kind {
            ExamActivityKind::Exam => k::GRADES_ACTIVITY_EXAM,
            ExamActivityKind::Unknown => k::GRADES_ACTIVITY_OTHER,
        },
    )
}

// --- tests and exams ------------------------------------------------------------------------------

/// "Upcoming tests and exams": one row per exam with a slot that has not ended, soonest first.
fn exams_section(s: &App, t: &Theme, m: &Metrics, exams: &[&Exam]) -> El {
    let tr = s.tr();
    let mut list = col()
        .key("grades/exams")
        .role("list")
        .label(i18n::t(tr, k::ABSENCE_EXAMS_LIST_LABEL))
        .w_full()
        .gap(space::S2);
    for exam in exams {
        list = list.child(exam_row(s, t, m, exam));
    }
    col()
        .key("grades/exams-section")
        .w_full()
        .gap(space::S3)
        .child(section_heading(
            t,
            m,
            "grades/exams-heading",
            &i18n::t(tr, k::ABSENCE_EXAMS_HEADING),
        ))
        .child(list)
}

/// One exam: subject, test type (exam or internal test) and form (written or oral), then one
/// line per slot with its date, time and activity, the rooms, and how far off the next slot is.
fn exam_row(s: &App, t: &Theme, m: &Metrics, exam: &Exam) -> El {
    let tr = s.tr();
    let subject = exam_subject(tr, exam);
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
    let slot_lines: Vec<String> = exam
        .activities
        .iter()
        .map(|activity| {
            i18n::fmt(
                tr,
                k::GRADES_EXAM_SLOT,
                &[
                    ("when", &slot_text(tr, &activity.time)),
                    ("activity", &activity_label(tr, activity.kind)),
                ],
            )
        })
        .collect();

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
            .key(format!("grades/exam/{}", exam.id.0))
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

// --- grades ---------------------------------------------------------------------------------------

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
