//! Schedule view (DESIGN §6.2): Week grid (Mon–Fri, auto-expanding hour axis) and Day view.
//! Lesson blocks carry the diff states of DESIGN §2: cancelled, room/time changed, added and
//! the muted minor-change badge, plus the live "now" line and the current-lesson highlight.
//! All wording comes from the message catalogs.

use super::theme::{CURRENT_MIX, Theme, radius, space, ty};
use super::widgets::{Glyph, badge, dot, glyph, muted_badge};
use crate::app::{App, Mode};
use crate::i18n::{self, I18n, k, p};
use crate::timeline::{self, Marks, Placed};
use jiff::civil::Date;
use rune::{Color, El, ScrollSpec, col, el, row, text};
use studica_core::model::Lesson;

/// Vertical scale of the time axis.
pub const HOUR_H: f32 = 76.0;
pub const GUTTER_W: f32 = 52.0;
const PAD_Y: f32 = 8.0;
const HEADER_H: f32 = 44.0;

/// Below this layout width (view points: a larger OS text size gets here sooner) a week-grid
/// block gives its whole first row to the subject and moves the room down to the second row.
pub const NARROW_W: f32 = 900.0;

pub fn schedule(s: &App, t: &Theme, narrow: bool) -> El {
    let days: Vec<Date> = match s.mode {
        Mode::Week => timeline::week_days(s.anchor).to_vec(),
        Mode::Day => vec![s.anchor],
    };
    let lessons_of = |d: Date| -> Vec<&Lesson> {
        s.snapshot
            .lessons
            .iter()
            .filter(|l| l.time.date() == d)
            .collect()
    };
    let (h0, h1) = timeline::hour_range(days.iter().flat_map(|d| lessons_of(*d)));
    let events = s.events();

    col()
        .key("schedule")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .child(day_headers(s, t, &days))
        .child(
            col()
                .key("schedule/scroll")
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(grid(s, t, &days, (h0, h1), &events, &lessons_of, narrow)),
        )
}

/// `Wednesday, Dec 9, today` / `onsdag 9. dec., i dag`: how a day is named to assistive
/// technology.
fn day_label(tr: &I18n, d: Date, today: bool) -> String {
    i18n::fmt(
        tr,
        if today {
            k::DAY_LABEL_TODAY
        } else {
            k::DAY_LABEL
        },
        &[
            ("weekday", &timeline::long_weekday(tr, d)),
            ("month", &timeline::short_month(tr, d)),
            ("day", &d.day()),
        ],
    )
}

fn day_headers(s: &App, t: &Theme, days: &[Date]) -> El {
    let tr = s.tr();
    let today = s.now.date();
    let mut r = row()
        .w_full()
        .h(HEADER_H)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.border_subtle)
        .child(el().w(GUTTER_W));
    for &d in days {
        let is_today = d == today;
        let number = if is_today {
            row()
                .size(24.0, 24.0)
                .center()
                .radius(12.0)
                .fill(t.accent_solid)
                .child(
                    text(d.day().to_string())
                        .font(ty::sm(700.0))
                        .color(t.on_accent),
                )
        } else {
            row().size(24.0, 24.0).center().child(
                text(d.day().to_string())
                    .font(ty::sm(600.0))
                    .color(t.text_primary),
            )
        };
        r = r.child(
            row()
                .key(format!("day-head/{d}"))
                .role("heading")
                .level(2)
                .label(day_label(tr, d, is_today))
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .center()
                .gap(space::S2)
                .child(
                    text(timeline::short_weekday(tr, d).to_uppercase())
                        .font(rune::tok::TextStyle::new(11.0, 600.0).tracking(0.6))
                        .color(if is_today {
                            t.accent_primary
                        } else {
                            t.text_secondary
                        })
                        .a11y_hidden(),
                )
                .child(number.a11y_hidden()),
        );
    }
    r
}

fn y_of(hour_minutes: f32, h0: i32) -> f32 {
    PAD_Y + (hour_minutes - (h0 * 60) as f32) / 60.0 * HOUR_H
}

