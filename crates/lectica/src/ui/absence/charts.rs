//! The charts of Absence & grades, drawn with Rune elements and canvases (no chart dependency).
//!
//! * [`subject_chart`]: per-subject absence as horizontal bars on one shared scale with the
//!   neutral 10 % line ticked across every bar. With a what-if [`Projection`] each subject gets a
//!   second, outlined bar for the estimate. The bars are plain elements, so a right-to-left
//!   language mirrors the chart (zero on the right) like any other layout.
//! * [`trend_chart`]: a small per-subject grade trend on the 7-step scale (`-3`, `00`, `02`, `4`,
//!   `7`, `10`, `12`), oldest to newest. It is a canvas, and a time axis reads left to right in
//!   every language, so it is held left to right on purpose.
//!
//! Neither chart relies on colour alone: every bar has its figure beside it, the line is a tick
//! with its own label, the estimate bar is outlined while the current one is solid, and the trend
//! comes with a sentence ("Up from 7 to 10"). Every chart is one accessible group whose name and
//! description carry the numbers; the tables and histories below them hold the same figures.
//!
//! The arithmetic (axis range, which bars, which dots) is in plain functions with unit tests.

use super::{
    DASH, MARK_PERCENT, Metrics, SubjectGrades, card, grade_text, grade_value, is_marked,
    percent_spoken, percent_text, percent_whole, ranked, subject_name, surface, valid,
};
use crate::app::App;
use crate::i18n::{self, I18n, k};
use crate::ui::theme::{Theme, space, ty};
use crate::ui::widgets::dot;
use jiff::civil::Date;
use rune::{Align, Color, Direction, El, LineCap, Shape, canvas, col, el, row, text};
use studica_core::model::{AbsenceSummary, Grade};
use studica_core::whatif::Projection;

/// The 7-step scale from lowest to highest; a grade's index here is its level on the trend.
const SCALE: [i32; 7] = [-3, 0, 2, 4, 7, 10, 12];

/// The axis never ends below this many percent, so the marked line sits mid-chart at least.
const AXIS_MIN: f64 = 20.0;

/// The axis end for `values`: the largest one plus a little room, rounded up to a multiple of 5
/// and at least [`AXIS_MIN`].
pub fn axis_max(values: impl IntoIterator<Item = f64>) -> f64 {
    let top = values
        .into_iter()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .fold(0.0_f64, f64::max);
    ((top * 1.05 / 5.0).ceil() * 5.0).max(AXIS_MIN)
}

/// One row of the subject chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartRow {
    /// Index into `per_subject` (the stable element key).
    pub index: usize,
    /// The reported percentage.
    pub now: Option<f64>,
    /// The estimate with the marked lessons, when a projection covers this subject.
    pub with: Option<f64>,
}

/// The rows to chart, highest current percentage first. Without a projection every subject is
/// listed (one with no figure gets an empty bar); with one only the subjects it has an estimate
/// for are.
pub fn chart_rows(summary: &AbsenceSummary, projection: Option<&Projection>) -> Vec<ChartRow> {
    ranked(summary)
        .into_iter()
        .filter_map(|(index, row)| match projection {
            None => Some(ChartRow {
                index,
                now: valid(row.percent),
                with: None,
            }),
            Some(p) => p
                .subjects
                .iter()
                .find(|s| s.index == index)
                .and_then(|s| s.figure)
                .map(|f| ChartRow {
                    index,
                    now: Some(f.current),
                    with: Some(f.with_missed),
                }),
        })
        .collect()
}

// --- bars -----------------------------------------------------------------------------------------

/// The ink of a bar at `percent`: the changed hue at or above the marked line, else the accent.
fn ink(t: &Theme, percent: f64) -> Color {
    if is_marked(percent) {
        t.status_changed
    } else {
        t.accent_primary
    }
}

