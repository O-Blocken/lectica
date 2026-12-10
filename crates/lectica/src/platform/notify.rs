//! Native toast delivery, catalog rendering of the core's structured notifications, and the
//! small amount of de-duplication Lectica adds on top.
//!
//! `studica-core` reports *what* changed (language-free); this module renders DESIGN §7's
//! titles and bodies from the message catalogs in the user's language.

use rune_i18n::I18n;
use studica_core::{
    ChangeKind, Content, DayRelation, Notification as CoreNotification, SingleChange, Summary,
};

use crate::i18n::{self, k, p};
use crate::timeline;

/// One Windows / macOS / Linux toast identity chosen by Lectica itself.
#[cfg(not(target_os = "android"))]
pub fn register() -> Result<(), String> {
    rune_notify::register(&rune_notify::Identity::new(crate::APP_ID, i18n::APP_NAME))
}

/// `(title, body)` for one structured notification, in `tr`'s language (DESIGN §7).
pub fn render(tr: &I18n, notification: &CoreNotification) -> (String, String) {
    match &notification.content {
        Content::Single(change) => render_single(tr, notification.day, change),
        Content::Summary(summary) => render_summary(tr, notification.day, summary),
    }
}

/// `Today` / `today` / `I dag` / `i dag`, or the day's date beyond tomorrow.
fn day_phrase(tr: &I18n, day: DayRelation, lower: bool) -> String {
    match day {
        DayRelation::Today => i18n::t(
            tr,
            if lower {
                k::DAY_TODAY_LOWER
            } else {
                k::DAY_TODAY
            },
        ),
        DayRelation::Tomorrow => i18n::t(
            tr,
            if lower {
                k::DAY_TOMORROW_LOWER
            } else {
                k::DAY_TOMORROW
            },
        ),
        DayRelation::Date(date) => i18n::fmt(
            tr,
            k::DAY_DATE_SHORT,
            &[
                ("weekday", &i18n::weekday_long(tr, date)),
                ("day", &date.day()),
                ("month", &i18n::month_short(tr, date)),
            ],
        ),
    }
}

/// Room codes joined for display; blank codes drop out, an empty list reads "no room".
fn rooms_display(tr: &I18n, rooms: &[String]) -> String {
    let joined: Vec<&str> = rooms
        .iter()
        .map(|room| room.trim())
        .filter(|room| !room.is_empty())
        .collect();
    if joined.is_empty() {
        i18n::t(tr, k::NOTIFY_NO_ROOM)
    } else {
        joined.join(", ")
    }
}

fn render_single(tr: &I18n, day: DayRelation, change: &SingleChange) -> (String, String) {
    let change_word = i18n::t(
        tr,
        match change.kind {
            ChangeKind::Cancelled => k::NOTIFY_CHANGE_CANCELLED,
            ChangeKind::RoomChanged => k::NOTIFY_CHANGE_ROOM_CHANGED,
            ChangeKind::TimeShifted => k::NOTIFY_CHANGE_TIME_CHANGED,
            ChangeKind::Added => k::NOTIFY_CHANGE_LESSON_ADDED,
            ChangeKind::Other => k::NOTIFY_CHANGE_OTHER,
        },
    );
    let title = i18n::fmt(
        tr,
        k::NOTIFY_SINGLE_TITLE,
        &[("subject", &change.subject), ("change", &change_word)],
    );
    let day_text = day_phrase(tr, day, false);
    let time = timeline::clock_range(&change.time);
    let rooms = rooms_display(tr, &change.rooms);
    let body = match change.kind {
        ChangeKind::Cancelled if !change.rooms.is_empty() => i18n::fmt(
            tr,
            k::NOTIFY_BODY_CANCELLED,
            &[("day", &day_text), ("time", &time), ("rooms", &rooms)],
        ),
        ChangeKind::RoomChanged => {
            let previous = rooms_display(tr, change.previous_rooms.as_deref().unwrap_or(&[]));
            i18n::fmt(
                tr,
                k::NOTIFY_BODY_ROOM_CHANGED,
                &[
                    ("day", &day_text),
                    ("time", &time),
                    ("from", &previous),
                    ("to", &rooms),
                ],
            )
        }
        ChangeKind::TimeShifted => {
            let previous = change
                .previous_time
                .map(|range| timeline::clock_range_from(tr, &range, &change.time))
                .unwrap_or_default();
            i18n::fmt(
                tr,
                k::NOTIFY_BODY_TIME_CHANGED,
                &[("day", &day_text), ("time", &time), ("from", &previous)],
            )
        }
        ChangeKind::Added if !change.rooms.is_empty() => i18n::fmt(
            tr,
            k::NOTIFY_BODY_LESSON_ADDED,
            &[("day", &day_text), ("time", &time), ("rooms", &rooms)],
        ),
        _ => i18n::fmt(
            tr,
            k::NOTIFY_BODY_PLAIN,
            &[("day", &day_text), ("time", &time)],
        ),
    };
    (title, body)
}

