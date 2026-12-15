//! Change Log view (DESIGN §6.4): newest-first feed of every diff the poller detected. High
//! priority changes are prominent cards; low priority ones (teacher, note) are muted rows.
//! All wording comes from the message catalogs.

use super::theme::{Theme, radius, space, ty};
use super::widgets::{Glyph, glyph};
use crate::app::{App, ChangeEntry};
use crate::i18n::{self, I18n, k};
use crate::timeline;
use jiff::civil::DateTime;
use rune::{Color, El, ScrollSpec, col, el, row, text};
use studica_core::model::{Lesson, Priority, ScheduleEvent};

/// How one event is presented, shared by the feed and the detail slide-over.
pub struct Described {
    pub glyph: Glyph,
    /// Glyph and accent-bar colour.
    pub color: Color,
    /// The same hue for text on the card (4.5:1 on every surface the card can sit on).
    pub ink: Color,
    pub title: String,
    pub detail: String,
    /// `detail` as a screen reader should say it: weekdays in full, no arrows or dashes.
    pub spoken: String,
}

pub fn describe(tr: &I18n, t: &Theme, event: &ScheduleEvent) -> Described {
    let when = |lesson: &Lesson| {
        format!(
            "{} {}",
            timeline::short_weekday(tr, lesson.time.date()),
            timeline::ltr(tr, timeline::clock_range(&lesson.time))
        )
    };
    let said_when = |lesson: &Lesson| {
        timeline::speakable(
            tr,
            &i18n::fmt(
                tr,
                k::A11Y_WHEN_SPACE,
                &[
                    ("weekday", &timeline::long_weekday(tr, lesson.time.date())),
                    ("time", &timeline::clock_range(&lesson.time)),
                ],
            ),
        )
    };
    let mut described = describe_visual(tr, t, event, &when);
    described.spoken = match event {
        ScheduleEvent::RoomChanged { lesson, from, to } => format!(
            "{}, {}",
            said_when(lesson),
            i18n::fmt(
                tr,
                k::A11Y_ROOM_CHANGED,
                &[
                    ("from", &timeline::rooms(from)),
                    ("to", &timeline::rooms(to)),
                ],
            )
        ),
        ScheduleEvent::TimeShifted { lesson, from, to } => i18n::fmt(
            tr,
            k::CHANGE_TIME_WAS_NOW,
            &[
                ("weekday", &timeline::long_weekday(tr, lesson.time.date())),
                (
                    "from",
                    &timeline::speakable(tr, &timeline::spoken_range_from(tr, from, to)),
                ),
                ("to", &timeline::speakable(tr, &timeline::clock_range(to))),
            ],
        ),
        ScheduleEvent::TeacherChanged { lesson, from, to } => format!(
            "{}, {}",
            said_when(lesson),
            i18n::fmt(
                tr,
                k::A11Y_TEACHER_CHANGED,
                &[
                    ("from", &timeline::teachers(from)),
                    ("to", &timeline::teachers(to)),
                ],
            )
        ),
        _ => timeline::speakable(tr, &described.detail),
    };
    described
}

