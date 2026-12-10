//! The absence "what if" calculator (IDEA "Absence What-If Calculator"): the student marks coming
//! lessons from the cached schedule as missed and sees the estimated total and per-subject
//! absence next to the current figures, updating as they mark.
//!
//! It is local to the screen: the marks live in [`App::whatif_missed`], are never stored or sent,
//! and are cleared when the student leaves the view. The arithmetic and its assumptions are in
//! `studica_core::whatif`; this module picks the lessons, draws the result and labels it as an
//! estimate everywhere it shows a figure.

use super::charts::{self, axis_labels, axis_max, bar, legend_item};
use super::{
    DASH, MARK_PERCENT, Metrics, card, date_text, duration_spoken, duration_text, number,
    percent_spoken, percent_text, percent_whole, section_heading, surface,
};
use crate::app::App;
use crate::i18n::{self, I18n, k, p};
use crate::timeline;
use crate::ui::schedule::day_label;
use crate::ui::theme::{Theme, radius, space, ty};
use crate::ui::widgets::{ButtonKind, Glyph, badge_sized, button, glyph, muted_badge_sized};
use jiff::civil::{Date, DateTime};
use rune::{El, col, row, text};
use std::collections::BTreeSet;
use studica_core::model::{AbsenceSummary, Lesson, LessonId, ScheduleSnapshot};
use studica_core::whatif::{Figure, Planned, Projection, lesson_hours, project};

/// One day of coming lessons.
#[derive(Debug)]
pub struct Day<'a> {
    pub date: Date,
    /// In time order.
    pub lessons: Vec<&'a Lesson>,
}

/// The lessons of the scheduled window that have not ended at `now` and are not cancelled,
/// grouped per day, soonest first.
pub fn coming_days(snapshot: &ScheduleSnapshot, now: DateTime) -> Vec<Day<'_>> {
    let mut lessons: Vec<&Lesson> = snapshot
        .lessons
        .iter()
        .filter(|l| !l.is_cancelled() && l.time.end > now)
        .collect();
    lessons.sort_by(|a, b| (a.time.start, &a.id).cmp(&(b.time.start, &b.id)));
    let mut days: Vec<Day<'_>> = Vec::new();
    for lesson in lessons {
        let date = lesson.time.start.date();
        match days.last_mut() {
            Some(day) if day.date == date => day.lessons.push(lesson),
            _ => days.push(Day {
                date,
                lessons: vec![lesson],
            }),
        }
    }
    days
}

/// The window as the projection reads it: every coming lesson, with the marked ones flagged.
pub fn planned(days: &[Day<'_>], missed: &BTreeSet<LessonId>) -> Vec<Planned> {
    days.iter()
        .flat_map(|d| &d.lessons)
        .map(|l| Planned {
            subject: l.subject.clone(),
            hours: lesson_hours(l),
            missed: missed.contains(&l.id),
        })
        .collect()
}

/// The change from `from` to `to`, to one decimal: `None` when it rounds to nothing.
pub fn delta(from: f64, to: f64) -> Option<f64> {
    let d = ((to - from) * 10.0).round() / 10.0;
    (d != 0.0).then_some(d)
}

/// The section, or `None` when there is nothing to project (no coming lessons).
pub fn whatif_section(s: &App, t: &Theme, m: &Metrics, summary: &AbsenceSummary) -> Option<El> {
    let tr = s.tr();
    let days = coming_days(&s.snapshot, s.now);
    let last = days.last()?.date;
    let window = planned(&days, &s.whatif_missed);
    let projection = project(summary, &window);

    let picker = day_list(s, t, m, &days);
    let results = results_card(s, t, m, summary, &projection, last);
    let body = if m.narrow {
        col().w_full().gap(space::S4).child(results).child(picker)
    } else {
        row()
            .w_full()
            .gap(space::S4)
            .items_start()
            .child(picker.grow(1.0).min_w(0.0))
            .child(results.w((380.0 * wide(m)).round()).min_w(300.0))
    };
    Some(
        col()
            .key("absence/whatif")
            .w_full()
            .gap(space::S3)
            .child(section_heading(
                t,
                m,
                "absence/whatif-heading",
                &i18n::t(tr, k::ABSENCE_WHATIF_HEADING),
            ))
            .child(
                text(i18n::t(tr, k::ABSENCE_WHATIF_INTRO))
                    .font(ty::sized(m.meta_px, 400.0))
                    .color(t.text_secondary)
                    .wrap(),
            )
            .child(body),
    )
}

fn wide(m: &Metrics) -> f32 {
    if m.title_px >= 18.0 {
        1.3
    } else if m.title_px >= 16.0 {
        1.15
    } else {
        1.0
    }
}

// --- the lessons ----------------------------------------------------------------------------------

fn day_list(s: &App, t: &Theme, m: &Metrics, days: &[Day<'_>]) -> El {
    let tr = s.tr();
    let mut list = col()
        .key("absence/whatif/days")
        .role("list")
        .label(i18n::t(tr, k::ABSENCE_WHATIF_DAYS_LABEL))
        .w_full()
        .gap(space::S3);
    for day in days {
        list = list.child(day_group(s, t, m, day));
    }
    list
}

fn day_group(s: &App, t: &Theme, m: &Metrics, day: &Day<'_>) -> El {
    let tr = s.tr();
    let name = day_label(tr, day.date, day.date == s.now.date());
    let mut chips = row().w_full().gap(space::S2).flex_wrap();
    for lesson in &day.lessons {
        chips = chips.child(lesson_chip(s, t, m, lesson, &name));
    }
    col()
        .key(format!("absence/whatif/day/{}", day.date))
        .role("listitem")
        .label(name.clone())
        .w_full()
        .gap(space::S2)
        .child(
            text(name)
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 650.0))
                .color(t.text_secondary),
        )
        .child(chips)
}