/// One bar from 0 to `value` on a track that ends at `axis`, with the marked line ticked on it.
/// An `outlined` bar (the estimate) is a tinted, bordered span instead of a solid one. `key`
/// names the bar; its fill and remainder are `{key}/fill` and `{key}/rest`. The fill is exactly
/// its share of the track — a minimum width would break the fill/remainder proportion and pull
/// the fill off the marked line's alignment.
pub(super) fn bar(
    t: &Theme,
    key: &str,
    axis: f64,
    value: Option<f64>,
    outlined: bool,
    height: f32,
) -> El {
    let pin = || row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let mut fill_layer = pin();
    if let Some(v) = value {
        let filled = v.clamp(0.0, axis);
        if filled > 0.0 {
            let colour = ink(t, v);
            let span = el()
                .key(format!("{key}/fill"))
                .grow(filled as f32)
                .h_full()
                .radius(height / 2.0);
            fill_layer = fill_layer.child(if outlined {
                span.fill(colour.alpha(0.3)).border(1.5, colour)
            } else {
                span.fill(colour)
            });
        }
        fill_layer = fill_layer.child(
            el().key(format!("{key}/rest"))
                .grow((axis - filled) as f32)
                .h_full(),
        );
    }
    let tick_layer = pin()
        .child(el().grow(MARK_PERCENT as f32).h_full())
        .child(el().w(2.0).h_full().fill(t.text_secondary))
        .child(el().grow((axis - MARK_PERCENT) as f32).h_full());
    row()
        .key(key)
        .w_full()
        .h(height)
        .radius(height / 2.0)
        .fill(t.bg_elevated)
        .border(1.0, t.border_subtle)
        .a11y_hidden()
        .child(fill_layer)
        .child(tick_layer)
}

/// The scale under the bars: `0%` at the start, the marked line's label ending at its tick, and
/// the axis end.
pub(super) fn axis_labels(t: &Theme, tr: &I18n, m: &Metrics, axis: f64) -> El {
    let label = |value: f64| {
        text(percent_whole(tr, value))
            .font(ty::tabular(ty::sized(m.meta_px - 2.0, 500.0)))
            .color(t.text_secondary)
    };
    row()
        .w_full()
        .a11y_hidden()
        .child(
            row()
                .grow(MARK_PERCENT as f32)
                .justify_between()
                .pr(space::S1)
                .child(label(0.0))
                .child(label(MARK_PERCENT)),
        )
        .child(
            row()
                .grow((axis - MARK_PERCENT) as f32)
                .justify_end()
                .child(label(axis)),
        )
}

/// A swatch and its word, for the legend of the two-bar chart.
pub(super) fn legend_item(t: &Theme, m: &Metrics, outlined: bool, label: String) -> El {
    let swatch = el().size(18.0, 10.0).radius(5.0);
    row()
        .gap(space::S2)
        .center_y()
        .child(if outlined {
            swatch
                .fill(t.accent_primary.alpha(0.3))
                .border(1.5, t.accent_primary)
        } else {
            swatch.fill(t.accent_primary)
        })
        .child(
            text(label)
                .font(ty::sized(m.meta_px - 1.0, 500.0))
                .color(t.text_secondary),
        )
}

/// The figure beside a row: the current percentage, then the estimate when there is one.
fn row_figure(tr: &I18n, row: &ChartRow) -> String {
    let of = |v: Option<f64>| v.map_or_else(|| DASH.to_owned(), |v| percent_text(tr, v));
    match row.with {
        Some(with) => format!("{} · {}", of(row.now), percent_text(tr, with)),
        None => of(row.now),
    }
}

