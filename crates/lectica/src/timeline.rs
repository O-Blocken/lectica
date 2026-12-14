//! Pure date and grid-geometry helpers for the schedule views. No Rune types in here, so the
//! maths (week ranges, auto-expanding hour axis, overlap lanes, change badges) is unit-tested
//! without a window. Date words come from the message catalogs: every helper takes the
//! translator (`&rune_i18n::I18n`) so tests can render any locale.

use jiff::Span;
use jiff::civil::{Date, DateTime, Weekday};
use rune_i18n::I18n;
use studica_core::model::{Lesson, LessonId, ScheduleEvent, TimeRange};

use crate::i18n::{self, k};

/// The grid always covers at least these hours (DESIGN §6.2); lessons outside widen it.
pub const MIN_START_HOUR: i32 = 8;
pub const MIN_END_HOUR: i32 = 16;

/// Module slots of the demo school: a lesson at exactly one of these needs no time label in the
/// week grid (the axis already tells), any other time range is printed on the block.
const STANDARD_MODULES: [((i8, i8), (i8, i8)); 4] = [
    ((8, 15), (9, 45)),
    ((10, 5), (11, 35)),
    ((12, 10), (13, 40)),
    ((13, 55), (15, 25)),
];

pub fn is_standard(range: &TimeRange) -> bool {
    let hm = |dt: DateTime| (dt.hour(), dt.minute());
    STANDARD_MODULES
        .iter()
        .any(|&(s, e)| s == hm(range.start) && e == hm(range.end))
}

/// Monday of the week containing `date`.
pub fn week_start(date: Date) -> Date {
    add_days(date, -i32::from(date.weekday().to_monday_zero_offset()))
}

pub fn add_days(date: Date, days: i32) -> Date {
    date.checked_add(Span::new().days(days)).unwrap_or(date)
}

pub fn add_minutes(dt: DateTime, minutes: i64) -> Option<DateTime> {
    dt.checked_add(Span::new().minutes(minutes)).ok()
}

pub fn is_weekend(date: Date) -> bool {
    matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday)
}

/// A weekend day maps to the following Monday, a weekday to itself (the grid shows Mon–Fri).
pub fn school_day(date: Date) -> Date {
    match date.weekday() {
        Weekday::Saturday => add_days(date, 2),
        Weekday::Sunday => add_days(date, 1),
        _ => date,
    }
}

/// The next (`dir > 0`) or previous (`dir < 0`) school day, skipping weekends.
///
/// `dir == 0` stays put (mapping a weekend to its school day), and a saturating `Date::MIN` /
/// `Date::MAX` edge ends the walk instead of looping forever.
pub fn step_school_day(date: Date, dir: i32) -> Date {
    let dir = dir.signum();
    if dir == 0 {
        return school_day(date);
    }
    let mut d = add_days(date, dir);
    while is_weekend(d) {
        let next = add_days(d, dir);
        if next == d {
            return d;
        }
        d = next;
    }
    d
}

pub fn week_days(date: Date) -> [Date; 5] {
    let monday = week_start(date);
    [0, 1, 2, 3, 4].map(|i| add_days(monday, i))
}

pub fn iso_week(date: Date) -> i8 {
    date.iso_week_date().week()
}

/// `Mon` / `man.`.
pub fn short_weekday(tr: &I18n, date: Date) -> String {
    i18n::weekday_short(tr, date)
}

/// `Monday` / `mandag`.
pub fn long_weekday(tr: &I18n, date: Date) -> String {
    i18n::weekday_long(tr, date)
}

/// `Dec` / `dec.`.
pub fn short_month(tr: &I18n, date: Date) -> String {
    i18n::month_short(tr, date)
}

/// `Week 50 · Dec 2026` / `Uge 50 · dec. 2026` (months spelled out when the school week
/// straddles two).
pub fn week_title(tr: &I18n, date: Date) -> String {
    let [mon, .., fri] = week_days(date);
    let week = iso_week(mon);
    let span = if (mon.year(), mon.month()) == (fri.year(), fri.month()) {
        i18n::fmt(
            tr,
            k::DATE_MONTH_YEAR,
            &[("month", &short_month(tr, mon)), ("year", &mon.year())],
        )
    } else if mon.year() == fri.year() {
        i18n::fmt(
            tr,
            k::DATE_MONTHS_SAME_YEAR,
            &[
                ("from", &short_month(tr, mon)),
                ("to", &short_month(tr, fri)),
                ("year", &fri.year()),
            ],
        )
    } else {
        i18n::fmt(
            tr,
            k::DATE_MONTHS_CROSS_YEAR,
            &[
                ("from", &short_month(tr, mon)),
                ("from_year", &mon.year()),
                ("to", &short_month(tr, fri)),
                ("to_year", &fri.year()),
            ],
        )
    };
    i18n::fmt(tr, k::DATE_WEEK_TITLE, &[("week", &week), ("span", &span)])
}