/// One lesson as a checkbox: marked lessons are filled and carry a tick, so the state is not
/// colour alone.
fn lesson_chip(s: &App, t: &Theme, m: &Metrics, lesson: &Lesson, day: &str) -> El {
    let tr = s.tr();
    let missed = s.whatif_missed.contains(&lesson.id);
    let spoken = i18n::fmt(
        tr,
        k::ABSENCE_WHATIF_LESSON_SPOKEN,
        &[
            ("subject", &lesson.subject),
            ("day", &day),
            ("time", &timeline::clock_range(&lesson.time)),
        ],
    );
    let id = lesson.id.clone();
    let boxed = row()
        .size(18.0, 18.0)
        .min_w(18.0)
        .center()
        .radius(radius::SM)
        .border(
            1.5,
            if missed {
                t.accent_solid
            } else {
                t.text_secondary
            },
        )
        .fill(if missed {
            t.accent_solid
        } else {
            rune::Color::TRANSPARENT
        })
        .a11y_hidden()
        .children(missed.then(|| glyph(Glyph::Check, 13.0, t.on_accent)));
    row()
        .key(format!("absence/whatif/lesson/{}", lesson.id.0))
        .role("checkbox")
        .label(spoken)
        .checked(missed)
        .focusable(true)
        .min_h(36.0)
        .px(space::S3)
        .py(space::S1)
        .gap(space::S2)
        .center_y()
        .radius(radius::MD)
        .fill(if missed {
            t.accent_solid.alpha(0.16)
        } else {
            t.bg_surface
        })
        .border(
            1.0,
            if missed {
                t.accent_solid
            } else {
                t.border_subtle
            },
        )
        .hover_fill(t.bg_elevated)
        .on_press(move |s: &mut App| s.toggle_whatif(id.clone()))
        .child(boxed)
        .child(
            text(timeline::clock(lesson.time.start))
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.text_primary),
        )
        .child(
            text(lesson.subject.clone())
                .a11y_hidden()
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_primary)
                .truncate()
                .shrink(),
        )
}

// --- the result -----------------------------------------------------------------------------------

/// `Up 1.3 percentage points` / `Down …` / `No change`.
fn delta_text(tr: &I18n, figure: &Figure) -> String {
    match delta(figure.current, figure.with_missed) {
        Some(d) if d > 0.0 => i18n::fmt(tr, k::ABSENCE_WHATIF_UP, &[("value", &number(tr, d, 1))]),
        Some(d) => i18n::fmt(tr, k::ABSENCE_WHATIF_DOWN, &[("value", &number(tr, -d, 1))]),
        None => i18n::t(tr, k::ABSENCE_WHATIF_SAME),
    }
}

fn marked_text(tr: &I18n, projection: &Projection) -> String {
    let duration = duration_text(tr, projection.missed_hours).unwrap_or_else(|| DASH.to_owned());
    i18n::count(
        tr,
        p::ABSENCE_WHATIF_MARKED,
        projection.missed_lessons as u64,
        &[("duration", &duration)],
    )
}

