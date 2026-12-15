//! Schedule view (DESIGN §6.2): Week grid (Mon–Fri, auto-expanding hour axis) and Day view.
//! Lesson blocks carry the diff states of DESIGN §2: cancelled, room/time changed, added and
//! the muted minor-change badge, plus the live "now" line and the current-lesson highlight.
//! All wording comes from the message catalogs.

use super::shell::TOPBAR_H;
use super::theme::{CURRENT_MIX, Theme, radius, space, ty};
use super::widgets::{ButtonKind, Glyph, badge_sized, button, dot, glyph, muted_badge_sized};
use crate::app::{App, Mode};
use crate::backend::WindowState;
use crate::i18n::{self, I18n, k, p};
use crate::timeline::{self, Marks, Placed};
use jiff::civil::Date;
use rune::tok::TextStyle;
use rune::{Color, Direction, El, ScrollSpec, col, el, row, text};
use studica_core::model::Lesson;

/// The time axis never gets tighter than this many points per hour (a short window scrolls),
/// and never looser than [`MAX_HOUR_H`]; in between it stretches so the school day fills the
/// window's height.
pub const MIN_HOUR_H: f32 = 76.0;
pub const MAX_HOUR_H: f32 = 176.0;
const PAD_Y: f32 = 8.0;

/// Below this layout width (view points: a larger OS text size gets here sooner) a week-grid
/// block gives its whole first row to the subject and moves the room down to the second row.
pub const NARROW_W: f32 = 900.0;

/// A window at least this big (layout points: a maximised window on a 1080p display at 125%
/// is 1536 x 824) gets the large type, padding and gutter; at [`HUGE_W`] x [`HUGE_H`] (1440p
/// at 125% and up) the huge ones.
pub const LARGE_W: f32 = 1400.0;
pub const LARGE_H: f32 = 780.0;
pub const HUGE_W: f32 = 2200.0;
pub const HUGE_H: f32 = 1200.0;

/// How much room the window gives the schedule: a maximised window on a large display gets
/// bigger type, roomier blocks and a wider time gutter instead of the small-window metrics
/// stretched thin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Regular,
    Large,
    Huge,
}

impl Size {
    /// From the window's size in layout points.
    pub fn of(width: f32, height: f32) -> Size {
        if width >= HUGE_W && height >= HUGE_H {
            Size::Huge
        } else if width >= LARGE_W && height >= LARGE_H {
            Size::Large
        } else {
            Size::Regular
        }
    }

    /// The value for this class out of the three the metrics table lists.
    fn pick<T>(self, regular: T, large: T, huge: T) -> T {
        match self {
            Size::Regular => regular,
            Size::Large => large,
            Size::Huge => huge,
        }
    }
}

/// Every size the schedule lays out with, derived from the window in `Metrics::new` on each view
/// build (`Cx::window_size` is right on the first pass), so no state or layout callback is needed
/// and resizing the window rebuilds the grid with the new rules.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub size: Size,
    /// Below [`NARROW_W`]: the room leaves the subject's row.
    pub narrow: bool,
    /// Day view: one wide column, every detail on show.
    pub detailed: bool,
    /// Points per hour of the time axis.
    pub hour_h: f32,
    pub gutter_w: f32,
    pub header_h: f32,
    /// Width of one day column.
    pub col_w: f32,
    /// Grid width (gutter + columns) when the columns are capped narrower than the window.
    pub grid_w: Option<f32>,
    /// Space between a column's edge and its blocks, and between side-by-side lanes.
    pub inset: f32,
    pub lane_gap: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    /// Block heights from which two rows, three rows and the extras (time, note) fit.
    pub rows2_h: f32,
    pub rows3_h: f32,
    pub tall_h: f32,
    /// The widest an inline room may get in a week block.
    pub room_cap: f32,
}