fn describe_visual(
    tr: &I18n,
    t: &Theme,
    event: &ScheduleEvent,
    when: &dyn Fn(&Lesson) -> String,
) -> Described {
    match event {
        ScheduleEvent::LessonCancelled { lesson } => Described {
            glyph: Glyph::Close,
            color: t.status_cancelled,
            ink: t.status_cancelled_text,
            title: i18n::t(tr, k::CHANGE_CANCELLED),
            detail: format!("{} · {}", when(lesson), timeline::rooms(&lesson.rooms)),
            spoken: String::new(),
        },
        ScheduleEvent::RoomChanged { lesson, from, to } => Described {
            glyph: Glyph::Pin,
            color: t.status_changed,
            ink: t.status_changed,
            title: i18n::t(tr, k::CHANGE_ROOM_CHANGED),
            detail: format!(
                "{} · {} → {}",
                when(lesson),
                timeline::rooms(from),
                timeline::rooms(to)
            ),
            spoken: String::new(),
        },
        ScheduleEvent::TimeShifted { lesson, from, to } => Described {
            glyph: Glyph::Clock,
            color: t.status_changed,
            ink: t.status_changed,
            title: i18n::t(tr, k::CHANGE_TIME_SHIFTED),
            detail: format!(
                "{} · {} → {}",
                when(lesson),
                timeline::clock_range_from(tr, from, to),
                timeline::ltr(tr, timeline::clock_range(to))
            ),
            spoken: String::new(),
        },
        ScheduleEvent::LessonAdded { lesson } => Described {
            glyph: Glyph::Plus,
            color: t.status_added,
            ink: t.status_added_text,
            title: i18n::t(tr, k::CHANGE_LESSON_ADDED),
            detail: format!("{} · {}", when(lesson), timeline::rooms(&lesson.rooms)),
            spoken: String::new(),
        },
        ScheduleEvent::TeacherChanged { lesson, from, to } => Described {
            glyph: Glyph::User,
            color: t.text_secondary,
            ink: t.text_secondary,
            title: i18n::t(tr, k::CHANGE_TEACHER_CHANGED),
            detail: format!(
                "{} · {} → {}",
                when(lesson),
                timeline::teachers(from),
                timeline::teachers(to)
            ),
            spoken: String::new(),
        },
        ScheduleEvent::NoteUpdated { lesson, to, .. } => Described {
            glyph: Glyph::Note,
            color: t.text_secondary,
            ink: t.text_secondary,
            title: i18n::t(tr, k::CHANGE_NOTE_UPDATED),
            detail: match to {
                Some(note) => format!(
                    "{} · {}",
                    when(lesson),
                    timeline::isolate(tr, &format!("“{note}”"))
                ),
                None => format!("{} · {}", when(lesson), i18n::t(tr, k::CHANGE_NOTE_REMOVED)),
            },
            spoken: String::new(),
        },
    }
}

/// `Today 08:02`, `Yesterday 16:47`, `Mon Dec 7, 15:10` (localized day words and date order).
pub fn when_detected(tr: &I18n, now: DateTime, at: DateTime) -> String {
    let day = at.date();
    let today = now.date();
    if day == today {
        i18n::fmt(tr, k::STAMP_TODAY, &[("time", &timeline::clock(at))])
    } else if day == timeline::add_days(today, -1) {
        i18n::fmt(tr, k::STAMP_YESTERDAY, &[("time", &timeline::clock(at))])
    } else {
        i18n::fmt(
            tr,
            k::STAMP_DATE,
            &[
                ("weekday", &timeline::short_weekday(tr, day)),
                ("month", &timeline::short_month(tr, day)),
                ("day", &day.day()),
                ("time", &timeline::clock(at)),
            ],
        )
    }
}

fn day_heading(tr: &I18n, now: DateTime, at: DateTime) -> String {
    let day = at.date();
    if day == now.date() {
        i18n::t(tr, k::DAY_TODAY)
    } else if day == timeline::add_days(now.date(), -1) {
        i18n::t(tr, k::DAY_YESTERDAY)
    } else {
        timeline::day_title(tr, day)
    }
}

/// The feed of detected changes. On the phone layout (`phone`) margins are tighter and each
/// card's time sits under its change instead of in a column of its own.
/// The feed's widest line: the same reading width as the Assignments and Absence pages.
const FEED_MAX_W: f32 = 900.0;

pub fn changes(s: &App, t: &Theme, phone: bool) -> El {
    let tr = s.tr();
    let mut feed = col()
        .key("changes/feed")
        .role("group")
        .label(i18n::t(tr, k::CHANGES_FEED_LABEL))
        .w_full()
        .grow(1.0)
        .max_w(FEED_MAX_W)
        .px(if phone { space::S4 } else { space::S6 })
        .py(space::S4)
        .gap(space::S2);
    // One section per day: a heading, then that day's entries as a list.
    let mut day_section: Option<(jiff::civil::Date, El, El)> = None;
    for (i, entry) in s.changes.iter().enumerate() {
        let day = entry.detected_at.date();
        let item = col()
            .role("listitem")
            .w_full()
            .child(entry_row(s, t, i, entry, phone));
        match day_section.take() {
            Some((d, head, list)) if d == day => day_section = Some((d, head, list.child(item))),
            previous => {
                if let Some((_, head, list)) = previous {
                    feed = feed.child(col().gap(space::S2).child(head).child(list));
                }
                let label = day_heading(tr, s.now, entry.detected_at);
                let head = text(label)
                    .key(format!("changes/day/{day}"))
                    .role("heading")
                    .level(2)
                    .font(ty::sm(650.0))
                    .color(t.text_secondary)
                    .mt(if i == 0 { 0.0 } else { space::S3 })
                    .mb(2.0);
                let list = col().role("list").w_full().gap(space::S2).child(item);
                day_section = Some((day, head, list));
            }
        }
    }
    if let Some((_, head, list)) = day_section {
        feed = feed.child(col().gap(space::S2).child(head).child(list));
    }
    if s.changes.is_empty() {
        feed = feed.child(
            text(i18n::t(tr, k::CHANGES_EMPTY))
                .font(ty::base(400.0))
                .color(t.text_secondary)
                .wrap(),
        );
    }
    // Centred with a capped width, like the other list views.
    col()
        .key("changes")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.bg_base)
        .scroll(ScrollSpec::default())
        .items_center()
        .child(feed)
}