fn render_summary(tr: &I18n, day: DayRelation, summary: &Summary) -> (String, String) {
    let total = summary.cancelled + summary.time_shifted + summary.room_changed + summary.added;
    let title = i18n::fmt(
        tr,
        k::NOTIFY_SUMMARY_TITLE,
        &[("count", &total), ("day", &day_phrase(tr, day, true))],
    );

    let mut parts = Vec::new();
    if summary.cancelled > 0 {
        parts.push(i18n::count(
            tr,
            p::NOTIFY_COUNT_CANCELLED,
            summary.cancelled as u64,
            &[],
        ));
    }
    if summary.time_shifted > 0 {
        parts.push(i18n::count(
            tr,
            p::NOTIFY_COUNT_TIME_CHANGED,
            summary.time_shifted as u64,
            &[],
        ));
    }
    if summary.room_changed > 0 {
        let mut part = i18n::count(
            tr,
            p::NOTIFY_COUNT_ROOM_CHANGED,
            summary.room_changed as u64,
            &[],
        );
        let details: Vec<String> = summary
            .room_details
            .iter()
            .map(|detail| {
                i18n::fmt(
                    tr,
                    k::NOTIFY_ROOM_DETAIL,
                    &[
                        ("subject", &detail.subject),
                        ("rooms", &rooms_display(tr, &detail.rooms)),
                    ],
                )
            })
            .collect();
        if !details.is_empty() {
            part.push_str(&format!(" ({})", details.join(", ")));
        }
        parts.push(part);
    }
    if summary.added > 0 {
        parts.push(i18n::count(
            tr,
            p::NOTIFY_COUNT_ADDED,
            summary.added as u64,
            &[],
        ));
    }
    (title, parts.join(", "))
}

pub trait ToastSink {
    fn post(&mut self, id: &str, title: &str, body: &str) -> bool;
}

#[derive(Default)]
pub struct RuneToastSink;

impl ToastSink for RuneToastSink {
    /// `rune-notify` has no Android backend, so Android posts through the app's notification
    /// channel instead (`crate::android::post_notification`).
    #[cfg(target_os = "android")]
    fn post(&mut self, id: &str, title: &str, body: &str) -> bool {
        crate::android::post_notification(id, title, body)
    }

    #[cfg(not(target_os = "android"))]
    fn post(&mut self, id: &str, title: &str, body: &str) -> bool {
        rune_notify::post(
            &rune_notify::Notification::new(id, title)
                .body(body)
                .sound(true),
        )
    }
}

/// Delivers schedule toasts unless paused and one session-expiry toast per expired session.
pub struct NotificationDispatcher<S = RuneToastSink> {
    sink: S,
    next_id: u64,
    session_expired_active: bool,
    #[cfg(test)]
    dry_run: bool,
    #[cfg(test)]
    session_expired_posts: usize,
}

impl Default for NotificationDispatcher<RuneToastSink> {
    fn default() -> Self {
        Self::new(RuneToastSink)
    }
}

#[cfg(test)]
impl NotificationDispatcher<RuneToastSink> {
    pub fn dry_run() -> Self {
        Self {
            dry_run: true,
            ..Self::default()
        }
    }
}