fn grid<'a>(
    s: &App,
    t: &Theme,
    days: &[Date],
    (h0, h1): (i32, i32),
    events: &[studica_core::model::ScheduleEvent],
    lessons_of: &dyn Fn(Date) -> Vec<&'a Lesson>,
    narrow: bool,
) -> El {
    let tr = s.tr();
    let total = (h1 - h0) as f32 * HOUR_H + PAD_Y * 2.0;
    let detailed = s.mode == Mode::Day;
    let now_min = timeline::minute_of_day(s.now);
    let show_now = days.contains(&s.now.date()) && now_min >= h0 * 60 && now_min <= h1 * 60;
    let now_y = y_of(now_min as f32, h0);

    // Hour labels in the gutter (+ the live time pill).
    let mut gutter = el().key("grid/gutter").a11y_hidden().w(GUTTER_W).h(total);
    for h in h0..=h1 {
        gutter = gutter.child(
            text(format!("{h:02}:00"))
                .font(ty::xs(500.0))
                .color(t.text_secondary)
                .pin(
                    None,
                    Some(y_of((h * 60) as f32, h0) - 7.0),
                    Some(10.0),
                    None,
                ),
        );
    }
    if show_now {
        gutter = gutter.child(
            row()
                .key("grid/now-pill")
                .h(16.0)
                .px(5.0)
                .center()
                .radius(radius::SM)
                .fill(t.accent_solid)
                .pin(None, Some(now_y - 8.0), Some(4.0), None)
                .child(
                    text(timeline::clock(s.now))
                        .font(ty::xs(700.0))
                        .color(t.on_accent),
                ),
        );
    }

    // Hour lines.
    let mut lines = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    for h in h0..=h1 {
        lines = lines.child(
            el().pin(Some(0.0), Some(y_of((h * 60) as f32, h0)), Some(0.0), None)
                .h(1.0)
                .fill(t.border_subtle),
        );
    }

    // Day columns with their lesson blocks.
    let mut columns = row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    for &d in days {
        let mut column = el()
            .key(format!("day/{d}"))
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .border_sides([1.0, 0.0, 0.0, 0.0], t.border_subtle);
        if d == s.now.date() {
            column = column.fill(t.accent_primary.alpha(0.035));
        }
        let lessons = lessons_of(d);
        let name = day_label(tr, d, d == s.now.date());
        column = if lessons.is_empty() {
            column
                .role("group")
                .label(i18n::fmt(tr, k::SCHEDULE_DAY_COL_EMPTY, &[("day", &name)]))
        } else {
            let count = i18n::count(tr, p::COUNT_LESSON, lessons.len() as u64, &[]);
            column.role("list").label(i18n::fmt(
                tr,
                k::SCHEDULE_DAY_COL,
                &[("day", &name), ("lessons", &count)],
            ))
        };
        if lessons.is_empty() && detailed {
            column = column.child(
                col()
                    .a11y_hidden()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .center()
                    .gap(space::S2)
                    .child(glyph(
                        Glyph::Calendar,
                        22.0,
                        t.border_subtle.mix(t.text_secondary, 0.5),
                    ))
                    .child(
                        text(i18n::t(tr, k::SCHEDULE_NO_LESSONS))
                            .font(ty::base(500.0))
                            .color(t.text_secondary),
                    ),
            );
        }
        for placed in timeline::layout_day(lessons, h0, HOUR_H) {
            let marks = Marks::for_lesson(tr, &placed.lesson.id, events);
            column = column.child(placed_block(s, t, &placed, &marks, (detailed, narrow)));
        }
        columns = columns.child(column);
    }

    // The live "now" line across every day, brightest in today's column.
    let mut overlay = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    if show_now {
        let mut cells = row()
            .pin(Some(0.0), Some(now_y - 4.0), Some(0.0), None)
            .h(8.0);
        for &d in days {
            let is_today = d == s.now.date();
            let cell = el().key(format!("now/{d}")).grow(1.0).min_w(0.0).h_full();
            cells = cells.child(if is_today {
                cell.child(
                    el().pin(Some(0.0), Some(3.0), Some(0.0), None)
                        .h(2.0)
                        .fill(t.accent_primary),
                )
                .child(dot(8.0, t.accent_primary).pin(
                    Some(-4.0),
                    Some(0.0),
                    None,
                    None,
                ))
            } else {
                cell.child(
                    el().pin(Some(0.0), Some(3.5), Some(0.0), None)
                        .h(1.0)
                        .fill(t.accent_primary.alpha(0.3)),
                )
            });
        }
        overlay = overlay.child(cells);
    }

    row().key("grid").w_full().h(total).child(gutter).child(
        el().grow(1.0)
            .min_w(0.0)
            .h_full()
            .child(lines)
            .child(columns)
            .child(overlay),
    )
}