/// The chart in words, row by row, for its accessible description.
fn spoken(tr: &I18n, summary: &AbsenceSummary, rows: &[ChartRow]) -> String {
    rows.iter()
        .map(|r| {
            let name = subject_name(&summary.per_subject[r.index]).to_owned();
            let said = |v: Option<f64>| match v {
                Some(v) => percent_spoken(tr, v),
                None => i18n::t(tr, k::ABSENCE_A11Y_ABSENCE_UNKNOWN),
            };
            match r.with {
                Some(with) => format!(
                    "{name}. {} {}. {} {}",
                    i18n::t(tr, k::ABSENCE_WHATIF_NOW),
                    said(r.now),
                    i18n::t(tr, k::ABSENCE_WHATIF_WITH),
                    said(Some(with)),
                ),
                None => match r.now {
                    Some(v) => format!(
                        "{name}. {}",
                        i18n::fmt(
                            tr,
                            k::ABSENCE_A11Y_ABSENCE,
                            &[("value", &percent_spoken(tr, v))]
                        )
                    ),
                    None => format!("{name}. {}", said(None)),
                },
            }
        })
        .collect::<Vec<_>>()
        .join(". ")
}

/// Per-subject absence as bars against the marked line. `projection` adds the estimate bar.
/// `key` names the chart; its rows are `{key}/row/{index}`.
pub fn subject_chart(
    s: &App,
    t: &Theme,
    m: &Metrics,
    summary: &AbsenceSummary,
    projection: Option<&Projection>,
    key: &str,
    inset: bool,
) -> El {
    let tr = s.tr();
    // Inside the calculator's narrow results column the rows stack and the card is not framed
    // twice; the legend is the results card's own.
    let stacked = m.narrow || inset;
    let rows = chart_rows(summary, projection);
    let axis = axis_max(rows.iter().flat_map(|r| [r.now, r.with]).flatten());
    let two = projection.is_some();
    let bar_h = if two { 9.0 } else { 12.0 };
    let wide: f32 = if m.title_px >= 18.0 {
        1.3
    } else if m.title_px >= 16.0 {
        1.15
    } else {
        1.0
    };
    let name_w = (150.0 * wide).round();
    let figure_w = if two { 126.0 * wide } else { 58.0 * wide }.round();

    let mut chart = col().w_full().gap(space::S3);
    if two && !inset {
        chart = chart.child(
            row()
                .gap(space::S4)
                .flex_wrap()
                .a11y_hidden()
                .child(legend_item(t, m, false, i18n::t(tr, k::ABSENCE_WHATIF_NOW)))
                .child(legend_item(t, m, true, i18n::t(tr, k::ABSENCE_WHATIF_WITH))),
        );
    }
    for r in &rows {
        let entry = &summary.per_subject[r.index];
        let name = subject_name(entry).to_owned();
        let bars = {
            let mut bars = col().grow(1.0).min_w(0.0).gap(3.0).child(bar(
                t,
                &format!("{key}/row/{}/bar-now", r.index),
                axis,
                r.now,
                false,
                bar_h,
            ));
            if two {
                bars = bars.child(bar(
                    t,
                    &format!("{key}/row/{}/bar-with", r.index),
                    axis,
                    r.with,
                    true,
                    bar_h,
                ));
            }
            bars
        };
        let figure = text(row_figure(tr, r))
            .font(ty::tabular(ty::sized(m.meta_px, 650.0)))
            .color(if r.with.or(r.now).is_some_and(is_marked) {
                t.status_changed_text
            } else {
                t.text_primary
            })
            .align(Align::End);
        let name_text = text(name.clone())
            .font(ty::sized(m.meta_px, 600.0))
            .color(t.text_primary)
            .wrap();
        let line = if stacked {
            col()
                .gap(space::S1)
                .child(
                    row()
                        .gap(space::S3)
                        .center_y()
                        .child(
                            row()
                                .gap(space::S2)
                                .center_y()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(dot(8.0, t.subject_hue(&name)))
                                .child(name_text.grow(1.0).min_w(0.0)),
                        )
                        .child(figure.shrink()),
                )
                .child(bars)
        } else {
            row()
                .gap(space::S3)
                .center_y()
                .child(
                    row()
                        .gap(space::S2)
                        .center_y()
                        .w(name_w)
                        .min_w(name_w)
                        .child(dot(8.0, t.subject_hue(&name)))
                        .child(name_text.grow(1.0).min_w(0.0)),
                )
                .child(bars)
                .child(figure.w(figure_w).min_w(figure_w))
        };
        chart = chart.child(line.key(format!("{key}/row/{}", r.index)).a11y_hidden());
    }
    // The scale sits under the bars, lined up with their track.
    let axis_row = if stacked {
        axis_labels(t, tr, m, axis)
    } else {
        row()
            .w_full()
            .gap(space::S3)
            .child(el().w(name_w).min_w(name_w))
            .child(el().grow(1.0).min_w(0.0).child(axis_labels(t, tr, m, axis)))
            .child(el().w(figure_w).min_w(figure_w))
    };
    chart = chart.child(axis_row);

    let mark = percent_whole(tr, MARK_PERCENT);
    let title = text(i18n::fmt(tr, k::ABSENCE_CHART_TITLE, &[("mark", &mark)]))
        .font(ty::sized(m.meta_px, 600.0))
        .color(t.text_secondary)
        .a11y_hidden();
    let body = col()
        .key(key.to_owned())
        .role("group")
        .label(i18n::fmt(tr, k::ABSENCE_CHART_LABEL, &[("mark", &mark)]))
        .description(spoken(tr, summary, &rows))
        .w_full()
        .gap(space::S3);
    if inset {
        return body.child(chart);
    }
    surface(
        t,
        card().py(space::S4).child(body.child(title).child(chart)),
    )
}