/// `Wednesday, Dec 9` / `onsdag 9. dec.` — the day-month order follows the language.
pub fn day_title(tr: &I18n, date: Date) -> String {
    day_label_on(tr, date, k::DATE_DAY_TITLE)
}

fn day_label_on(tr: &I18n, date: Date, key: i18n::Key) -> String {
    i18n::fmt(
        tr,
        key,
        &[
            ("weekday", &long_weekday(tr, date)),
            ("month", &short_month(tr, date)),
            ("day", &date.day()),
        ],
    )
}

/// `08:15` (24-hour in every language).
pub fn clock(dt: DateTime) -> String {
    format!("{:02}:{:02}", dt.hour(), dt.minute())
}

/// `08:15–09:45` (24-hour, en dash; language-neutral).
pub fn clock_range(range: &TimeRange) -> String {
    format!("{}–{}", clock(range.start), clock(range.end))
}

/// Times and ranges read left to right in every language. In a right-to-left interface, wraps
/// `text` in a left-to-right isolate (U+2066 … U+2069) so the bidi algorithm does not turn
/// `10:05–11:35` inside a right-to-left sentence into `11:35–10:05`; [`speakable`] drops it.
pub fn ltr(tr: &I18n, text: String) -> String {
    if i18n::is_rtl(tr) {
        format!("\u{2066}{text}\u{2069}")
    } else {
        text
    }
}

/// Someone else's text (a teacher's note) inside a sentence of the interface: in a right-to-left
/// interface it goes in a first-strong isolate (U+2068 … U+2069), so Danish keeps its own order
/// and its full stop does not jump to the start; [`speakable`] drops the marks.
pub fn isolate(tr: &I18n, text: &str) -> String {
    if i18n::is_rtl(tr) {
        format!("\u{2068}{text}\u{2069}")
    } else {
        text.to_owned()
    }
}

/// `08:15–09:45`, prefixed with the short weekday (`Tue 08:15–09:45`) when the range falls on
/// a different day than `other`: a cross-day shift must say which day it came from. The range
/// is isolated left to right in right-to-left languages ([`ltr`]).
pub fn clock_range_from(tr: &I18n, range: &TimeRange, other: &TimeRange) -> String {
    let time = ltr(tr, clock_range(range));
    if range.date() == other.date() {
        time
    } else {
        format!("{} {time}", short_weekday(tr, range.date()))
    }
}

/// Like [`clock_range_from`], but with the full weekday for screen readers.
pub fn spoken_range_from(tr: &I18n, range: &TimeRange, other: &TimeRange) -> String {
    if range.date() == other.date() {
        clock_range(range)
    } else {
        format!("{} {}", long_weekday(tr, range.date()), clock_range(range))
    }
}

pub fn minute_of_day(dt: DateTime) -> i32 {
    i32::from(dt.hour()) * 60 + i32::from(dt.minute())
}

/// The first and one-past-last hour the grid shows for `lessons` (auto-expanding, clamped to a
/// day).
pub fn hour_range<'a>(lessons: impl IntoIterator<Item = &'a Lesson>) -> (i32, i32) {
    let (mut start, mut end) = (MIN_START_HOUR, MIN_END_HOUR);
    for lesson in lessons {
        start = start.min(minute_of_day(lesson.time.start) / 60);
        let end_min = if lesson.time.end.date() > lesson.time.start.date() {
            24 * 60
        } else {
            minute_of_day(lesson.time.end)
        };
        end = end.max((end_min + 59) / 60);
    }
    (start.clamp(0, 23), end.clamp(start + 1, 24))
}

/// A lesson placed in a day column: which side-by-side lane it sits in and its vertical box in
/// points, relative to the first hour line.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed<'a> {
    pub lesson: &'a Lesson,
    pub lane: usize,
    pub lanes: usize,
    pub top: f32,
    pub height: f32,
}

