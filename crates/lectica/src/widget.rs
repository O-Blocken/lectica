//! The home-screen widget's content: which lesson to show and how, as a small serializable
//! model. Pure: lessons, change events and the clock go in, rendered (translated) text comes
//! out, so the choice of the current or next lesson, the change statuses and the next moment the
//! widget must refresh are unit-tested without a phone. The Android glue
//! (`android::widget`) reads the cache, calls [`build`] and hands the JSON to the Kotlin widget
//! provider, which only lays it out. The model holds no tokens or credentials: only text the
//! app shows on screen anyway.

use jiff::Span;
use jiff::civil::DateTime;
use rune_i18n::I18n;
use serde::Serialize;
use studica_core::model::{Lesson, LessonStatus, ScheduleEvent};

use crate::i18n::{self, k, p};
use crate::timeline::{self, Marks};

/// How many upcoming lessons after the headline lesson the model carries; the widget shows as
/// many as its size allows and counts the rest.
const MAX_REST: usize = 6;

/// A moment after midnight at which the widget refreshes to the new day.
const MIDNIGHT_SLACK_MINUTES: i64 = 1;

/// Whether the person can see their schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Account {
    /// Signed in and the schedule has synced at least once.
    Ready,
    /// Signed in, but nothing has synced yet.
    NoData,
    /// Signed out (or never signed in).
    SignedOut,
    /// The saved session ran out; signing in again is needed.
    Expired,
    /// Biometric lock is enabled, so the widget hides all schedule data.
    Locked,
}

/// What the widget shows, besides the lessons themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    /// Lessons, or an end-of-day message.
    Schedule,
    /// A prompt to open the app.
    Prompt,
}

/// How a lesson's row is styled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Normal,
    Cancelled,
    New,
    Moved,
    RoomChanged,
}

/// One lesson, as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// `08:15–09:45`
    pub time: String,
    pub subject: String,
    /// `Room 214`, empty without a room.
    pub room: String,
    pub status: Status,
    /// `Cancelled`, `Room changed`, ...; empty for a normal lesson.
    pub status_text: String,
}

/// Everything the Kotlin side draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub content: Content,
    /// Right-to-left language: the layout mirrors.
    pub rtl: bool,
    /// The prompt, or the end-of-day message when there is no headline lesson. Empty otherwise.
    pub message: String,
    /// `Now` or `Next`, over the headline lesson.
    pub label: String,
    /// The lesson in progress, or else the next one that is not cancelled.
    pub headline: Option<Row>,
    /// The other lessons of today that have not finished, in time order.
    pub rest: Vec<Row>,
    /// Total number of those lessons, including those omitted from the capped list.
    pub rest_total: usize,
    /// Today's high-priority changes, `2 changes today`; empty without any.
    pub changes: String,
    pub change_count: usize,
    /// When the widget's content next changes by itself (a lesson starts or ends, the day turns).
    #[serde(skip)]
    pub next_update: Option<DateTime>,
}

/// What [`build`] reads.
pub struct Input<'a> {
    pub account: Account,
    /// Cached lessons around `now` (any days; only today's are used).
    pub lessons: &'a [Lesson],
    /// The change log, newest first.
    pub events: &'a [ScheduleEvent],
    pub now: DateTime,
}