impl Metrics {
    /// `win`: the window in layout points; `sidebar_w`: the sidebar or rail next to the
    /// schedule; `hours`: the span of the time axis.
    pub fn new(
        win: (f32, f32),
        sidebar_w: f32,
        days: usize,
        hours: i32,
        detailed: bool,
    ) -> Metrics {
        let size = Size::of(win.0, win.1);
        let gutter_w = size.pick(52.0, 64.0, 72.0);
        let header_h = size.pick(44.0, 52.0, 60.0);
        let content_w = (win.0 - sidebar_w).max(0.0);
        let cap = if detailed {
            size.pick(880.0, 900.0, 960.0)
        } else {
            size.pick(f32::MAX, 560.0, 640.0)
        };
        let fit_w = ((content_w - gutter_w) / days.max(1) as f32).max(0.0);
        let col_w = fit_w.min(cap);
        let avail_h = win.1 - TOPBAR_H - header_h - PAD_Y * 2.0;
        let hour_h = (avail_h / hours.max(1) as f32)
            .floor()
            .clamp(MIN_HOUR_H, MAX_HOUR_H);
        Metrics {
            size,
            narrow: win.0 < NARROW_W,
            detailed,
            hour_h,
            gutter_w,
            header_h,
            col_w,
            grid_w: (fit_w > cap).then(|| gutter_w + col_w * days.max(1) as f32),
            inset: size.pick(3.0, 4.0, 5.0),
            lane_gap: size.pick(2.0, 3.0, 4.0),
            pad_x: size.pick(space::S2, space::S3, 14.0),
            pad_y: size.pick(6.0, 8.0, 10.0),
            rows2_h: size.pick(46.0, 54.0, 62.0),
            rows3_h: size.pick(66.0, 78.0, 90.0),
            tall_h: size.pick(124.0, 132.0, 140.0),
            room_cap: size.pick(62.0, 120.0, 150.0),
        }
    }

    /// The metrics for a block in a lane `lane_w` wide: a squeezed lane (a lesson sharing its
    /// column with two others) falls back to the regular type and tighter padding, whatever the
    /// window.
    pub fn for_lane(&self, lane_w: f32) -> Metrics {
        let mut m = *self;
        if lane_w < 150.0 && m.size != Size::Regular {
            m.size = Size::Regular;
            m.pad_y = 6.0;
            m.rows2_h = 46.0;
            m.rows3_h = 66.0;
            m.room_cap = 62.0;
        }
        if lane_w < 110.0 {
            m.pad_x = space::S1 + 2.0;
        } else if m.size == Size::Regular {
            m.pad_x = space::S2;
        }
        m
    }

    /// Font sizes: the subject, the room, the meta line (and badges), the note, the hour
    /// labels, and the icon size.
    fn title_px(&self) -> f32 {
        let base = self.size.pick(13.0, 15.0, 17.0);
        if self.detailed { base + 1.0 } else { base }
    }
    fn room_px(&self) -> f32 {
        self.size.pick(13.0, 14.0, 16.0)
    }
    fn meta_px(&self) -> f32 {
        self.size.pick(11.0, 12.0, 14.0)
    }
    fn note_px(&self) -> f32 {
        self.size.pick(13.0, 14.0, 16.0)
    }
    fn hour_px(&self) -> f32 {
        self.size.pick(11.0, 12.0, 13.0)
    }
    fn glyph_px(&self) -> f32 {
        self.size.pick(13.0, 15.0, 17.0)
    }
    fn title(&self) -> TextStyle {
        ty::sized(self.title_px(), 650.0)
    }
    fn room(&self) -> TextStyle {
        ty::sized(self.room_px(), 500.0)
    }
    fn meta(&self) -> TextStyle {
        ty::tabular(ty::sized(self.meta_px(), 500.0))
    }
    fn note(&self) -> TextStyle {
        ty::sized(self.note_px(), 400.0)
    }
    /// The gap between a block's text rows.
    fn row_gap(&self) -> f32 {
        self.size.pick(2.0, 3.0, 4.0)
    }

    /// How many text rows a block of `height` points holds in the week grid.
    fn rows_for(&self, height: f32) -> usize {
        if height < self.rows2_h {
            1
        } else if height < self.rows3_h {
            2
        } else {
            3
        }
    }

    /// Width of the `span` lanes from `lane` a lesson takes, from the lane weights of its
    /// overlap cluster.
    fn lane_w(&self, weights: &[f32], lane: usize, span: usize) -> f32 {
        let gaps = self.lane_gap * weights.len().saturating_sub(1) as f32;
        let total = (self.col_w - 2.0 * self.inset - gaps).max(0.0);
        let sum: f32 = weights.iter().sum();
        let own: f32 = weights.iter().skip(lane).take(span).sum();
        total * own / sum.max(f32::EPSILON) + self.lane_gap * span.saturating_sub(1) as f32
    }
}