impl<S: ToastSink> NotificationDispatcher<S> {
    pub fn new(sink: S) -> Self {
        Self {
            sink,
            next_id: 0,
            session_expired_active: false,
            #[cfg(test)]
            dry_run: false,
            #[cfg(test)]
            session_expired_posts: 0,
        }
    }

    /// Renders each structured notification through `tr`'s catalogs and posts it.
    pub fn schedule(&mut self, tr: &I18n, notifications: &[CoreNotification], paused: bool) {
        if paused {
            tracing::info!(
                count = notifications.len(),
                "schedule notifications suppressed by user preference"
            );
            return;
        }
        for notification in notifications {
            self.next_id = self.next_id.wrapping_add(1);
            let id = format!("schedule-{}", self.next_id);
            let (title, body) = render(tr, notification);
            let posted = self.sink.post(&id, &title, &body);
            tracing::info!(posted, "schedule notification dispatched");
        }
    }

    pub fn session_expired(&mut self, tr: &I18n) {
        if self.session_expired_active {
            tracing::debug!("duplicate session-expiry notification suppressed");
            return;
        }
        self.session_expired_active = true;
        #[cfg(test)]
        {
            self.session_expired_posts += 1;
            if self.dry_run {
                return;
            }
        }
        let posted = self.sink.post(
            "session-expired",
            &i18n::t(tr, k::NOTIFY_SESSION_EXPIRED_TITLE),
            &i18n::t(tr, k::NOTIFY_SESSION_EXPIRED_BODY),
        );
        tracing::info!(posted, "session-expiry notification dispatched");
    }

    pub fn session_restored(&mut self) {
        self.session_expired_active = false;
    }