/// One lesson in its lane(s): a full-width wrapper pinned at the lesson's time, holding one
/// slot per lane so overlapping lessons sit side by side.
fn placed_block(s: &App, t: &Theme, p: &Placed<'_>, marks: &Marks, fit: (bool, bool)) -> El {
    let top = PAD_Y + p.top + 1.0;
    let height = (p.height - 2.0).max(14.0);
    let mut slots = row()
        .key(format!("slot/{}", p.lesson.id.0))
        .role("listitem")
        .pin(Some(3.0), Some(top), Some(3.0), None)
        .h(height)
        .gap(2.0);
    for lane in 0..p.lanes.max(1) {
        slots = slots.child(if lane == p.lane {
            lesson_block(s, t, p.lesson, marks, height, fit)
        } else {
            el().grow(1.0).min_w(0.0)
        });
    }
    slots
}

struct Look {
    bar: Color,
    border: Color,
    border_w: f32,
    fill: Color,
}

fn look(s: &App, t: &Theme, lesson: &Lesson, marks: &Marks, cancelled: bool) -> Look {
    let current = !cancelled && lesson.time.start <= s.now && s.now < lesson.time.end;
    let mut look = Look {
        bar: t.subject_hue(&lesson.subject),
        border: t.border_subtle,
        border_w: 1.0,
        fill: t.bg_elevated,
    };
    if cancelled {
        look.bar = t.status_cancelled;
        look.border = t.border_subtle.mix(t.status_cancelled, 0.65);
        look.fill = t.bg_elevated.mix(t.status_cancelled, 0.09);
    } else if marks.added {
        look.bar = t.status_added;
        look.border = t.border_subtle.mix(t.status_added, 0.45);
        look.fill = t.bg_elevated.mix(t.status_added, 0.07);
    } else if marks.changed() {
        look.bar = t.status_changed;
        look.border = t.border_subtle.mix(t.status_changed, 0.45);
        look.fill = t.bg_elevated.mix(t.status_changed, 0.06);
    }
    if current {
        look.border = t.accent_primary;
        look.border_w = 1.5;
        look.fill = look.fill.mix(t.accent_primary, CURRENT_MIX);
    }
    look
}

/// The name a screen reader announces for a lesson: subject, day and time, room, teachers, then
/// every state in words (`cancelled`, `in progress`, what changed from what), never by colour
/// alone.
fn a11y_label(s: &App, lesson: &Lesson, marks: &Marks, cancelled: bool) -> String {
    let tr = s.tr();
    let when = i18n::fmt(
        tr,
        k::A11Y_WHEN_COMMA,
        &[
            ("weekday", &timeline::long_weekday(tr, lesson.time.date())),
            ("time", &timeline::clock_range(&lesson.time)),
        ],
    );
    let mut parts = vec![lesson.subject.clone(), timeline::speakable(tr, &when)];
    if !lesson.rooms.is_empty() {
        parts.push(i18n::fmt(
            tr,
            k::A11Y_ROOM,
            &[("rooms", &timeline::rooms(&lesson.rooms))],
        ));
    }
    if !lesson.teachers.is_empty() {
        parts.push(i18n::fmt(
            tr,
            k::A11Y_TEACHER,
            &[("teachers", &timeline::teachers(&lesson.teachers))],
        ));
    }
    if cancelled {
        parts.push(i18n::t(tr, k::A11Y_CANCELLED));
    } else if lesson.time.start <= s.now && s.now < lesson.time.end {
        parts.push(i18n::t(tr, k::A11Y_IN_PROGRESS));
    }
    parts.extend(marks.spoken(tr));
    if lesson.has_homework {
        parts.push(i18n::t(tr, k::A11Y_HOMEWORK));
    }
    parts.join(", ")
}