/// A rough width of `text` in points, for deciding where a room goes before layout (a generous
/// 0.62 em a character, so a room is never judged narrower than it draws).
fn est_w(text: &str, px: f32) -> f32 {
    text.chars().count() as f32 * px * 0.62
}

/// `win`: the window in layout points; `sidebar_w`: the width the sidebar takes.
pub fn schedule(s: &App, t: &Theme, win: (f32, f32), sidebar_w: f32) -> El {
    let days: Vec<Date> = match s.mode {
        Mode::Week => timeline::week_days(s.anchor).to_vec(),
        Mode::Day => vec![s.anchor],
    };
    let shown = s.view_snapshot();
    let lessons_of = |d: Date| -> Vec<&Lesson> {
        shown
            .lessons
            .iter()
            .filter(|l| l.time.date() == d)
            .collect()
    };
    let (h0, h1) = timeline::hour_range(days.iter().flat_map(|d| lessons_of(*d)));
    let events = s.events();
    let m = Metrics::new(win, sidebar_w, days.len(), h1 - h0, s.mode == Mode::Day);

    let mut root = col()
        .key("schedule")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .child(
            row()
                .w_full()
                .h(m.header_h)
                .justify_center()
                .border_sides([0.0, 0.0, 0.0, 1.0], t.border_subtle)
                .child(framed(&m, day_headers(s, t, &days, &m))),
        );
    if s.window_state() == Some(WindowState::Unavailable) {
        root = root.child(unavailable_banner(s, t));
    }
    root.child(
        col()
            .key("schedule/scroll")
            // A week being fetched is announced as busy rather than as an empty grid.
            .busy(s.window_state() == Some(WindowState::Loading))
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(framed(
                &m,
                grid(s, t, &days, (h0, h1), &events, &lessons_of, &m),
            )),
    )
}

/// A failed browse keeps any cached lessons but never claims that the unknown days are empty.
pub(super) fn unavailable_banner(s: &App, t: &Theme) -> El {
    let tr = s.tr();
    let message = i18n::t(tr, k::SCHEDULE_WINDOW_UNAVAILABLE);
    row()
        .key("schedule/window-unavailable")
        .role("alert")
        .label(&message)
        .w_full()
        .padding(space::S3)
        .gap(space::S3)
        .center_y()
        .fill(t.status_changed.alpha(0.08))
        .border_sides([0.0, 0.0, 0.0, 1.0], t.status_changed)
        .child(
            text(message)
                .grow(1.0)
                .min_w(0.0)
                .font(ty::sm(550.0))
                .color(t.status_changed_text)
                .wrap(),
        )
        .child(
            button(
                t,
                "schedule/window-retry",
                &i18n::t(tr, k::SCHEDULE_RETRY_WINDOW),
                ButtonKind::Ghost,
            )
            .border(1.0, t.border_subtle)
            .on_press(|s: &mut App| s.retry_window()),
        )
}

/// Centres `inner` and caps its width at the grid's maximum (a one-day column or a very wide
/// window must not stretch lessons into strips).
fn framed(m: &Metrics, inner: El) -> El {
    let inner = match m.grid_w {
        Some(w) => inner.w_full().max_w(w),
        None => inner.w_full(),
    };
    row().w_full().justify_center().child(inner)
}