/// The widget's content at `now`.
pub fn build(tr: &I18n, input: &Input<'_>) -> Model {
    let mut model = Model {
        content: Content::Prompt,
        rtl: i18n::is_rtl(tr),
        message: String::new(),
        label: String::new(),
        headline: None,
        rest: Vec::new(),
        rest_total: 0,
        changes: String::new(),
        change_count: 0,
        next_update: None,
    };
    let prompt = match input.account {
        Account::Ready => None,
        Account::NoData => Some(k::WIDGET_NO_DATA),
        Account::SignedOut => Some(k::WIDGET_SIGNED_OUT),
        Account::Expired => Some(k::WIDGET_EXPIRED),
        Account::Locked => Some(k::LOCK_TITLE),
    };
    if let Some(key) = prompt {
        model.message = i18n::t(tr, key);
        return model;
    }
    model.content = Content::Schedule;
    let today = input.now.date();
    let mut lessons: Vec<&Lesson> = input
        .lessons
        .iter()
        .filter(|lesson| lesson.time.date() == today)
        .collect();
    lessons
        .sort_by(|a, b| (a.time.start, a.time.end, &a.id).cmp(&(b.time.start, b.time.end, &b.id)));

    let events: Vec<ScheduleEvent> = input
        .events
        .iter()
        .filter(|event| lessons.iter().any(|lesson| lesson.id == event.lesson().id))
        .cloned()
        .collect();
    let styled: Vec<(&Lesson, Status)> = lessons
        .iter()
        .map(|&lesson| (lesson, status_of(tr, lesson, &events)))
        .collect();

    let current = pick_headline(&styled, input.now);
    model.headline = current.map(|(lesson, status)| row(tr, lesson, status));
    model.label = match current {
        Some((lesson, _)) if lesson.time.start <= input.now => i18n::t(tr, k::PHONE_NOW),
        Some(_) => i18n::t(tr, k::WIDGET_NEXT),
        None => String::new(),
    };
    for (lesson, status) in styled
        .iter()
        .filter(|(lesson, _)| lesson.time.end > input.now)
        .filter(|(lesson, _)| current.is_none_or(|(head, _)| head.id != lesson.id))
    {
        model.rest_total += 1;
        if model.rest.len() < MAX_REST {
            model.rest.push(row(tr, lesson, *status));
        }
    }
    if model.headline.is_none() {
        let key = if lessons.is_empty() {
            k::WIDGET_NO_LESSONS
        } else {
            k::TRAY_NONE_LEFT
        };
        model.message = i18n::t(tr, key);
    }
    model.change_count = styled
        .iter()
        .filter(|(_, status)| *status != Status::Normal)
        .count();
    if model.change_count > 0 {
        model.changes = i18n::count(
            tr,
            p::WIDGET_CHANGES,
            u64::try_from(model.change_count).unwrap_or(u64::MAX),
            &[],
        );
    }
    model.next_update = next_update(&lessons, input.now);
    model
}