/// Lays one day's lessons out: sorted by start, overlapping ones split into side-by-side lanes
/// (greedy first-fit; every lesson of an overlap cluster shares the cluster's lane count).
pub fn layout_day<'a>(
    mut lessons: Vec<&'a Lesson>,
    start_hour: i32,
    px_per_hour: f32,
) -> Vec<Placed<'a>> {
    lessons.sort_by_key(|l| (l.time.start, l.time.end));
    let mut placed: Vec<Placed<'a>> = Vec::with_capacity(lessons.len());
    let mut lane_ends: Vec<DateTime> = Vec::new();
    let mut cluster_start = 0;
    let mut cluster_end: Option<DateTime> = None;
    for (i, lesson) in lessons.iter().enumerate() {
        if cluster_end.is_some_and(|end| lesson.time.start >= end) {
            let lanes = lane_ends.len().max(1);
            for p in &mut placed[cluster_start..] {
                p.lanes = lanes;
            }
            lane_ends.clear();
            cluster_start = i;
            cluster_end = None;
        }
        let lane = match lane_ends.iter().position(|&end| end <= lesson.time.start) {
            Some(free) => free,
            None => {
                lane_ends.push(lesson.time.end);
                lane_ends.len() - 1
            }
        };
        if let Some(slot) = lane_ends.get_mut(lane) {
            *slot = lesson.time.end;
        }
        cluster_end = Some(cluster_end.map_or(lesson.time.end, |e| e.max(lesson.time.end)));
        let from = (minute_of_day(lesson.time.start) - start_hour * 60) as f32;
        let end_min = if lesson.time.end.date() > lesson.time.start.date() {
            // A lesson that spans midnight runs to the end of the day, matching `hour_range`.
            24 * 60
        } else {
            minute_of_day(lesson.time.end)
        };
        let minutes = (end_min - minute_of_day(lesson.time.start)).max(15);
        placed.push(Placed {
            lesson,
            lane,
            lanes: 1,
            top: from / 60.0 * px_per_hour,
            height: minutes as f32 / 60.0 * px_per_hour,
        });
    }
    let lanes = lane_ends.len().max(1);
    for p in &mut placed[cluster_start..] {
        p.lanes = lanes;
    }
    placed
}

/// A lesson at least this long (minutes) is a banner (a writing period, a project week), not a
/// module: it should not take half a column from the lessons it overlaps.
pub const BANNER_MINUTES: i32 = 300;

/// How many lanes each placed lesson spans: its own, plus every free lane to its right up to the
/// first lane holding a lesson that overlaps it in time (the usual calendar rule, so a lesson
/// that only overlaps a banner does not keep a lane open for lessons it never meets).
pub fn lane_spans(placed: &[Placed<'_>]) -> Vec<usize> {
    placed
        .iter()
        .map(|p| {
            let overlaps = |q: &Placed<'_>| {
                q.lesson.time.start < p.lesson.time.end && p.lesson.time.start < q.lesson.time.end
            };
            let mut span = 1;
            while p.lane + span < p.lanes
                && !placed
                    .iter()
                    .any(|q| q.lane == p.lane + span && overlaps(q))
            {
                span += 1;
            }
            span
        })
        .collect()
}