// --- grade trend ----------------------------------------------------------------------------------

/// One dot of a grade trend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrendPoint {
    /// The grade on the 7-step scale.
    pub value: i32,
    /// Its place on the scale, `0` (`-3`) to `6` (`12`).
    pub level: usize,
    /// Where it sits along the time axis, `0.0` (oldest) to `1.0` (newest).
    pub at: f64,
    pub date: Date,
}

/// Which way a trend went, first grade to last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Course {
    Up,
    Down,
    Flat,
}

/// The dots of one subject: every grade that is on the 7-step scale *and* dated, oldest first.
/// Time is proportional between the first and last date; when they are the same day the dots are
/// spread evenly in the order sent. Fewer than two such grades make no trend (`None`).
pub fn trend(group: &SubjectGrades<'_>) -> Option<Vec<TrendPoint>> {
    let mut dots: Vec<(i32, Date)> = group
        .grades
        .iter()
        .rev()
        .filter_map(|g: &&Grade| Some((grade_value(&g.grade_label)?, g.given_at?.date())))
        .collect();
    if dots.len() < 2 {
        return None;
    }
    // `grades` is newest first with undated ones last, so reversing it is oldest first already;
    // a stable sort by date also fixes any out-of-order dates the API sent.
    dots.sort_by_key(|(_, date)| *date);
    let (first, last) = (dots[0].1, dots[dots.len() - 1].1);
    let span = first.until(last).map_or(0, |s| s.get_days());
    let count = dots.len();
    Some(
        dots.into_iter()
            .enumerate()
            .map(|(i, (value, date))| {
                let at = if span > 0 {
                    f64::from(first.until(date).map_or(0, |s| s.get_days())) / f64::from(span)
                } else {
                    i as f64 / (count - 1) as f64
                };
                TrendPoint {
                    value,
                    level: SCALE.iter().position(|v| *v == value).unwrap_or(0),
                    at,
                    date,
                }
            })
            .collect(),
    )
}

/// Up, down or flat from the first grade to the last.
pub fn course(points: &[TrendPoint]) -> Course {
    match (points.first(), points.last()) {
        (Some(a), Some(b)) if b.value > a.value => Course::Up,
        (Some(a), Some(b)) if b.value < a.value => Course::Down,
        _ => Course::Flat,
    }
}