    #[cfg(test)]
    pub fn session_expired_post_count(&self) -> usize {
        self.session_expired_posts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::datetime;
    use studica_core::{Priority, TimeRange};

    fn en() -> I18n {
        i18n::translator()
    }

    fn da() -> I18n {
        let tr = i18n::translator();
        tr.set_locale(tr.find_locale("da").expect("da locale"));
        tr
    }

    fn test_time() -> TimeRange {
        TimeRange::new(
            datetime(2026, 12, 9, 12, 10, 0, 0),
            datetime(2026, 12, 9, 13, 40, 0, 0),
        )
    }

    fn single(kind: ChangeKind) -> CoreNotification {
        CoreNotification {
            day: DayRelation::Today,
            content: Content::Single(SingleChange {
                kind,
                subject: "Matematik A".to_owned(),
                time: test_time(),
                rooms: vec!["214".to_owned()],
                previous_rooms: (kind == ChangeKind::RoomChanged).then(|| vec!["B12".to_owned()]),
                previous_time: (kind == ChangeKind::TimeShifted).then(|| {
                    TimeRange::new(
                        datetime(2026, 12, 9, 10, 5, 0, 0),
                        datetime(2026, 12, 9, 11, 35, 0, 0),
                    )
                }),
            }),
            priority: Priority::High,
            events: Vec::new(),
        }
    }

    #[test]
    fn single_change_toasts_render_in_english_and_danish() {
        assert_eq!(
            render(&en(), &single(ChangeKind::Cancelled)),
            (
                "Matematik A — Cancelled".to_owned(),
                "Today 12:10–13:40 (originally Lok. 214)".to_owned()
            )
        );
        assert_eq!(
            render(&da(), &single(ChangeKind::Cancelled)),
            (
                "Matematik A — Aflyst".to_owned(),
                "I dag 12:10–13:40 (oprindeligt Lok. 214)".to_owned()
            )
        );
        assert_eq!(
            render(&en(), &single(ChangeKind::RoomChanged)),
            (
                "Matematik A — Room changed".to_owned(),
                "Today 12:10–13:40 (B12 -> 214)".to_owned()
            )
        );
        assert_eq!(
            render(&da(), &single(ChangeKind::RoomChanged)),
            (
                "Matematik A — Lokale ændret".to_owned(),
                "I dag 12:10–13:40 (B12 → 214)".to_owned()
            )
        );
        assert_eq!(
            render(&en(), &single(ChangeKind::TimeShifted)),
            (
                "Matematik A — Time changed".to_owned(),
                "Today 12:10–13:40 (was 10:05–11:35)".to_owned()
            )
        );
        assert_eq!(
            render(&en(), &single(ChangeKind::Added)),
            (
                "Matematik A — Lesson added".to_owned(),
                "Today 12:10–13:40 (Lok. 214)".to_owned()
            )
        );
    }

    #[test]
    fn the_day_beyond_tomorrow_is_a_date_in_both_languages() {
        let mut notification = single(ChangeKind::Cancelled);
        notification.day = DayRelation::Date(jiff::civil::date(2026, 12, 16));
        assert_eq!(
            render(&en(), &notification).1,
            "Wednesday 16 Dec 12:10–13:40 (originally Lok. 214)"
        );
        assert_eq!(
            render(&da(), &notification).1,
            "onsdag 16. dec. 12:10–13:40 (oprindeligt Lok. 214)"
        );

        notification.day = DayRelation::Tomorrow;
        assert_eq!(
            render(&en(), &notification).1,
            "Tomorrow 12:10–13:40 (originally Lok. 214)"
        );
        assert_eq!(
            render(&da(), &notification).1,
            "I morgen 12:10–13:40 (oprindeligt Lok. 214)"
        );
    }

    #[test]
    fn summary_toasts_render_counts_and_room_details_in_both_languages() {
        let notification = CoreNotification {
            day: DayRelation::Today,
            content: Content::Summary(Summary {
                cancelled: 2,
                time_shifted: 0,
                room_changed: 1,
                added: 0,
                room_details: vec![studica_core::RoomDetail {
                    subject: "Fysik B".to_owned(),
                    rooms: vec!["Lab 2".to_owned()],
                }],
            }),
            priority: Priority::High,
            events: Vec::new(),
        };
        assert_eq!(
            render(&en(), &notification),
            (
                "3 schedule changes today".to_owned(),
                "2 lessons cancelled, 1 room change (Fysik B -> Lab 2)".to_owned()
            )
        );
        assert_eq!(
            render(&da(), &notification),
            (
                "3 ændringer i skemaet i dag".to_owned(),
                "2 lektioner aflyst, 1 lokaleændring (Fysik B → Lab 2)".to_owned()
            )
        );
    }

    #[derive(Default)]
    struct MemorySink(Vec<(String, String, String)>);

    impl ToastSink for MemorySink {
        fn post(&mut self, id: &str, title: &str, body: &str) -> bool {
            self.0
                .push((id.to_owned(), title.to_owned(), body.to_owned()));
            true
        }
    }

    #[test]
    fn schedule_toasts_respect_pause() {
        let mut dispatcher = NotificationDispatcher::new(MemorySink::default());
        dispatcher.schedule(&en(), &[single(ChangeKind::Cancelled)], true);
        assert!(dispatcher.sink.0.is_empty());
        dispatcher.schedule(&en(), &[single(ChangeKind::Cancelled)], false);
        assert_eq!(dispatcher.sink.0.len(), 1);
        assert_eq!(dispatcher.sink.0[0].1, "Matematik A — Cancelled");
    }

    #[test]
    fn expired_session_posts_once_until_restored_even_while_schedule_is_paused() {
        let mut dispatcher = NotificationDispatcher::new(MemorySink::default());
        dispatcher.session_expired(&en());
        dispatcher.session_expired(&da());
        assert_eq!(dispatcher.sink.0.len(), 1, "once per expired session");
        assert_eq!(dispatcher.sink.0[0].0, "session-expired");
        assert_eq!(dispatcher.sink.0[0].1, "Session expired");
        assert_eq!(
            dispatcher.sink.0[0].2,
            "Sign in again to resume schedule updates."
        );
        dispatcher.session_restored();
        dispatcher.session_expired(&da());
        assert_eq!(dispatcher.sink.0.len(), 2);
        assert_eq!(dispatcher.sink.0[1].1, "Session udløbet");
        assert_eq!(
            dispatcher.sink.0[1].2,
            "Log ind igen for at genoptage skemaopdateringer."
        );
    }
}