/// Relative widths of the lanes each placed lesson sits in, one vector per entry of `placed`
/// (every lesson of an overlap cluster gets the cluster's weights). A lane holding only banners
/// is cut down to about `banner_px` points of the `avail_w` a column offers (lanes `lane_gap`
/// apart), but never wider than a module's lane, never more than two fifths of its cluster and
/// never under half a module lane; every other lane weighs `1.0`. A cluster of only banners or of no banners stays even. `placed` must come from
/// [`layout_day`] (start order).
pub fn lane_weights(
    placed: &[Placed<'_>],
    banner_px: f32,
    avail_w: f32,
    lane_gap: f32,
) -> Vec<Vec<f32>> {
    let mut out = vec![Vec::new(); placed.len()];
    let mut from = 0;
    while from < placed.len() {
        let mut to = from;
        let mut end = placed[from].lesson.time.end;
        while to + 1 < placed.len() && placed[to + 1].lesson.time.start < end {
            to += 1;
            end = end.max(placed[to].lesson.time.end);
        }
        let cluster = &placed[from..=to];
        let lanes = cluster.first().map_or(1, |p| p.lanes.max(1));
        let mut banner = vec![true; lanes];
        let mut used = vec![false; lanes];
        for p in cluster {
            let minutes = minute_of_day(p.lesson.time.end) - minute_of_day(p.lesson.time.start);
            if let Some(u) = used.get_mut(p.lane) {
                *u = true;
            }
            if minutes < BANNER_MINUTES
                && let Some(b) = banner.get_mut(p.lane)
            {
                *b = false;
            }
        }
        let banners = (0..lanes).filter(|&i| used[i] && banner[i]).count();
        let others = used.iter().filter(|u| **u).count() - banners;
        let weight = if banners > 0 && others > 0 {
            let total = (avail_w - lane_gap * (lanes - 1) as f32).max(1.0);
            let room = total - banner_px * banners as f32;
            // At most two fifths of the cluster, so lessons keep most of a narrow column.
            let cap = (others as f32 * 2.0 / 3.0 / banners as f32).clamp(0.5, 1.0);
            if room > 0.0 {
                (banner_px * others as f32 / room).clamp(0.5, cap)
            } else {
                cap
            }
        } else {
            1.0
        };
        let weights: Vec<f32> = (0..lanes)
            .map(|i| if used[i] && banner[i] { weight } else { 1.0 })
            .collect();
        for slot in &mut out[from..=to] {
            slot.clone_from(&weights);
        }
        from = to + 1;
    }
    out
}

/// How a lesson currently looks, folded from the change events that mention it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    pub cancelled: bool,
    pub added: bool,
    /// `B12 → C04`
    pub room_delta: Option<String>,
    /// `13:55–15:25 → 14:10–15:40`
    pub time_delta: Option<String>,
    /// `13:55 → 14:10`: the compact form for narrow blocks.
    pub time_short: Option<String>,
    /// `ABC → DEF`
    pub teacher_delta: Option<String>,
    pub note_updated: bool,
}

impl Marks {
    /// Fold the change events that mention one lesson into its marks.
    ///
    /// Events arrive newest first (the change log's order) and are folded oldest first, so the
    /// newest change of each kind wins over stale deltas, and a later `LessonAdded` reinstates a
    /// lesson an earlier cancellation had marked.
    pub fn for_lesson(tr: &I18n, id: &LessonId, events: &[ScheduleEvent]) -> Marks {
        let mut marks = Marks::default();
        for event in events.iter().rev().filter(|e| &e.lesson().id == id) {
            match event {
                ScheduleEvent::LessonCancelled { .. } => marks.cancelled = true,
                ScheduleEvent::LessonAdded { .. } => {
                    marks.added = true;
                    marks.cancelled = false;
                }
                ScheduleEvent::RoomChanged { from, to, .. } => {
                    marks.room_delta = Some(format!("{} → {}", rooms(from), rooms(to)));
                }
                ScheduleEvent::TimeShifted { from, to, .. } => {
                    marks.time_delta = Some(format!(
                        "{} → {}",
                        clock_range_from(tr, from, to),
                        clock_range(to)
                    ));
                    marks.time_short = Some(format!("{} → {}", clock(from.start), clock(to.start)));
                }
                ScheduleEvent::TeacherChanged { from, to, .. } => {
                    marks.teacher_delta = Some(format!("{} → {}", teachers(from), teachers(to)));
                }
                ScheduleEvent::NoteUpdated { .. } => marks.note_updated = true,
            }
        }
        marks
    }

    /// Room or time moved: the amber treatment.
    pub fn changed(&self) -> bool {
        self.room_delta.is_some() || self.time_delta.is_some()
    }

    /// What changed, in words a screen reader can say (`room changed from B12 to C04`), most
    /// important first. A cancellation is the lesson's own status, so callers say it themselves.
    pub fn spoken(&self, tr: &I18n) -> Vec<String> {
        let mut parts = Vec::new();
        if self.added {
            parts.push(i18n::t(tr, k::A11Y_NEW_LESSON));
        }
        if let Some(d) = &self.room_delta {
            let (from, to) = delta_sides(d);
            parts.push(i18n::fmt(
                tr,
                k::A11Y_ROOM_CHANGED,
                &[("from", &from), ("to", &to)],
            ));
        }
        if let Some(d) = &self.time_delta {
            parts.push(i18n::fmt(
                tr,
                k::A11Y_TIME_CHANGED,
                &[("from", &speakable(tr, delta_sides(d).0))],
            ));
        }
        if let Some(d) = &self.teacher_delta {
            let (from, to) = delta_sides(d);
            parts.push(i18n::fmt(
                tr,
                k::A11Y_TEACHER_CHANGED,
                &[("from", &from), ("to", &to)],
            ));
        }
        if self.note_updated {
            parts.push(i18n::t(tr, k::A11Y_NOTE_UPDATED));
        }
        parts
    }
}