fn marked_spoken(tr: &I18n, projection: &Projection) -> String {
    let duration = duration_spoken(tr, projection.missed_hours).unwrap_or_else(|| DASH.to_owned());
    i18n::count(
        tr,
        p::ABSENCE_WHATIF_MARKED,
        projection.missed_lessons as u64,
        &[("duration", &duration)],
    )
}

/// A labelled figure: the word above, the percentage large.
fn figure_block(t: &Theme, m: &Metrics, key: &str, label: String, value: f64, tr: &I18n) -> El {
    let marked = super::is_marked(value);
    col()
        .gap(2.0)
        .child(
            text(label)
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary),
        )
        .child(
            text(percent_text(tr, value))
                .key(key.to_owned())
                .font(ty::sized(m.stat_px, 700.0))
                .color(if marked {
                    t.status_changed_text
                } else {
                    t.text_primary
                }),
        )
}

fn results_card(
    s: &App,
    t: &Theme,
    m: &Metrics,
    summary: &AbsenceSummary,
    projection: &Projection,
    last: Date,
) -> El {
    let tr = s.tr();
    let any = projection.missed_lessons > 0;
    let mark = percent_whole(tr, MARK_PERCENT);

    let mut head = row()
        .gap(space::S3)
        .center_y()
        .flex_wrap()
        .child(muted_badge_sized(
            t,
            &i18n::t(tr, k::ABSENCE_WHATIF_ESTIMATE),
            m.chip_px,
        ));
    if any {
        head = head.child(
            text(marked_text(tr, projection))
                .font(ty::sized(m.meta_px, 600.0))
                .color(t.text_primary)
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        );
    }

    let mut card_el = card()
        .key("absence/whatif/results")
        .role("group")
        .label(i18n::t(tr, k::ABSENCE_WHATIF_RESULTS_LABEL))
        .py(space::S4)
        .gap(space::S3)
        .child(head);

    if !any {
        card_el = card_el.child(
            text(i18n::t(tr, k::ABSENCE_WHATIF_HINT))
                .key("absence/whatif/hint")
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary)
                .wrap(),
        );
    } else if let Some(figure) = projection.overall {
        let delta = delta_text(tr, &figure);
        let attend = i18n::fmt(
            tr,
            k::ABSENCE_WHATIF_ATTEND_ALL,
            &[
                ("date", &date_text(tr, last)),
                ("value", &percent_text(tr, figure.attend_all)),
            ],
        );
        let verdict = if super::is_marked(figure.with_missed) {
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
        };
        let spoken = format!(
            "{}. {} {} {}, {} {}. {}. {}",
            marked_spoken(tr, projection),
            i18n::t(tr, k::ABSENCE_TOTAL),
            i18n::t(tr, k::ABSENCE_WHATIF_NOW),
            percent_spoken(tr, figure.current),
            i18n::t(tr, k::ABSENCE_WHATIF_WITH),
            percent_spoken(tr, figure.with_missed),
            delta,
            attend,
        );
        let axis = axis_max([figure.current, figure.with_missed, figure.attend_all]);
        let overall = col()
            .key("absence/whatif/overall")
            .role("status")
            .label(spoken)
            .w_full()
            .gap(space::S3)
            .child(
                text(i18n::t(tr, k::ABSENCE_TOTAL))
                    .a11y_hidden()
                    .font(ty::sized(m.meta_px, 600.0))
                    .color(t.text_secondary),
            )
            .child(
                row()
                    .a11y_hidden()
                    .gap(space::S6)
                    .flex_wrap()
                    .child(figure_block(
                        t,
                        m,
                        "absence/whatif/now",
                        i18n::t(tr, k::ABSENCE_WHATIF_NOW),
                        figure.current,
                        tr,
                    ))
                    .child(figure_block(
                        t,
                        m,
                        "absence/whatif/with",
                        i18n::t(tr, k::ABSENCE_WHATIF_WITH),
                        figure.with_missed,
                        tr,
                    )),
            )
            .child(
                row()
                    .a11y_hidden()
                    .gap(space::S2)
                    .center_y()
                    .flex_wrap()
                    .child(verdict)
                    .child(
                        text(delta)
                            .font(ty::sized(m.meta_px, 600.0))
                            .color(t.text_primary),
                    ),
            )
            .child(
                col()
                    .a11y_hidden()
                    .gap(space::S1)
                    .child(bar(t, axis, Some(figure.current), false, 10.0))
                    .child(bar(t, axis, Some(figure.with_missed), true, 10.0))
                    .child(axis_labels(t, tr, m, axis)),
            )
            .child(
                text(attend)
                    .a11y_hidden()
                    .font(ty::sized(m.meta_px, 400.0))
                    .color(t.text_secondary)
                    .wrap(),
            );
        card_el = card_el.child(overall).child(
            row()
                .a11y_hidden()
                .gap(space::S4)
                .flex_wrap()
                .child(legend_item(t, m, false, i18n::t(tr, k::ABSENCE_WHATIF_NOW)))
                .child(legend_item(t, m, true, i18n::t(tr, k::ABSENCE_WHATIF_WITH))),
        );
        if charts::chart_rows(summary, Some(projection)).is_empty() {
            // No subject has an estimate; the total above is all there is.
        } else {
            card_el = card_el
                .child(
                    text(i18n::t(tr, k::ABSENCE_WHATIF_SUBJECTS_HEADING))
                        .key("absence/whatif/subjects-heading")
                        .role("heading")
                        .level(3)
                        .font(ty::sized(m.meta_px, 650.0))
                        .color(t.text_secondary),
                )
                .child(charts::subject_chart(
                    s,
                    t,
                    m,
                    summary,
                    Some(projection),
                    "absence/whatif/chart",
                    true,
                ));
        }
    } else {
        card_el = card_el.child(
            text(i18n::t(tr, k::ABSENCE_WHATIF_NO_ESTIMATE))
                .key("absence/whatif/no-estimate")
                .font(ty::sized(m.meta_px, 500.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }

    card_el = card_el.child(
        text(i18n::fmt(
            tr,
            k::ABSENCE_WHATIF_NOTE,
            &[("date", &date_text(tr, last))],
        ))
        .font(ty::sized(m.meta_px - 1.0, 400.0))
        .color(t.text_secondary)
        .wrap(),
    );
    if any {
        card_el = card_el.child(
            row().w_full().justify_end().child(
                button(
                    t,
                    "absence/whatif/clear",
                    &i18n::t(tr, k::ABSENCE_WHATIF_CLEAR),
                    ButtonKind::Ghost,
                )
                .border(1.0, t.border_subtle)
                .on_press(|s: &mut App| s.whatif_missed.clear()),
            ),
        );
    }
    surface(t, card_el)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_days(app: &App) -> Vec<Day<'_>> {
        coming_days(&app.snapshot, app.now)
    }

    #[test]
    fn the_coming_days_start_after_now_and_leave_out_cancelled_lessons() {
        let app = App::fixed_demo();
        let days = demo_days(&app);
        assert!(!days.is_empty());
        for day in &days {
            for lesson in &day.lessons {
                assert!(lesson.time.end > app.now);
                assert!(!lesson.is_cancelled());
                assert_eq!(lesson.time.start.date(), day.date);
            }
            assert!(
                day.lessons
                    .windows(2)
                    .all(|w| w[0].time.start <= w[1].time.start)
            );
        }
        assert!(days.windows(2).all(|w| w[0].date < w[1].date));
        assert!(days[0].date >= app.now.date());
        let listed: usize = days.iter().map(|d| d.lessons.len()).sum();
        let all = app.snapshot.lessons.len();
        assert!(listed < all, "past or cancelled lessons are left out");
    }

    #[test]
    fn marks_flow_into_the_window() {
        let app = App::fixed_demo();
        let days = demo_days(&app);
        let id = days[0].lessons[0].id.clone();
        let missed: BTreeSet<LessonId> = [id].into_iter().collect();
        let window = planned(&days, &missed);
        assert_eq!(window.iter().filter(|p| p.missed).count(), 1);
        assert!(window[0].missed);
        assert!(window.iter().all(|p| p.hours > 0.0));
    }

    #[test]
    fn a_change_rounds_to_a_tenth_and_nothing_is_no_change() {
        assert_eq!(delta(8.1, 9.44), Some(1.3));
        assert_eq!(delta(9.0, 8.5), Some(-0.5));
        assert_eq!(delta(8.1, 8.14), None);
    }
}