fn entry_row(s: &App, t: &Theme, index: usize, entry: &ChangeEntry, phone: bool) -> El {
    let tr = s.tr();
    let d = describe(tr, t, &entry.event);
    let lesson = entry.event.lesson();
    let high = entry.event.priority() == Priority::High;
    let id = lesson.id.clone();
    let stamp = when_detected(tr, s.now, entry.detected_at);
    // Priority is said in words (the card styling is only a second cue), then the change.
    let label = i18n::fmt(
        tr,
        k::CHANGES_ENTRY_LABEL,
        &[
            ("subject", &lesson.subject),
            ("change", &d.title.to_lowercase()),
            (
                "priority",
                &if high {
                    i18n::t(tr, k::PRIORITY_HIGH)
                } else {
                    i18n::t(tr, k::PRIORITY_LOW)
                },
            ),
            ("detail", &d.spoken.trim_end_matches(['.', ' '])),
            ("detected", &timeline::speakable(tr, &stamp)),
        ],
    );

    let chip = row()
        .size(
            if high { 32.0 } else { 24.0 },
            if high { 32.0 } else { 24.0 },
        )
        .center()
        .radius(if high { radius::LG - 2.0 } else { 12.0 })
        .fill(if high {
            d.color.alpha(0.16)
        } else {
            t.bg_elevated
        })
        .child(glyph(d.glyph, if high { 16.0 } else { 13.0 }, d.color));

    let heading = row()
        .center_y()
        .gap(space::S2)
        .child(
            text(lesson.subject.clone())
                .font(if high { ty::base(650.0) } else { ty::sm(600.0) })
                .color(if high {
                    t.text_primary
                } else {
                    t.text_secondary
                }),
        )
        .child(text(d.title.clone()).font(ty::sm(600.0)).color(if high {
            d.ink
        } else {
            t.text_secondary
        }));
    let stamp_text = text(stamp)
        .font(ty::tabular(ty::xs(500.0)))
        .color(t.text_secondary);
    let (stamp_below, stamp_beside) = if phone {
        (Some(stamp_text), None)
    } else {
        (None, Some(stamp_text))
    };
    let body = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(heading.flex_wrap())
        .child(
            // Wraps rather than truncating, so a long note stays readable at a larger text size.
            text(d.detail)
                .font(ty::sm(400.0))
                .color(t.text_secondary)
                .wrap(),
        )
        .children(stamp_below);

    let mut card = row()
        .key(format!("change/{index}"))
        .role("button")
        .label(label)
        .focusable(true)
        .w_full()
        .center_y()
        .gap(space::S3)
        .radius(radius::LG - 2.0)
        .on_press(move |s: &mut App| s.select(id.clone()));
    if high {
        card = card
            .px(space::S4)
            .py(space::S3)
            .fill(t.bg_surface)
            .border(1.0, t.border_subtle)
            .hover_fill(t.bg_elevated)
            .press_fill(t.border_subtle)
            .child(
                el().pin(Some(0.0), Some(10.0), None, Some(10.0))
                    .w(3.0)
                    .radius(1.5)
                    .fill(d.color),
            );
    } else {
        card = card
            .px(space::S4)
            .py(space::S2)
            .hover_fill(t.bg_surface)
            .press_fill(t.bg_elevated);
    }
    card.child(chip).child(body).children(stamp_beside)
}