/// How many text rows fit a block of `height` points in the week grid.
fn rows_for(height: f32) -> usize {
    if height < 46.0 {
        1
    } else if height < 66.0 {
        2
    } else {
        3
    }
}

fn lesson_block(
    s: &App,
    t: &Theme,
    lesson: &Lesson,
    marks: &Marks,
    height: f32,
    (detailed, narrow): (bool, bool),
) -> El {
    let tr = s.tr();
    // Narrow week blocks stack: the subject alone on row 1, the room leading row 2.
    let stacked = narrow && !detailed;
    let cancelled = lesson.is_cancelled() || marks.cancelled;
    let look = look(s, t, lesson, marks, cancelled);
    let rooms = timeline::rooms(&lesson.rooms);
    let id = lesson.id.clone();

    // Row 1: subject (bold) + right-aligned room.
    let mut title = text(lesson.subject.clone())
        .font(if detailed {
            ty::base(650.0)
        } else {
            ty::sm(650.0)
        })
        .color(if cancelled {
            t.text_secondary
        } else {
            t.text_primary
        })
        .truncate()
        .grow(1.0)
        .min_w(0.0);
    if cancelled {
        title = title.strike(0, lesson.subject.len(), Some(t.status_cancelled));
    }
    let room = text(rooms.clone())
        .font(ty::sm(500.0))
        .color(t.text_secondary)
        .truncate()
        .max_w(if detailed { 160.0 } else { 62.0 });
    let row1 = row().center_y().gap(space::S2).child(title);
    let row1 = if stacked { row1 } else { row1.child(room) };

    // Row 2: teacher initials · time range (week grid: only when non-standard).
    let show_time = detailed || !timeline::is_standard(&lesson.time);
    let mut meta = Vec::new();
    if stacked && !lesson.rooms.is_empty() {
        meta.push(rooms);
    }
    if !lesson.teachers.is_empty() {
        meta.push(timeline::teachers(&lesson.teachers));
    }
    if show_time {
        meta.push(timeline::clock_range(&lesson.time));
    }
    let meta_ink = if marks.time_delta.is_some() && !cancelled {
        t.status_changed
    } else {
        t.text_secondary
    };
    let meta_row = text(meta.join(" · "))
        .font(ty::xs(500.0))
        .color(meta_ink)
        .truncate()
        .min_w(0.0);

    // Badges: the change that matters most first.
    let mut badges: Vec<(El, usize)> = Vec::new();
    if cancelled {
        let label = i18n::t(tr, k::CHANGE_CANCELLED);
        badges.push((
            badge(&label, t.status_cancelled, t.status_cancelled_text),
            label.chars().count(),
        ));
    }
    if marks.added {
        let label = i18n::t(tr, k::CHANGE_NEW);
        badges.push((
            badge(&label, t.status_added, t.status_added_text),
            label.chars().count(),
        ));
    }
    if let Some(d) = &marks.room_delta {
        badges.push((
            badge(d, t.status_changed, t.status_changed_text),
            d.chars().count(),
        ));
    }
    if let Some(d) = if detailed {
        &marks.time_delta
    } else {
        &marks.time_short
    } {
        badges.push((
            badge(d, t.status_changed, t.status_changed_text),
            d.chars().count(),
        ));
    }
    if let Some(d) = &marks.teacher_delta {
        let label = i18n::fmt(tr, k::CHANGE_TEACHER, &[("delta", &d)]);
        let n = label.chars().count();
        badges.push((muted_badge(t, &label), n));
    }
    if marks.note_updated {
        let label = i18n::t(tr, k::CHANGE_NOTE_UPDATED);
        badges.push((muted_badge(t, &label), label.chars().count()));
    }
    let homework = lesson
        .has_homework
        .then(|| glyph(Glyph::Book, 13.0, t.homework));
    let lead_text = meta
        .iter()
        .take(if stacked { 2 } else { 1 })
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ");

    let mut content = col()
        .key(format!("lesson-content/{}", id.0))
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .ml(5.0)
        .gap(2.0);

    if detailed {
        // Day view: time · teacher + all badges on row 2, the note and homework flag on row 3.
        let mut row2 = row().center_y().gap(space::S2).child(meta_row.grow(1.0));
        for (b, _) in badges {
            row2 = row2.child(b);
        }
        let mut faded = col().gap(2.0).child(row1).child(row2);
        if let Some(note) = lesson.note.as_ref().filter(|_| height >= 64.0) {
            let mut note_row = row().center_y().gap(space::S2).child(
                text(note.clone())
                    .font(ty::sm(400.0))
                    .color(t.text_primary.mix(t.text_secondary, 0.35))
                    .max_lines(2)
                    .grow(1.0)
                    .min_w(0.0),
            );
            if homework.is_some() {
                note_row = note_row.child(homework_chip(tr, t));
            }
            faded = faded.child(note_row.mt(2.0));
        } else if homework.is_some() && height >= 50.0 {
            faded = faded.child(row().child(homework_chip(tr, t)).mt(2.0));
        }
        content = content.child(faded);
    } else {
        let rows = rows_for(height);
        let mut top = col().gap(2.0);
        let mut homework = homework;
        if rows == 1 {
            let mut r1 = row1;
            if let Some(h) = homework.take() {
                r1 = r1.child(h);
            }
            top = top.child(r1);
        } else {
            top = top.child(row1);
            // Two rows leave no room for the badge line below, so the strongest change takes the
            // place of the time on row 2: the state still reads as a word, not only as a tint.
            let lead = (rows == 2 && !badges.is_empty()).then(|| badges.remove(0).0);
            let mut r2 = row().center_y().gap(space::S1);
            r2 = match lead {
                Some(badge) => r2
                    .child(
                        text(lead_text)
                            .font(ty::xs(500.0))
                            .color(t.text_secondary)
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    )
                    .child(badge),
                None => r2.child(meta_row.grow(1.0)),
            };
            if rows == 2
                && let Some(h) = homework.take()
            {
                r2 = r2.child(h);
            }
            top = top.child(r2);
        }
        // Cancelled lessons dim to the secondary ink (struck through, with the red pill below).
        content = content.child(top);
        if rows >= 3 {
            let mut bottom = row().center_y().gap(space::S1).mt(4.0);
            let mut budget = if homework.is_some() {
                15_usize
            } else {
                19_usize
            };
            for (b, n) in badges {
                if n <= budget {
                    budget -= n;
                    bottom = bottom.child(b);
                }
            }
            bottom = bottom.child(el().grow(1.0));
            if let Some(h) = homework.take() {
                bottom = bottom.child(h);
            }
            content = content.child(bottom);
        }
    }

    col()
        .key(format!("lesson/{}", id.0))
        .role("button")
        .label(a11y_label(s, lesson, marks, cancelled))
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(space::S2)
        .py(6.0)
        .radius(radius::MD)
        .fill(look.fill)
        .border(look.border_w, look.border)
        .hover_fill(look.fill.mix(Color::WHITE, 0.03))
        .press_fill(look.fill.mix(Color::BLACK, 0.12))
        .on_press(move |s: &mut App| s.select(id.clone()))
        .child(
            el().pin(Some(4.0), Some(6.0), None, Some(6.0))
                .w(3.0)
                .radius(1.5)
                .fill(look.bar),
        )
        .child(content)
}

fn homework_chip(tr: &I18n, t: &Theme) -> El {
    row()
        .center_y()
        .gap(space::S1)
        .child(glyph(Glyph::Book, 13.0, t.homework))
        .child(
            text(i18n::t(tr, k::LESSON_HOMEWORK))
                .font(ty::xs(600.0))
                .color(t.homework_text),
        )
}