/// "Up from 7 to 10", "Down from 10 to 7" or "Steady at 10".
pub fn course_text(tr: &I18n, points: &[TrendPoint]) -> String {
    let (Some(a), Some(b)) = (points.first(), points.last()) else {
        return String::new();
    };
    let (first, last) = (
        grade_text(&a.value.to_string()),
        grade_text(&b.value.to_string()),
    );
    let args: [(&str, &dyn std::fmt::Display); 2] = [("first", &first), ("last", &last)];
    match course(points) {
        Course::Up => i18n::fmt(tr, k::ABSENCE_TREND_UP, &args),
        Course::Down => i18n::fmt(tr, k::ABSENCE_TREND_DOWN, &args),
        Course::Flat => i18n::fmt(tr, k::ABSENCE_TREND_FLAT, &args),
    }
}

/// Where the dots go on a canvas `w` by `h` points: `(x, y)` per point, the newest rightmost and
/// the highest grade topmost, inset by `pad` so a dot is never clipped.
pub fn dot_positions(points: &[TrendPoint], w: f32, h: f32, pad: f32) -> Vec<[f32; 2]> {
    let top = (SCALE.len() - 1) as f32;
    points
        .iter()
        .map(|p| {
            [
                pad + p.at as f32 * (w - 2.0 * pad),
                pad + (1.0 - p.level as f32 / top) * (h - 2.0 * pad),
            ]
        })
        .collect()
}

/// The canvas of one trend: a faint rule per step of the scale, the line, and a dot per grade
/// with the newest one larger.
fn trend_shape(t: &Theme, points: &[TrendPoint], w: f32, h: f32) -> Shape {
    const PAD: f32 = 7.0;
    let dots = dot_positions(points, w, h, PAD);
    let mut shape = Shape::new();
    for level in 0..SCALE.len() {
        let y = PAD + (1.0 - level as f32 / (SCALE.len() - 1) as f32) * (h - 2.0 * PAD);
        shape = shape.line([0.0, y], [w, y], 1.0, LineCap::Butt, t.border_subtle);
    }
    shape = shape.stroke(dots.clone(), 2.0, t.text_secondary);
    let newest = dots.len() - 1;
    for (i, [x, y]) in dots.into_iter().enumerate() {
        let r = if i == newest { 5.0 } else { 3.5 };
        // A ring in the card's colour keeps the dot apart from the line through it.
        shape = shape
            .rounded_rect(
                [x - r - 1.5, y - r - 1.5, 2.0 * r + 3.0, 2.0 * r + 3.0],
                r + 1.5,
                t.bg_surface,
            )
            .rounded_rect([x - r, y - r, 2.0 * r, 2.0 * r], r, t.accent_primary);
    }
    shape
}

/// The small grade trend of a subject with its sentence. `None` below two datable grades on the
/// scale. `key` names the group.
pub fn trend_chart(
    t: &Theme,
    m: &Metrics,
    tr: &I18n,
    group: &SubjectGrades<'_>,
    key: String,
) -> Option<El> {
    let points = trend(group)?;
    let summary = course_text(tr, &points);
    let values = points
        .iter()
        .map(|p| grade_text(&p.value.to_string()))
        .collect::<Vec<_>>()
        .join(", ");
    let label = i18n::fmt(
        tr,
        k::ABSENCE_TREND_LABEL,
        &[
            ("subject", &group.subject),
            ("summary", &summary),
            ("values", &values),
        ],
    );
    let (w, h, stacked) = trend_size(m);
    let axis_date = |d: Date| {
        text(super::date_text(tr, d))
            .font(ty::xs(500.0))
            .color(t.text_secondary)
    };
    let axis_text = |v: i32| {
        text(grade_text(&v.to_string()))
            .font(ty::tabular(ty::xs(500.0)))
            .color(t.text_secondary)
    };
    // The scale's ends, then the plot: held left to right whatever the language reads in.
    let plot = row()
        .dir(Direction::Ltr)
        .gap(space::S2)
        .a11y_hidden()
        .child(
            col()
                .h(h)
                .justify_between()
                .child(axis_text(SCALE[SCALE.len() - 1]))
                .child(axis_text(SCALE[0])),
        )
        .child(
            col()
                .w(w)
                .gap(2.0)
                .child(canvas(trend_shape(t, &points, w, h)).size(w, h))
                // The time axis: the first and the newest grade's dates at its ends.
                .child(
                    row()
                        .w(w)
                        .justify_between()
                        .children(points.first().map(|p| axis_date(p.date)))
                        .children(points.last().map(|p| axis_date(p.date))),
                ),
        );
    let sentence = text(summary)
        .a11y_hidden()
        .font(ty::sized(m.meta_px + 1.0, 600.0))
        .color(t.text_secondary)
        .wrap()
        .grow(1.0)
        .min_w(0.0);
    // Wide cards put the sentence beside the plot; narrow ones and the phone under it, so the
    // plot can take the card's full width.
    let chart = if stacked {
        col().gap(space::S2).child(plot).child(sentence)
    } else {
        row().gap(space::S4).center_y().child(plot).child(sentence)
    };
    Some(chart.key(key).role("img").label(label).w_full())
}