/// `Wednesday, Dec 9, today` / `onsdag 9. dec., i dag`: how a day is named to assistive
/// technology.
pub(super) fn day_label(tr: &I18n, d: Date, today: bool) -> String {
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

fn day_headers(s: &App, t: &Theme, days: &[Date], m: &Metrics) -> El {
    let tr = s.tr();
    let today = s.now.date();
    let disc = m.size.pick(24.0, 28.0, 32.0);
    let number_px = m.size.pick(13.0, 15.0, 17.0);
    let mut r = row().w_full().h(m.header_h).child(el().w(m.gutter_w));
    for &d in days {
        let is_today = d == today;
        // A published exam on this day gets a small marker next to the date.
        let exam_subjects = super::absence::exam_subjects_on(tr, &s.view_snapshot().exams, d);
        let number = if is_today {
            row()
                .size(disc, disc)
                .center()
                .radius(disc / 2.0)
                .fill(t.accent_solid)
                .child(
                    text(d.day().to_string())
                        .font(ty::tabular(ty::sized(number_px, 700.0)))
                        .color(t.on_accent),
                )
        } else {
            row().size(disc, disc).center().child(
                text(d.day().to_string())
                    .font(ty::tabular(ty::sized(number_px, 600.0)))
                    .color(t.text_primary),
            )
        };
        r = r.child(
            row()
                .key(format!("day-head/{d}"))
                .role("heading")
                .level(2)
                .label(match exam_subjects.is_empty() {
                    true => day_label(tr, d, is_today),
                    false => i18n::fmt(
                        tr,
                        k::SCHEDULE_DAY_EXAM,
                        &[
                            ("day", &day_label(tr, d, is_today)),
                            ("subjects", &exam_subjects.join(", ")),
                        ],
                    ),
                })
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .center()
                .gap(space::S2)
                .child(
                    text(timeline::short_weekday(tr, d).to_uppercase())
                        .font(TextStyle::new(m.size.pick(11.0, 12.0, 14.0), 600.0).tracking(0.6))
                        .color(if is_today {
                            t.accent_primary
                        } else {
                            t.text_secondary
                        })
                        .a11y_hidden(),
                )
                .child(number.a11y_hidden())
                .children((!exam_subjects.is_empty()).then(|| {
                    row()
                        .key(format!("day-head/{d}/exam"))
                        .a11y_hidden()
                        .help(i18n::fmt(
                            tr,
                            k::SCHEDULE_EXAM_MARKER,
                            &[("subjects", &exam_subjects.join(", "))],
                        ))
                        .child(glyph(
                            Glyph::ClipboardList,
                            m.size.pick(14.0, 16.0, 18.0),
                            t.status_changed_text,
                        ))
                })),
        );
    }
    r
}

fn y_of(hour_minutes: f32, h0: i32, hour_h: f32) -> f32 {
    PAD_Y + (hour_minutes - (h0 * 60) as f32) / 60.0 * hour_h
}

fn grid<'a>(
    s: &App,
    t: &Theme,
    days: &[Date],
    (h0, h1): (i32, i32),
    events: &[studica_core::model::ScheduleEvent],
    lessons_of: &dyn Fn(Date) -> Vec<&'a Lesson>,
    m: &Metrics,
) -> El {
    let tr = s.tr();
    let unavailable = s.window_state() == Some(WindowState::Unavailable);
    let total = (h1 - h0) as f32 * m.hour_h + PAD_Y * 2.0;
    let now_min = timeline::minute_of_day(s.now);
    let show_now = days.contains(&s.now.date()) && now_min >= h0 * 60 && now_min <= h1 * 60;
    let now_y = y_of(now_min as f32, h0, m.hour_h);

    // Hour labels in the gutter (+ the live time pill).
    let mut gutter = el().key("grid/gutter").a11y_hidden().w(m.gutter_w).h(total);
    for h in h0..=h1 {
        gutter = gutter.child(
            text(format!("{h:02}:00"))
                .font(ty::tabular(ty::sized(m.hour_px(), 500.0)))
                .color(t.text_secondary)
                .pin(
                    None,
                    Some(y_of((h * 60) as f32, h0, m.hour_h) - m.hour_px() * 0.64),
                    Some(10.0),
                    None,
                ),
        );
    }
    if show_now {
        let pill_h = m.size.pick(16.0, 20.0, 22.0);
        gutter = gutter.child(
            row()
                .key("grid/now-pill")
                .h(pill_h)
                .px(m.size.pick(5.0, 6.0, 7.0))
                .center()
                .radius(radius::SM)
                .fill(t.accent_solid)
                .pin(None, Some(now_y - pill_h / 2.0), Some(4.0), None)
                .child(
                    text(timeline::clock(s.now))
                        .font(ty::tabular(ty::sized(m.hour_px(), 700.0)))
                        .color(t.on_accent),
                ),
        );
    }

    // Hour lines.
    let mut lines = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    for h in h0..=h1 {
        lines = lines.child(
            el().pin(
                Some(0.0),
                Some(y_of((h * 60) as f32, h0, m.hour_h)),
                Some(0.0),
                None,
            )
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
        column = if lessons.is_empty() && !unavailable {
            column
                .role("group")
                .label(i18n::fmt(tr, k::SCHEDULE_DAY_COL_EMPTY, &[("day", &name)]))
        } else if lessons.is_empty() {
            column.role("group").label(name)
        } else {
            let count = i18n::count(tr, p::COUNT_LESSON, lessons.len() as u64, &[]);
            column.role("list").label(i18n::fmt(
                tr,
                k::SCHEDULE_DAY_COL,
                &[("day", &name), ("lessons", &count)],
            ))
        };
        if lessons.is_empty() && m.detailed && !unavailable {
            column = column.child(
                col()
                    .a11y_hidden()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .center()
                    .gap(space::S2)
                    .child(glyph(
                        Glyph::Calendar,
                        m.size.pick(22.0, 28.0, 32.0),
                        t.border_subtle.mix(t.text_secondary, 0.5),
                    ))
                    .child(
                        text(i18n::t(tr, k::SCHEDULE_NO_LESSONS))
                            .font(ty::sized(m.size.pick(14.0, 16.0, 18.0), 500.0))
                            .color(t.text_secondary),
                    ),
            );
        }
        let placed = timeline::layout_day(lessons, h0, m.hour_h);
        // A banner (an all-day writing period) shares its column with the lessons it overlaps
        // but gives them most of the width, as long as its strip stays readable.
        let spans = timeline::lane_spans(&placed);
        let weights = timeline::lane_weights(
            &placed,
            m.size.pick(110.0, 130.0, 150.0),
            m.col_w - 2.0 * m.inset,
            m.lane_gap,
        );
        for ((p, weights), &span) in placed.iter().zip(&weights).zip(&spans) {
            let marks = Marks::for_lesson(tr, &p.lesson.id, events);
            column = column.child(placed_block(s, t, p, &marks, m, (weights, span)));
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
/// slot per lane (weighted by `weights`) so overlapping lessons sit side by side.
fn placed_block(
    s: &App,
    t: &Theme,
    p: &Placed<'_>,
    marks: &Marks,
    m: &Metrics,
    (weights, span): (&[f32], usize),
) -> El {
    let top = PAD_Y + p.top + 1.0;
    let height = (p.height - 2.0).max(14.0);
    let mut slots = row()
        .key(format!("slot/{}", p.lesson.id.0))
        .role("listitem")
        .pin(Some(m.inset), Some(top), Some(m.inset), None)
        .h(height)
        .gap(m.lane_gap);
    let weight = |lane: usize| weights.get(lane).copied().unwrap_or(1.0);
    let own: f32 = (p.lane..p.lane + span).map(weight).sum();
    for lane in 0..p.lanes.max(1) {
        if lane > p.lane && lane < p.lane + span {
            // Lanes the lesson spans are part of its own slot.
            continue;
        }
        slots = slots.child(if lane == p.lane {
            // The grown lane holds the padded block: padding on the grown element itself would
            // widen it past its lane (flex-basis 0 adds the padding on top of the share).
            col().grow(own).min_w(0.0).min_h(0.0).child(lesson_block(
                s,
                t,
                p.lesson,
                marks,
                height,
                m,
                m.lane_w(weights, lane, span),
            ))
        } else {
            el().grow(weight(lane)).min_w(0.0)
        });
    }
    slots
}

pub(super) struct Look {
    pub bar: Color,
    pub border: Color,
    pub border_w: f32,
    pub fill: Color,
}

pub(super) fn look(s: &App, t: &Theme, lesson: &Lesson, marks: &Marks, cancelled: bool) -> Look {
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
pub(super) fn a11y_label(s: &App, lesson: &Lesson, marks: &Marks, cancelled: bool) -> String {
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

/// Where a lesson's room goes in its block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoomAt {
    /// No room: nothing is drawn, not even a dash.
    Nowhere,
    /// Right-aligned on the subject's row.
    Inline,
    /// First on the meta row, ahead of the teacher (narrow layouts).
    Meta,
    /// A row of its own that wraps, so a long room list is never cut.
    Own,
}

fn lesson_block(
    s: &App,
    t: &Theme,
    lesson: &Lesson,
    marks: &Marks,
    height: f32,
    m: &Metrics,
    lane_w: f32,
) -> El {
    let tr = s.tr();
    let lane_m = m.for_lane(lane_w);
    let m = &lane_m;
    let detailed = m.detailed;
    let cancelled = lesson.is_cancelled() || marks.cancelled;
    let look = look(s, t, lesson, marks, cancelled);
    let rooms = timeline::rooms(&lesson.rooms);
    let id = lesson.id.clone();
    let inner_w = (lane_w - 2.0 * m.pad_x - 5.0 - 2.0 * look.border_w).max(40.0);
    let rows = m.rows_for(height);
    let room_line = m.room_px() * 1.4;
    let tall = !detailed && height >= m.tall_h;

    // Where the room goes: beside the subject when it fits, else on the meta row (narrow
    // layouts) or on a row of its own that wraps.
    let room_w = est_w(&rooms, m.room_px());
    let own_fits = if detailed {
        height >= 60.0
    } else {
        height >= m.rows3_h + room_line
    };
    let inline_cap = if detailed {
        m.size.pick(160.0, 200.0, 240.0)
    } else {
        (inner_w * 0.45).min(m.room_cap)
    };
    let room_at = if lesson.rooms.is_empty() {
        RoomAt::Nowhere
    } else if room_w <= inline_cap && !(m.narrow && !detailed) {
        RoomAt::Inline
    } else if m.narrow && !detailed && room_w <= inner_w * 0.9 {
        RoomAt::Meta
    } else if own_fits {
        RoomAt::Own
    } else if detailed {
        RoomAt::Inline
    } else {
        RoomAt::Meta
    };
    // A lane too narrow for any of the small print (a lesson sharing a small column with two
    // others) keeps the subject alone: every detail is in its accessible name and the
    // slide-over, and half a word in a 50-point strip helps nobody.
    let tiny = inner_w < 72.0;
    let room_at = if tiny && room_w > inner_w {
        RoomAt::Nowhere
    } else {
        room_at
    };

    // Row 1: subject (bold), wrapping onto a second line when there is height to spare, plus
    // the right-aligned room.
    let title_lines = if (detailed && height >= 80.0) || tall {
        2
    } else {
        1
    };
    let mut title = text(lesson.subject.clone())
        .font(m.title())
        .color(if cancelled {
            t.text_secondary
        } else {
            t.text_primary
        })
        .grow(1.0)
        .min_w(0.0);
    title = if title_lines > 1 {
        title.max_lines(title_lines)
    } else {
        title.truncate()
    };
    if cancelled {
        title = title.strike(0, lesson.subject.len(), Some(t.status_cancelled));
    }
    let mut row1 = row().gap(space::S2).child(title);
    if title_lines == 1 {
        row1 = row1.center_y();
    }
    if room_at == RoomAt::Inline {
        row1 = row1.child(
            text(rooms.clone())
                .font(m.room())
                .color(t.text_secondary)
                .truncate()
                .max_w(inline_cap.max(room_w)),
        );
    }
    let own_room = (room_at == RoomAt::Own).then(|| {
        text(rooms.clone())
            .font(m.room())
            .color(t.text_secondary)
            .max_lines(2)
            .min_w(0.0)
    });

    // Row 2: teacher initials · time range (week grid: only when non-standard, or when the
    // block is tall enough to show it for free).
    let show_time = detailed || tall || !timeline::is_standard(&lesson.time);
    let mut meta = Vec::new();
    if room_at == RoomAt::Meta {
        meta.push(rooms);
    }
    if !lesson.teachers.is_empty() {
        meta.push(timeline::teachers(&lesson.teachers));
    }
    if show_time {
        meta.push(timeline::clock_range(&lesson.time));
    }
    if tiny {
        meta.retain(|part| est_w(part, m.meta_px()) <= inner_w);
    }
    let meta_ink = if marks.time_delta.is_some() && !cancelled {
        t.status_changed
    } else {
        t.text_secondary
    };
    let has_meta = !meta.is_empty();
    // A meta line wider than the block (teacher and time in a squeezed lane) stacks its parts
    // when there is height for it, so the time is not cut.
    let meta_stacked =
        !detailed && rows >= 3 && meta.len() > 1 && est_w(&meta.join(" · "), m.meta_px()) > inner_w;
    let meta_row = if meta_stacked {
        let mut lines = col().gap(1.0).min_w(0.0);
        for part in &meta {
            lines = lines.child(
                text(part.clone())
                    .font(m.meta())
                    .color(meta_ink)
                    .truncate()
                    .min_w(0.0),
            );
        }
        lines
    } else {
        text(meta.join(" · "))
            .font(m.meta())
            .color(meta_ink)
            .truncate()
            .min_w(0.0)
    };

    // Badges: the change that matters most first.
    let bpx = m.meta_px();
    let mut badges = change_badges(tr, t, marks, cancelled, detailed, bpx);
    if tiny {
        badges.clear();
    }
    let homework =
        (lesson.has_homework && !tiny).then(|| glyph(Glyph::Book, m.glyph_px(), t.homework));
    let lead_text = meta
        .iter()
        .take(if room_at == RoomAt::Meta { 2 } else { 1 })
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ");

    let mut content = col()
        .key(format!("lesson-content/{}", id.0))
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .ml(5.0)
        .gap(m.row_gap());

    if detailed {
        // Day view: time · teacher + all badges on row 2, the note and homework flag on row 3.
        let mut faded = col().gap(m.row_gap()).child(row1);
        if let Some(own) = own_room {
            faded = faded.child(own);
        }
        // Time · teacher and every badge share row 2 when they fit; a squeezed lane gives the
        // badges a row of their own so the time is never cut.
        let badge_w: f32 = badges
            .iter()
            .map(|(_, n)| est_w(&"x".repeat(*n), m.meta_px()) + m.meta_px() * 1.1 + space::S2)
            .sum();
        let split = has_meta
            && !badges.is_empty()
            && est_w(&meta.join(" · "), m.meta_px()) + badge_w > inner_w;
        if has_meta || !badges.is_empty() {
            let mut row2 = row().center_y().gap(space::S2).child(if has_meta {
                meta_row.grow(1.0)
            } else {
                el().grow(1.0)
            });
            if split {
                faded = faded.child(row2);
                row2 = row().center_y().gap(space::S2);
            }
            let any = !badges.is_empty();
            for (b, _) in badges {
                row2 = row2.child(b);
            }
            if !split || any {
                faded = faded.child(row2);
            }
        }
        if let Some(note) = lesson.note.as_ref().filter(|_| height >= 64.0) {
            let mut note_row = row().center_y().gap(space::S2).child(
                text(note.clone())
                    // A teacher's note keeps its own direction (DESIGN §2a): Danish in Arabic stays LTR.
                    .dir(Direction::Auto)
                    .font(m.note())
                    .color(t.text_primary.mix(t.text_secondary, 0.35))
                    .max_lines(if height >= 160.0 { 4 } else { 2 })
                    .grow(1.0)
                    .min_w(0.0),
            );
            if homework.is_some() {
                note_row = note_row.child(homework_chip(tr, t, m));
            }
            faded = faded.child(note_row.mt(2.0));
        } else if homework.is_some() && height >= 50.0 {
            faded = faded.child(row().child(homework_chip(tr, t, m)).mt(2.0));
        }
        content = content.child(faded);
    } else {
        let mut top = col().gap(m.row_gap());
        let mut homework = homework;
        // The homework icon leaves the badge line for the meta row when the lead badge and the
        // icon would not both fit on it (a squeezed lane).
        let hw_up = rows >= 3
            && homework.is_some()
            && badges.first().is_some_and(|(_, n)| {
                est_w(&"x".repeat(*n), m.meta_px()) + m.meta_px() * 1.1 + space::S1 + m.glyph_px()
                    > inner_w
            });
        if rows == 1 {
            let mut r1 = row1;
            if let Some(h) = homework.take() {
                r1 = r1.child(h);
            }
            top = top.child(r1);
        } else {
            top = top.child(row1);
            if let Some(own) = own_room {
                top = top.child(own);
            }
            // Two rows leave no room for the badge line below, so the strongest change takes the
            // place of the time on row 2: the state still reads as a word, not only as a tint.
            let lead = (rows == 2 && !badges.is_empty()).then(|| badges.remove(0).0);
            if lead.is_some() || has_meta {
                let mut r2 = row().center_y().gap(space::S1);
                r2 = match lead {
                    Some(badge) => r2
                        .child(if lead_text.is_empty() {
                            el().grow(1.0)
                        } else {
                            text(lead_text)
                                .font(m.meta())
                                .color(t.text_secondary)
                                .truncate()
                                .min_w(0.0)
                                .grow(1.0)
                        })
                        .child(badge),
                    None => r2.child(meta_row.grow(1.0)),
                };
                if (rows == 2 || hw_up)
                    && let Some(h) = homework.take()
                {
                    r2 = r2.child(h);
                }
                top = top.child(r2);
            } else if (rows == 2 || hw_up)
                && let Some(h) = homework.take()
            {
                top = top.child(row().child(h));
            }
        }
        // Cancelled lessons dim to the secondary ink (struck through, with the red pill below).
        content = content.child(top);
        // A tall block has room to spare: the first lines of its note under the header rows, and
        // the badges anchored to the block's foot.
        if tall
            && !tiny
            && rows >= 3
            && let Some(note) = &lesson.note
        {
            let used = m.rows3_h
                + (title_lines - 1) as f32 * m.title_px() * 1.3
                + if room_at == RoomAt::Own {
                    room_line
                } else {
                    0.0
                };
            let note_line = m.note_px() * 1.4;
            let lines = (((height - used - 2.0 * m.pad_y) / note_line)
                .floor()
                .max(0.0) as usize)
                .min(4);
            if lines > 0 {
                content = content.child(
                    text(note.clone())
                        // A teacher's note keeps its own direction (DESIGN §2a): Danish in Arabic stays LTR.
                        .dir(Direction::Auto)
                        .font(m.note())
                        .color(t.text_primary.mix(t.text_secondary, 0.35))
                        .max_lines(lines)
                        .min_w(0.0)
                        .mt(space::S1),
                );
            }
        }
        if rows >= 3 {
            let mut bottom = row().center_y().gap(space::S1).mt(4.0);
            let reserve = if homework.is_some() { 26.0 } else { 0.0 };
            let per_char = 7.4 * m.meta_px() / 11.0;
            let fitted = ((inner_w - reserve) / per_char).floor().max(0.0) as usize;
            let mut budget = fitted;
            // The most important badge always shows (it ellipsizes in a squeezed lane); the
            // minor ones only when they fit whole beside it.
            for (i, (b, n)) in badges.into_iter().enumerate() {
                if i == 0 || n <= budget {
                    budget = budget.saturating_sub(n);
                    bottom = bottom.child(b);
                }
            }
            bottom = bottom.child(el().grow(1.0));
            if let Some(h) = homework.take() {
                bottom = bottom.child(h);
            }
            if tall {
                content = content.child(el().grow(1.0));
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
        .min_h(0.0)
        .px(m.pad_x)
        .py(m.pad_y)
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

/// A lesson's change badges, the one that matters most first, each with its length in
/// characters (for fitting them into a block). `full_time`: the long time-change wording (day
/// view, phone agenda) rather than the short one of a week-grid block.
pub(super) fn change_badges(
    tr: &I18n,
    t: &Theme,
    marks: &Marks,
    cancelled: bool,
    full_time: bool,
    bpx: f32,
) -> Vec<(El, usize)> {
    let mut badges: Vec<(El, usize)> = Vec::new();
    if cancelled {
        let label = i18n::t(tr, k::CHANGE_CANCELLED);
        badges.push((
            badge_sized(&label, t.status_cancelled, t.status_cancelled_text, bpx),
            label.chars().count(),
        ));
    }
    if marks.added {
        let label = i18n::t(tr, k::CHANGE_NEW);
        badges.push((
            badge_sized(&label, t.status_added, t.status_added_text, bpx),
            label.chars().count(),
        ));
    }
    if let Some(d) = &marks.room_delta {
        badges.push((
            badge_sized(d, t.status_changed, t.status_changed_text, bpx),
            d.chars().count(),
        ));
    }
    if let Some(d) = if full_time {
        &marks.time_delta
    } else {
        &marks.time_short
    } {
        badges.push((
            badge_sized(d, t.status_changed, t.status_changed_text, bpx),
            d.chars().count(),
        ));
    }
    if let Some(d) = &marks.teacher_delta {
        let label = i18n::fmt(tr, k::CHANGE_TEACHER, &[("delta", &d)]);
        let n = label.chars().count();
        badges.push((muted_badge_sized(t, &label, bpx), n));
    }
    if marks.note_updated {
        let label = i18n::t(tr, k::CHANGE_NOTE_UPDATED);
        badges.push((muted_badge_sized(t, &label, bpx), label.chars().count()));
    }
    badges
}

fn homework_chip(tr: &I18n, t: &Theme, m: &Metrics) -> El {
    row()
        .center_y()
        .gap(space::S1)
        .child(glyph(Glyph::Book, m.glyph_px(), t.homework))
        .child(
            text(i18n::t(tr, k::LESSON_HOMEWORK))
                .font(ty::sized(m.meta_px(), 600.0))
                .color(t.homework_text),
        )
}