/// The lesson in progress; else the next one still to come. Cancelled lessons never headline.
fn pick_headline<'a>(
    styled: &[(&'a Lesson, Status)],
    now: DateTime,
) -> Option<(&'a Lesson, Status)> {
    let live = |status: Status| status != Status::Cancelled;
    styled
        .iter()
        .copied()
        .find(|(lesson, status)| live(*status) && lesson.time.start <= now && now < lesson.time.end)
        .or_else(|| {
            styled
                .iter()
                .copied()
                .find(|(lesson, status)| live(*status) && lesson.time.start > now)
        })
}

/// The status a lesson shows: its own cancellation, else the newest kind of change the log
/// holds for it (a new lesson, a moved one, a room change).
fn status_of(tr: &I18n, lesson: &Lesson, events: &[ScheduleEvent]) -> Status {
    if lesson.status == LessonStatus::Cancelled {
        return Status::Cancelled;
    }
    let marks = Marks::for_lesson(tr, &lesson.id, events);
    if marks.added {
        Status::New
    } else if marks.time_delta.is_some() {
        Status::Moved
    } else if marks.room_delta.is_some() {
        Status::RoomChanged
    } else {
        Status::Normal
    }
}

fn row(tr: &I18n, lesson: &Lesson, status: Status) -> Row {
    let status_text = match status {
        Status::Normal => String::new(),
        Status::Cancelled => i18n::t(tr, k::CHANGE_CANCELLED),
        Status::New => i18n::t(tr, k::CHANGE_NEW),
        Status::Moved => i18n::t(tr, k::CHANGE_TIME_SHIFTED),
        Status::RoomChanged => i18n::t(tr, k::CHANGE_ROOM_CHANGED),
    };
    let room = if lesson.rooms.is_empty() {
        String::new()
    } else {
        i18n::fmt(tr, k::WIDGET_ROOM, &[("rooms", &lesson.rooms.join(", "))])
    };
    let time = timeline::clock_range(&lesson.time);
    Row {
        // Times read left to right in every language: isolate them from the surrounding
        // right-to-left text.
        time: if i18n::is_rtl(tr) {
            format!("\u{2066}{time}\u{2069}")
        } else {
            time
        },
        subject: lesson.subject.clone(),
        room,
        status,
        status_text,
    }
}

/// The next instant after `now` at which a lesson of today starts or ends, or the start of the
/// next day, whichever comes first.
fn next_update(lessons: &[&Lesson], now: DateTime) -> Option<DateTime> {
    let midnight = now
        .date()
        .checked_add(Span::new().days(1))
        .ok()
        .and_then(|day| timeline::add_minutes(day.at(0, 0, 0, 0), MIDNIGHT_SLACK_MINUTES));
    lessons
        .iter()
        .flat_map(|lesson| [lesson.time.start, lesson.time.end])
        .filter(|&moment| moment > now)
        .chain(midnight)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::LanguagePref;
    use jiff::civil::date;
    use studica_core::model::{LessonId, TimeRange};

    fn english() -> I18n {
        let tr = i18n::translator();
        tr.set_locale(i18n::locale_for(LanguagePref::English, &tr));
        tr
    }

    fn at(hour: i8, minute: i8) -> DateTime {
        date(2026, 3, 10).at(hour, minute, 0, 0)
    }

    fn lesson(id: &str, subject: &str, start: (i8, i8), end: (i8, i8)) -> Lesson {
        Lesson {
            id: LessonId(id.to_owned()),
            subject: subject.to_owned(),
            time: TimeRange::new(at(start.0, start.1), at(end.0, end.1)),
            rooms: vec!["214".to_owned()],
            teachers: vec!["ABC".to_owned()],
            status: LessonStatus::Normal,
            note: None,
            has_homework: false,
        }
    }

    fn day() -> Vec<Lesson> {
        vec![
            lesson("a", "Matematik A", (8, 15), (9, 45)),
            lesson("b", "Dansk", (10, 5), (11, 35)),
            lesson("c", "Engelsk", (12, 10), (13, 40)),
        ]
    }

    fn build_at(lessons: &[Lesson], events: &[ScheduleEvent], now: DateTime) -> Model {
        build(
            &english(),
            &Input {
                account: Account::Ready,
                lessons,
                events,
                now,
            },
        )
    }

    fn subjects(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.subject.as_str()).collect()
    }

    #[test]
    fn before_school_the_first_lesson_is_next() {
        let model = build_at(&day(), &[], at(7, 30));
        assert_eq!(model.label, "Next");
        let head = model.headline.expect("a headline lesson");
        assert_eq!(head.subject, "Matematik A");
        assert_eq!(head.time, "08:15–09:45");
        assert_eq!(head.room, "Room 214");
        assert_eq!(subjects(&model.rest), ["Dansk", "Engelsk"]);
        assert_eq!(model.next_update, Some(at(8, 15)));
        assert!(model.changes.is_empty());
    }

    #[test]
    fn the_lesson_in_progress_is_now_and_the_rest_follow() {
        let model = build_at(&day(), &[], at(10, 30));
        assert_eq!(model.label, "Now");
        assert_eq!(model.headline.expect("headline").subject, "Dansk");
        assert_eq!(subjects(&model.rest), ["Engelsk"]);
        assert_eq!(model.next_update, Some(at(11, 35)));
    }

    #[test]
    fn a_lesson_ends_exactly_at_its_end() {
        let model = build_at(&day(), &[], at(9, 45));
        assert_eq!(model.label, "Next");
        assert_eq!(model.headline.expect("headline").subject, "Dansk");
    }

    #[test]
    fn between_lessons_the_next_one_is_next() {
        let model = build_at(&day(), &[], at(9, 50));
        assert_eq!(model.label, "Next");
        assert_eq!(model.headline.expect("headline").subject, "Dansk");
        assert_eq!(subjects(&model.rest), ["Engelsk"]);
        assert_eq!(model.next_update, Some(at(10, 5)));
    }

    #[test]
    fn after_the_last_lesson_there_is_an_end_of_day_message() {
        let model = build_at(&day(), &[], at(14, 0));
        assert!(model.headline.is_none());
        assert!(model.rest.is_empty());
        assert_eq!(model.message, "No more classes today");
        assert_eq!(model.content, Content::Schedule);
        assert_eq!(
            model.next_update,
            Some(date(2026, 3, 11).at(0, 1, 0, 0)),
            "nothing changes until the day turns"
        );
    }

    #[test]
    fn a_day_without_lessons_says_so() {
        let model = build_at(&[], &[], at(9, 0));
        assert_eq!(model.message, "No lessons today");
        let other_day = lesson("x", "Fysik", (8, 15), (9, 45));
        let mut tomorrow = other_day;
        tomorrow.time = TimeRange::new(
            date(2026, 3, 11).at(8, 15, 0, 0),
            date(2026, 3, 11).at(9, 45, 0, 0),
        );
        assert_eq!(
            build_at(&[tomorrow], &[], at(9, 0)).message,
            "No lessons today"
        );
    }

    #[test]
    fn a_cancelled_lesson_is_listed_but_never_headlines() {
        let mut lessons = day();
        lessons[0].status = LessonStatus::Cancelled;
        let model = build_at(&lessons, &[], at(8, 30));
        assert_eq!(model.label, "Next");
        assert_eq!(model.headline.as_ref().expect("headline").subject, "Dansk");
        let cancelled = model
            .rest
            .iter()
            .find(|row| row.subject == "Matematik A")
            .expect("the cancelled lesson stays visible");
        assert_eq!(cancelled.status, Status::Cancelled);
        assert_eq!(cancelled.status_text, "Cancelled");
        assert_eq!(model.change_count, 1);
        assert_eq!(model.changes, "1 change today");
    }

    #[test]
    fn only_cancelled_lessons_left_shows_the_message_and_the_list() {
        let mut lessons = day();
        lessons.truncate(1);
        lessons[0].status = LessonStatus::Cancelled;
        let model = build_at(&lessons, &[], at(7, 0));
        assert!(model.headline.is_none());
        assert_eq!(model.message, "No more classes today");
        assert_eq!(subjects(&model.rest), ["Matematik A"]);
    }

    #[test]
    fn change_log_entries_style_room_time_and_new_lessons() {
        let lessons = day();
        let events = vec![
            ScheduleEvent::LessonAdded {
                lesson: lessons[2].clone(),
            },
            ScheduleEvent::TimeShifted {
                lesson: lessons[1].clone(),
                from: TimeRange::new(at(9, 50), at(11, 20)),
                to: lessons[1].time,
            },
            ScheduleEvent::RoomChanged {
                lesson: lessons[0].clone(),
                from: vec!["112".to_owned()],
                to: vec!["214".to_owned()],
            },
            ScheduleEvent::NoteUpdated {
                lesson: lessons[2].clone(),
                from: None,
                to: Some("x".to_owned()),
            },
        ];
        let model = build_at(&lessons, &events, at(7, 0));
        let head = model.headline.expect("headline");
        assert_eq!(head.status, Status::RoomChanged);
        assert_eq!(head.status_text, "Room changed");
        assert_eq!(model.rest[0].status, Status::Moved);
        assert_eq!(model.rest[0].status_text, "Time shifted");
        assert_eq!(model.rest[1].status, Status::New);
        assert_eq!(model.rest[1].status_text, "NEW");
        assert_eq!(model.changes, "3 changes today");
    }

    #[test]
    fn events_of_other_lessons_do_not_style_today() {
        let lessons = day();
        let stranger = lesson("elsewhere", "Fysik", (8, 15), (9, 45));
        let events = vec![ScheduleEvent::LessonCancelled { lesson: stranger }];
        let model = build_at(&lessons, &events, at(7, 0));
        assert_eq!(model.change_count, 0);
        assert!(model.changes.is_empty());
    }

    #[test]
    fn a_lesson_without_a_room_shows_no_room_line() {
        let mut lessons = day();
        lessons[0].rooms.clear();
        let model = build_at(&lessons, &[], at(7, 0));
        assert_eq!(model.headline.expect("headline").room, "");
    }

    #[test]
    fn overlapping_lessons_keep_a_stable_order() {
        let lessons = vec![
            lesson("z", "Fysik", (8, 15), (9, 45)),
            lesson("y", "Kemi", (8, 15), (9, 45)),
        ];
        let first = build_at(&lessons, &[], at(7, 0));
        let mut reversed = lessons;
        reversed.reverse();
        assert_eq!(first, build_at(&reversed, &[], at(7, 0)));
        assert_eq!(first.headline.expect("headline").subject, "Kemi");
    }

    #[test]
    fn signed_out_expired_and_empty_accounts_prompt_to_open_the_app() {
        let tr = english();
        for (account, text) in [
            (Account::SignedOut, "Signed out. Open Lectica to sign in."),
            (
                Account::Expired,
                "Session expired. Open Lectica to sign in again.",
            ),
            (Account::NoData, "Open Lectica to load your schedule."),
        ] {
            let lessons = day();
            let model = build(
                &tr,
                &Input {
                    account,
                    lessons: &lessons,
                    events: &[],
                    now: at(9, 0),
                },
            );
            assert_eq!(model.content, Content::Prompt);
            assert_eq!(model.message, text);
            assert!(model.headline.is_none() && model.rest.is_empty());
        }
    }

    #[test]
    fn rest_is_capped_but_its_serialized_total_is_not() {
        let lessons: Vec<Lesson> = (0..12)
            .map(|n| lesson(&format!("l{n}"), "Fag", (8, 0), (8, 30)))
            .collect();
        let mut spread = lessons;
        for (n, lesson) in spread.iter_mut().enumerate() {
            let hour = i8::try_from(8 + n).unwrap_or(8);
            lesson.time = TimeRange::new(at(hour, 0), at(hour, 45));
        }
        let model = build_at(&spread, &[], at(7, 0));
        assert_eq!(model.rest.len(), MAX_REST);
        assert_eq!(model.rest_total, 11);
        assert_eq!(serde_json::to_value(&model).unwrap()["rest_total"], 11);
    }

    #[test]
    fn right_to_left_languages_mirror_and_isolate_times() {
        let tr = i18n::translator();
        tr.set_locale(i18n::locale_for(LanguagePref::Arabic, &tr));
        let lessons = day();
        let model = build(
            &tr,
            &Input {
                account: Account::Ready,
                lessons: &lessons,
                events: &[],
                now: at(7, 0),
            },
        );
        assert!(model.rtl);
        let head = model.headline.expect("headline");
        assert!(head.time.starts_with('\u{2066}') && head.time.ends_with('\u{2069}'));
        assert!(head.room.contains("214"));
        assert_ne!(model.label, "Next", "the label is translated");
    }

    #[test]
    fn every_language_renders_the_widget_strings() {
        let lessons = day();
        let mut events = vec![ScheduleEvent::LessonAdded {
            lesson: lessons[1].clone(),
        }];
        events.push(ScheduleEvent::LessonCancelled {
            lesson: lessons[2].clone(),
        });
        let mut cancelled = lessons.clone();
        cancelled[2].status = LessonStatus::Cancelled;
        let probe = i18n::translator();
        for info in probe.locales() {
            let tr = i18n::translator();
            tr.set_locale(tr.find_locale(info.id()).expect("locale"));
            let model = build(
                &tr,
                &Input {
                    account: Account::Ready,
                    lessons: &cancelled,
                    events: &events,
                    now: at(7, 0),
                },
            );
            assert!(!model.label.is_empty(), "{}: label", info.id());
            assert!(!model.changes.is_empty(), "{}: changes", info.id());
            assert!(!model.changes.contains("{{"), "{}: placeholders", info.id());
            assert!(
                model
                    .rest
                    .iter()
                    .all(|row| row.status == Status::Normal || !row.status_text.is_empty()),
                "{}: status text",
                info.id()
            );
        }
    }
}