/// Room for the scale's end labels and the gap beside them.
const TREND_AXIS_W: f32 = 28.0;
/// The sentence's column beside a wide trend.
const TREND_SENTENCE_W: f32 = 200.0;

/// Width and height of the trend plot, and whether the sentence goes under it: the plot spans
/// the subject card (less the axis labels, and the sentence when it sits beside it) and grows
/// with the window class.
fn trend_size(m: &Metrics) -> (f32, f32, bool) {
    // The card's inner width: the page content less the card's padding.
    let inner = (m.content_w - 2.0 * space::S4).max(160.0);
    let stacked = m.narrow || m.phone;
    let h = if m.phone {
        96.0
    } else if m.title_px >= 18.0 {
        140.0
    } else if m.title_px >= 16.0 {
        124.0
    } else {
        108.0
    };
    let w = if stacked {
        inner - TREND_AXIS_W
    } else {
        inner - TREND_AXIS_W - TREND_SENTENCE_W - space::S4
    };
    (w.max(120.0).floor(), h, stacked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use studica_core::model::{GradeKind, SubjectAbsence};

    fn grade(label: &str, day: Option<Date>) -> Grade {
        Grade {
            class_name: "Dansk".into(),
            subject: "Dansk".into(),
            grade_label: label.into(),
            kind: GradeKind::Term,
            exam_type: None,
            given_at: day.map(|d| d.at(0, 0, 0, 0)),
            comment: None,
            level: None,
        }
    }

    fn group(grades: &[Grade]) -> SubjectGrades<'_> {
        let mut sorted: Vec<&Grade> = grades.iter().collect();
        sorted.sort_by_key(|g| std::cmp::Reverse(g.given_at));
        SubjectGrades {
            subject: "Dansk",
            grades: sorted,
        }
    }

    fn subject(name: &str, percent: Option<f64>) -> SubjectAbsence {
        SubjectAbsence {
            class_name: name.into(),
            subject: name.into(),
            percent,
            hours: None,
            registrations: 0,
            partial_registrations: 0,
        }
    }

    #[test]
    fn the_axis_has_room_and_a_floor() {
        assert_eq!(axis_max([]), 20.0);
        assert_eq!(axis_max([3.0, 7.5]), 20.0);
        assert_eq!(axis_max([14.8]), 20.0);
        assert_eq!(axis_max([19.5]), 25.0);
        assert_eq!(axis_max([31.0, 2.0]), 35.0);
        assert_eq!(axis_max([f64::NAN, -4.0, f64::INFINITY]), 20.0);
    }

    #[test]
    fn the_subject_chart_lists_every_subject_highest_first() {
        let summary = AbsenceSummary {
            overall_percent: None,
            overall_hours: None,
            overall_registrations: 0,
            overall_partial_registrations: 0,
            per_subject: vec![
                subject("B", Some(3.0)),
                subject("A", None),
                subject("C", Some(12.0)),
            ],
        };
        let rows = chart_rows(&summary, None);
        let order: Vec<usize> = rows.iter().map(|r| r.index).collect();
        assert_eq!(order, [2, 0, 1]);
        assert_eq!(rows[2].now, None);
        assert!(rows.iter().all(|r| r.with.is_none()));
    }

    #[test]
    fn a_trend_is_the_dated_on_scale_grades_oldest_first() {
        let grades = [
            grade("10", Some(date(2026, 12, 1))),
            grade("7", Some(date(2026, 6, 1))),
            grade("", Some(date(2026, 9, 1))),
            grade("Bestået", Some(date(2026, 10, 1))),
            grade("12", None),
            grade("4", Some(date(2026, 3, 1))),
        ];
        let points = trend(&group(&grades)).expect("three usable grades");
        let values: Vec<i32> = points.iter().map(|p| p.value).collect();
        assert_eq!(values, [4, 7, 10]);
        assert_eq!(points[0].at, 0.0);
        assert_eq!(points[2].at, 1.0);
        // Time is proportional: June is a bit over 40 % of the way from March to December.
        assert!((points[1].at - 92.0 / 275.0).abs() < 1e-9);
        assert_eq!(points[0].level, 3);
        assert_eq!(points[2].level, 5);
        assert_eq!(course(&points), Course::Up);
    }

    #[test]
    fn one_grade_or_none_dated_makes_no_trend() {
        assert!(trend(&group(&[grade("7", Some(date(2026, 1, 1)))])).is_none());
        assert!(trend(&group(&[grade("7", None), grade("10", None)])).is_none());
        let two_off_scale = [
            grade("", Some(date(2026, 1, 1))),
            grade("Godkendt", Some(date(2026, 2, 1))),
        ];
        assert!(trend(&group(&two_off_scale)).is_none());
    }

    #[test]
    fn grades_on_one_day_are_spread_in_order() {
        let day = Some(date(2026, 5, 5));
        let grades = [grade("7", day), grade("10", day), grade("12", day)];
        let points = trend(&group(&grades)).expect("trend");
        let at: Vec<f64> = points.iter().map(|p| p.at).collect();
        assert_eq!(at, [0.0, 0.5, 1.0]);
    }

    #[test]
    fn the_course_follows_first_to_last() {
        let down = [
            grade("12", Some(date(2026, 1, 1))),
            grade("7", Some(date(2026, 2, 1))),
        ];
        assert_eq!(course(&trend(&group(&down)).expect("trend")), Course::Down);
        let flat = [
            grade("7", Some(date(2026, 1, 1))),
            grade("12", Some(date(2026, 2, 1))),
            grade("7", Some(date(2026, 3, 1))),
        ];
        assert_eq!(course(&trend(&group(&flat)).expect("trend")), Course::Flat);
        assert_eq!(course(&[]), Course::Flat);
    }

    #[test]
    fn dots_sit_inside_the_canvas_newest_right_and_best_top() {
        let grades = [
            grade("-3", Some(date(2026, 1, 1))),
            grade("12", Some(date(2026, 3, 1))),
        ];
        let points = trend(&group(&grades)).expect("trend");
        let at = dot_positions(&points, 100.0, 50.0, 5.0);
        assert_eq!(at[0], [5.0, 45.0]);
        assert_eq!(at[1], [95.0, 5.0]);
    }

    #[test]
    fn the_course_is_said_in_words_in_both_languages() {
        let grades = [
            grade("7", Some(date(2026, 1, 1))),
            grade("02", Some(date(2026, 2, 1))),
        ];
        let points = trend(&group(&grades)).expect("trend");
        let tr = i18n::translator();
        assert_eq!(course_text(&tr, &points), "Down from 7 to 02");
        tr.set_locale(tr.find_locale("da").unwrap_or(0));
        assert_eq!(course_text(&tr, &points), "Ned fra 7 til 02");
    }
}