/// The visual shorthand of a label as a screen reader should say it: `10:05–11:35` becomes
/// `10:05 to 11:35` (`… til …` in Danish), `B12 → C04` becomes `B12 to C04` and the middle dot
/// becomes a comma, so no punctuation symbol is read out by name.
pub fn speakable(tr: &I18n, text: &str) -> String {
    let to = format!(" {} ", i18n::t(tr, k::SPEAKABLE_TO));
    text.replace(['\u{2066}', '\u{2068}', '\u{2069}'], "")
        .replace(" → ", &to)
        .replace(['→', '–'], &to)
        .replace(" · ", ", ")
        .replace('·', ",")
        .replace(['“', '”'], "")
        .replace("  ", " ")
}

/// Splits a `from → to` delta (`Marks::room_delta` and friends) into its two sides.
pub fn delta_sides(delta: &str) -> (&str, &str) {
    delta.split_once(" → ").unwrap_or((delta, delta))
}

pub fn rooms(rooms: &[String]) -> String {
    if rooms.is_empty() {
        "—".to_owned()
    } else {
        rooms.join(", ")
    }
}

pub fn teachers(teachers: &[String]) -> String {
    if teachers.is_empty() {
        "—".to_owned()
    } else {
        teachers.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, datetime};
    use studica_core::model::LessonStatus;

    /// The source (English) translator: the default of every helper under test.
    fn en() -> I18n {
        i18n::translator()
    }

    fn da() -> I18n {
        let tr = i18n::translator();
        tr.set_locale(tr.find_locale("da").expect("da locale"));
        tr
    }

    #[test]
    fn times_are_isolated_left_to_right_only_in_right_to_left_languages() {
        let ar = i18n::translator();
        ar.set_locale(ar.find_locale("ar").expect("ar locale"));
        assert_eq!(ltr(&en(), "10:05–11:35".to_owned()), "10:05–11:35");
        assert_eq!(
            ltr(&ar, "10:05–11:35".to_owned()),
            "\u{2066}10:05–11:35\u{2069}"
        );
        // Screen readers get the plain words.
        assert!(!speakable(&ar, &ltr(&ar, "10:05–11:35".to_owned())).contains('\u{2066}'));
    }

    #[test]
    fn other_peoples_text_keeps_its_own_direction_in_right_to_left_languages() {
        let ar = i18n::translator();
        ar.set_locale(ar.find_locale("ar").expect("ar locale"));
        assert_eq!(isolate(&en(), "Husk kittel."), "Husk kittel.");
        assert_eq!(isolate(&ar, "Husk kittel."), "\u{2068}Husk kittel.\u{2069}");
        assert_eq!(
            speakable(&ar, &isolate(&ar, "Husk kittel.")),
            "Husk kittel."
        );
    }

    fn lesson(id: &str, start: DateTime, end: DateTime) -> Lesson {
        Lesson {
            id: LessonId(id.to_owned()),
            subject: "Matematik A".to_owned(),
            time: TimeRange::new(start, end),
            rooms: vec!["214".to_owned()],
            teachers: vec!["ABC".to_owned()],
            status: LessonStatus::Normal,
            note: None,
            has_homework: false,
        }
    }

    #[test]
    fn week_helpers_follow_iso_weeks_in_both_languages() {
        let wed = date(2026, 12, 9);
        assert_eq!(week_start(wed), date(2026, 12, 7));
        assert_eq!(iso_week(wed), 50);
        assert_eq!(week_title(&en(), wed), "Week 50 · Dec 2026");
        assert_eq!(week_title(&da(), wed), "Uge 50 · dec. 2026");
        assert_eq!(week_days(wed)[4], date(2026, 12, 11));
        assert_eq!(week_start(date(2026, 12, 13)), date(2026, 12, 7));
        assert_eq!(week_title(&en(), date(2027, 1, 28)), "Week 4 · Jan 2027");
        assert_eq!(
            week_title(&en(), date(2026, 12, 30)),
            "Week 53 · Dec 2026–Jan 2027"
        );
    }

    #[test]
    fn day_titles_follow_the_language_date_order() {
        let wed = date(2026, 12, 9);
        assert_eq!(day_title(&en(), wed), "Wednesday, Dec 9");
        assert_eq!(day_title(&da(), wed), "onsdag 9. dec.");
    }

    #[test]
    fn school_day_stepping_skips_weekends() {
        assert_eq!(step_school_day(date(2026, 12, 11), 1), date(2026, 12, 14));
        assert_eq!(step_school_day(date(2026, 12, 14), -1), date(2026, 12, 11));
        assert_eq!(school_day(date(2026, 12, 12)), date(2026, 12, 14));
        assert_eq!(school_day(date(2026, 12, 13)), date(2026, 12, 14));
    }

    #[test]
    fn school_day_stepping_never_loops() {
        // A zero step on a weekend used to spin forever in the weekend-skipping loop.
        assert_eq!(step_school_day(date(2026, 12, 12), 0), date(2026, 12, 14));
        assert_eq!(step_school_day(date(2026, 12, 13), 0), date(2026, 12, 14));
        assert_eq!(step_school_day(date(2026, 12, 9), 0), date(2026, 12, 9));
    }

    #[test]
    fn midnight_spanning_lessons_keep_their_height() {
        let late = lesson(
            "late",
            date(2026, 12, 9).at(23, 0, 0, 0),
            date(2026, 12, 10).at(0, 30, 0, 0),
        );
        assert_eq!(hour_range([&late]), (8, 24), "the axis widens to midnight");
        let placed = layout_day(vec![&late], 23, 60.0);
        let height = placed[0].height;
        assert!(
            (height - 60.0).abs() < 0.01,
            "23:00 to midnight is one full hour, not the 15-minute minimum: {height}"
        );
    }

    #[test]
    fn hour_range_defaults_and_expands() {
        let day = date(2026, 12, 9);
        let normal = lesson("a", day.at(8, 15, 0, 0), day.at(9, 45, 0, 0));
        assert_eq!(hour_range([&normal]), (8, 16));
        let early = lesson("b", day.at(7, 30, 0, 0), day.at(8, 15, 0, 0));
        let late = lesson("c", day.at(15, 40, 0, 0), day.at(17, 5, 0, 0));
        assert_eq!(hour_range([&normal, &early, &late]), (7, 18));
        assert_eq!(hour_range(std::iter::empty()), (8, 16));
    }

    #[test]
    fn overlapping_lessons_share_lanes() {
        let day = date(2026, 12, 9);
        let a = lesson("a", day.at(10, 5, 0, 0), day.at(11, 35, 0, 0));
        let b = lesson("b", day.at(11, 0, 0, 0), day.at(12, 0, 0, 0));
        let c = lesson("c", day.at(13, 0, 0, 0), day.at(14, 0, 0, 0));
        let placed = layout_day(vec![&c, &b, &a], 8, 60.0);
        let by_id = |id: &str| {
            placed
                .iter()
                .find(|p| p.lesson.id.0 == id)
                .map(|p| (p.lane, p.lanes))
        };
        assert_eq!(by_id("a"), Some((0, 2)));
        assert_eq!(by_id("b"), Some((1, 2)));
        assert_eq!(by_id("c"), Some((0, 1)));
        let a_box = placed.iter().find(|p| p.lesson.id.0 == "a");
        let near = |got: Option<f32>, want: f32| got.is_some_and(|g| (g - want).abs() < 0.01);
        assert!(near(a_box.map(|p| p.top), 125.0));
        assert!(near(a_box.map(|p| p.height), 90.0));
    }

    #[test]
    fn banner_lanes_get_the_banner_weight_only_next_to_modules() {
        let day = date(2026, 12, 9);
        let banner = lesson("w", day.at(8, 0, 0, 0), day.at(16, 0, 0, 0));
        let a = lesson("a", day.at(8, 15, 0, 0), day.at(9, 45, 0, 0));
        let b = lesson("b", day.at(10, 5, 0, 0), day.at(11, 35, 0, 0));
        let c = lesson("c", day.at(10, 30, 0, 0), day.at(12, 0, 0, 0));
        let placed = layout_day(vec![&b, &banner, &a, &c], 8, 60.0);
        // A roomy column cuts the banner's lane to half a module lane at most...
        let weights = lane_weights(&placed, 100.0, 900.0, 0.0);
        assert_eq!(weights.len(), placed.len());
        for (p, w) in placed.iter().zip(&weights) {
            assert_eq!(w.len(), p.lanes, "{}", p.lesson.id.0);
            assert_eq!(w[0], 0.5, "lane 0 is the banner's: {}", p.lesson.id.0);
            assert!(w[1..].iter().all(|x| *x == 1.0));
        }
        // ...a tighter one gives it its 100 points (the other 350 go to the two module lanes)...
        let tight = lane_weights(&placed, 100.0, 450.0, 0.0);
        assert!(
            tight
                .iter()
                .all(|w| w.len() == 3 && (w[0] - 200.0 / 350.0).abs() < 1e-6)
        );
        // ...and a narrow one leaves the lanes even (two module lanes beside the banner).
        let narrow = lane_weights(&placed, 100.0, 150.0, 0.0);
        assert!(narrow.iter().all(|w| w.iter().all(|x| *x == 1.0)));
        // A banner beside a single lesson never takes more than two fifths of the column.
        let pair = layout_day(vec![&banner, &a], 8, 60.0);
        let weights = lane_weights(&pair, 110.0, 154.0, 2.0);
        assert!(
            weights
                .iter()
                .all(|w| (w[0] - 2.0 / 3.0).abs() < 1e-6 && w[1] == 1.0)
        );
        // Alone, a banner keeps the full column; two banners stay even.
        let solo = layout_day(vec![&banner], 8, 60.0);
        assert_eq!(lane_weights(&solo, 100.0, 300.0, 0.0), vec![vec![1.0]]);
        let other = lesson("o", day.at(9, 0, 0, 0), day.at(15, 0, 0, 0));
        let two = layout_day(vec![&banner, &other], 8, 60.0);
        assert!(
            lane_weights(&two, 100.0, 300.0, 0.0)
                .iter()
                .all(|w| w == &vec![1.0, 1.0])
        );
        // Modules that merely follow each other are separate clusters.
        let later = layout_day(vec![&a, &b], 8, 60.0);
        assert_eq!(
            lane_weights(&later, 100.0, 300.0, 0.0),
            vec![vec![1.0], vec![1.0]]
        );
    }

    #[test]
    fn a_lesson_spans_the_free_lanes_to_its_right() {
        let day = date(2026, 12, 9);
        let banner = lesson("w", day.at(8, 0, 0, 0), day.at(16, 0, 0, 0));
        let a = lesson("a", day.at(8, 15, 0, 0), day.at(9, 45, 0, 0));
        let b = lesson("b", day.at(10, 5, 0, 0), day.at(11, 35, 0, 0));
        let c = lesson("c", day.at(10, 30, 0, 0), day.at(12, 0, 0, 0));
        let placed = layout_day(vec![&banner, &a, &b, &c], 8, 60.0);
        let spans = lane_spans(&placed);
        let span_of = |id: &str| {
            placed
                .iter()
                .position(|p| p.lesson.id.0 == id)
                .map(|i| spans[i])
        };
        assert_eq!(
            span_of("w"),
            Some(1),
            "a banner's right neighbour overlaps it"
        );
        assert_eq!(
            span_of("a"),
            Some(2),
            "a meets only the banner: it takes both free lanes"
        );
        assert_eq!(span_of("b"), Some(1), "b and c share the rest");
        assert_eq!(span_of("c"), Some(1));
        let solo = layout_day(vec![&a], 8, 60.0);
        assert_eq!(lane_spans(&solo), vec![1]);
    }

    #[test]
    fn standard_modules_are_recognised() {
        let day = datetime(2026, 12, 9, 10, 5, 0, 0);
        let std = TimeRange::new(day, datetime(2026, 12, 9, 11, 35, 0, 0));
        let odd = TimeRange::new(day, datetime(2026, 12, 9, 11, 0, 0, 0));
        assert!(is_standard(&std));
        assert!(!is_standard(&odd));
    }

    #[test]
    fn marks_fold_events_by_lesson() {
        let day = date(2026, 12, 9);
        let l = lesson("a", day.at(12, 10, 0, 0), day.at(13, 40, 0, 0));
        // Newest first, like the change log hands them out.
        let events = vec![
            ScheduleEvent::NoteUpdated {
                lesson: l.clone(),
                from: None,
                to: Some("x".to_owned()),
            },
            ScheduleEvent::RoomChanged {
                lesson: l.clone(),
                from: vec!["B12".to_owned()],
                to: vec!["C04".to_owned()],
            },
        ];
        let marks = Marks::for_lesson(&en(), &l.id, &events);
        assert_eq!(marks.room_delta.as_deref(), Some("B12 → C04"));
        assert!(marks.changed() && marks.note_updated && !marks.cancelled && !marks.added);
        assert_eq!(
            Marks::for_lesson(&en(), &LessonId("zzz".into()), &events),
            Marks::default()
        );
    }

    #[test]
    fn marks_keep_the_newest_delta_and_reinstate_readded_lessons() {
        let day = date(2026, 12, 9);
        let l = lesson("a", day.at(12, 10, 0, 0), day.at(13, 40, 0, 0));
        // A room change yesterday and another today: the newest one must win.
        let events = vec![
            ScheduleEvent::RoomChanged {
                lesson: l.clone(),
                from: vec!["B12".to_owned()],
                to: vec!["C04".to_owned()],
            },
            ScheduleEvent::RoomChanged {
                lesson: l.clone(),
                from: vec!["A1".to_owned()],
                to: vec!["B12".to_owned()],
            },
        ];
        let marks = Marks::for_lesson(&en(), &l.id, &events);
        assert_eq!(marks.room_delta.as_deref(), Some("B12 → C04"));

        // Cancelled, then reinstated: the lesson is active again and must not render cancelled.
        let events = vec![
            ScheduleEvent::LessonAdded { lesson: l.clone() },
            ScheduleEvent::LessonCancelled { lesson: l.clone() },
        ];
        let marks = Marks::for_lesson(&en(), &l.id, &events);
        assert!(marks.added);
        assert!(!marks.cancelled, "a later addition reinstates the lesson");

        // Cancelled after being added stays cancelled.
        let events = vec![
            ScheduleEvent::LessonCancelled { lesson: l.clone() },
            ScheduleEvent::LessonAdded { lesson: l.clone() },
        ];
        let marks = Marks::for_lesson(&en(), &l.id, &events);
        assert!(marks.cancelled && marks.added);
    }

    #[test]
    fn cross_day_time_shifts_name_the_day_they_came_from() {
        let wed = date(2026, 12, 9);
        let l = lesson("a", wed.at(8, 15, 0, 0), wed.at(9, 45, 0, 0));
        let from = TimeRange::new(
            date(2026, 12, 8).at(8, 15, 0, 0),
            date(2026, 12, 8).at(9, 45, 0, 0),
        );
        let events = vec![ScheduleEvent::TimeShifted {
            lesson: l.clone(),
            from,
            to: l.time,
        }];
        let marks = Marks::for_lesson(&en(), &l.id, &events);
        assert_eq!(
            marks.time_delta.as_deref(),
            Some("Tue 08:15–09:45 → 08:15–09:45"),
            "a cross-day shift names the old day; the lesson header already names the new one"
        );

        let same_day = TimeRange::new(wed.at(12, 10, 0, 0), wed.at(13, 40, 0, 0));
        assert_eq!(clock_range_from(&en(), &same_day, &l.time), "12:10–13:40");
        assert_eq!(clock_range_from(&en(), &from, &l.time), "Tue 08:15–09:45");
    }

    #[test]
    fn spoken_marks_say_the_change_in_the_current_language() {
        let day = date(2026, 12, 9);
        let l = lesson("a", day.at(12, 10, 0, 0), day.at(13, 40, 0, 0));
        let events = vec![
            ScheduleEvent::RoomChanged {
                lesson: l.clone(),
                from: vec!["B12".to_owned()],
                to: vec!["C04".to_owned()],
            },
            ScheduleEvent::TimeShifted {
                lesson: l.clone(),
                from: TimeRange::new(day.at(12, 10, 0, 0), day.at(13, 40, 0, 0)),
                to: TimeRange::new(day.at(13, 55, 0, 0), day.at(15, 25, 0, 0)),
            },
        ];
        let marks = Marks::for_lesson(&en(), &l.id, &events);
        assert_eq!(
            marks.spoken(&en()),
            [
                "room changed from B12 to C04",
                "time changed, was 12:10 to 13:40"
            ]
        );
        assert_eq!(
            marks.spoken(&da()),
            [
                "lokale ændret fra B12 til C04",
                "tidspunkt ændret, var 12:10 til 13:40"
            ]
        );
    }

    #[test]
    fn speakable_spells_out_symbols_in_the_current_language() {
        assert_eq!(speakable(&en(), "10:05–11:35"), "10:05 to 11:35");
        assert_eq!(speakable(&en(), "B12 → C04"), "B12 to C04");
        assert_eq!(
            speakable(&en(), "Wed 12:10–13:40 · Lab 2 → C04"),
            "Wed 12:10 to 13:40, Lab 2 to C04"
        );
        assert_eq!(
            speakable(&en(), "Mon · “Bring a laptop”"),
            "Mon, Bring a laptop"
        );
        assert_eq!(speakable(&da(), "10:05–11:35"), "10:05 til 11:35");
        assert_eq!(delta_sides("B12 → C04"), ("B12", "C04"));
        assert_eq!(delta_sides("B12"), ("B12", "B12"));
    }
}
