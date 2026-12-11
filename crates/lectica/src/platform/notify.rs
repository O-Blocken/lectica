//! Native toast delivery, catalog rendering of the core's structured notifications, and the
//! small amount of de-duplication Lectica adds on top.
//!
//! `studica-core` reports *what* changed (language-free); this module renders DESIGN §7's
//! titles and bodies from the message catalogs in the user's language.

use rune_i18n::I18n;
use studica_core::{
    Alert, ChangeKind, Content, DayRelation, DeadlineItem, DeadlineKind,
    Notification as CoreNotification, SingleChange, Summary,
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

/// Deadlines listed in one toast body before the rest is summarised as "+N more".
const DEADLINE_LINES: usize = 4;

/// `(title, body)` for a deadline reminder, new-grade notice or weekly preview.
///
/// A grade is spelled out only when `show_grades` is set; otherwise the toast names the subject
/// and asks the person to open the app, so nothing sensitive sits on a lock screen.
pub fn render_alert(tr: &I18n, alert: &Alert, show_grades: bool) -> (String, String) {
    match alert {
        Alert::Deadlines { items, .. } => render_deadlines(tr, items),
        Alert::NewGrades { grades, .. } => render_grades(tr, grades, show_grades),
        Alert::Weekly { preview, .. } => {
            let title = i18n::t(tr, k::NOTIFY_WEEKLY_TITLE);
            let mut parts = Vec::new();
            for (n, key) in [
                (preview.changes, p::NOTIFY_WEEKLY_CHANGES),
                (preview.cancelled, p::NOTIFY_COUNT_CANCELLED),
                (preview.deadlines, p::NOTIFY_WEEKLY_DEADLINES),
                (preview.exams, p::NOTIFY_WEEKLY_EXAMS),
            ] {
                if n > 0 {
                    parts.push(i18n::count(tr, key, n as u64, &[]));
                }
            }
            (title, parts.join(", "))
        }
    }
}

fn deadline_item_name(tr: &I18n, item: &DeadlineItem) -> String {
    match item.kind {
        DeadlineKind::Assignment if !item.title.trim().is_empty() => i18n::fmt(
            tr,
            k::NOTIFY_DEADLINE_ITEM_ASSIGNMENT,
            &[("title", &item.title), ("class", &item.class_name)],
        ),
        DeadlineKind::Assignment => item.class_name.clone(),
        DeadlineKind::Homework => i18n::fmt(
            tr,
            k::NOTIFY_DEADLINE_ITEM_HOMEWORK,
            &[("class", &item.class_name)],
        ),
    }
}

fn render_deadlines(tr: &I18n, items: &[DeadlineItem]) -> (String, String) {
    if let [item] = items {
        let title = i18n::fmt(
            tr,
            k::NOTIFY_DEADLINE_TITLE_SINGLE,
            &[("item", &deadline_item_name(tr, item))],
        );
        let body = i18n::fmt(
            tr,
            k::NOTIFY_DEADLINE_BODY_SINGLE,
            &[
                ("day", &day_phrase(tr, item.day, true)),
                ("time", &timeline::clock(item.due)),
            ],
        );
        return (title, body);
    }
    let title = i18n::count(tr, p::NOTIFY_DEADLINE_TITLE_MANY, items.len() as u64, &[]);
    let mut lines: Vec<String> = items
        .iter()
        .take(DEADLINE_LINES)
        .map(|item| {
            i18n::fmt(
                tr,
                k::NOTIFY_DEADLINE_LINE,
                &[
                    ("item", &deadline_item_name(tr, item)),
                    ("day", &day_phrase(tr, item.day, true)),
                    ("time", &timeline::clock(item.due)),
                ],
            )
        })
        .collect();
    if items.len() > DEADLINE_LINES {
        lines.push(i18n::count(
            tr,
            p::NOTIFY_DEADLINE_MORE,
            (items.len() - DEADLINE_LINES) as u64,
            &[],
        ));
    }
    (title, lines.join("; "))
}

fn render_grades(tr: &I18n, grades: &[studica_core::NewGrade], show: bool) -> (String, String) {
    if let [grade] = grades {
        let title = i18n::fmt(
            tr,
            k::NOTIFY_GRADE_TITLE_SINGLE,
            &[("subject", &grade.subject)],
        );
        let body = if show && !grade.label.trim().is_empty() {
            i18n::fmt(tr, k::NOTIFY_GRADE_BODY_SINGLE, &[("grade", &grade.label)])
        } else {
            i18n::t(tr, k::NOTIFY_GRADE_HIDDEN)
        };
        return (title, body);
    }
    let title = i18n::count(tr, p::NOTIFY_GRADE_TITLE_MANY, grades.len() as u64, &[]);
    let body = grades
        .iter()
        .map(|grade| {
            if show && !grade.label.trim().is_empty() {
                i18n::fmt(
                    tr,
                    k::NOTIFY_GRADE_LINE,
                    &[("subject", &grade.subject), ("grade", &grade.label)],
                )
            } else {
                grade.subject.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(if show { "; " } else { ", " });
    (title, body)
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

    /// Renders and posts deadline reminders, new-grade notices and weekly previews, unless
    /// notifications are paused. `show_grades` decides whether a grade is spelled out.
    pub fn alerts(&mut self, tr: &I18n, alerts: &[Alert], paused: bool, show_grades: bool) {
        if paused {
            tracing::info!(count = alerts.len(), "alerts suppressed by user preference");
            return;
        }
        for alert in alerts {
            let (title, body) = render_alert(tr, alert, show_grades);
            let posted = self.sink.post(&alert.id(), &title, &body);
            tracing::info!(posted, "alert dispatched");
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

    fn locale(id: &str) -> I18n {
        let tr = i18n::translator();
        tr.set_locale(tr.find_locale(id).expect("catalog locale"));
        tr
    }

    fn deadline(kind: DeadlineKind, title: &str, due: jiff::civil::DateTime) -> DeadlineItem {
        DeadlineItem {
            kind,
            class_name: "Matematik A".to_owned(),
            title: title.to_owned(),
            due,
            day: DayRelation::Tomorrow,
        }
    }

    fn deadlines(items: Vec<DeadlineItem>) -> Alert {
        Alert::Deadlines {
            at: datetime(2026, 12, 10, 18, 0, 0, 0),
            stage: studica_core::DeadlineStage::Evening,
            items,
        }
    }

    fn grades(list: &[(&str, &str)]) -> Alert {
        Alert::NewGrades {
            at: datetime(2026, 12, 10, 18, 0, 0, 0),
            grades: list
                .iter()
                .map(|(subject, label)| studica_core::NewGrade {
                    subject: (*subject).to_owned(),
                    label: (*label).to_owned(),
                    kind: studica_core::GradeKind::Exam,
                })
                .collect(),
        }
    }

    fn weekly(changes: usize, cancelled: usize, deadlines: usize, exams: usize) -> Alert {
        Alert::Weekly {
            at: datetime(2026, 12, 13, 19, 0, 0, 0),
            preview: studica_core::WeeklyPreview {
                week_start: jiff::civil::date(2026, 12, 14),
                changes,
                cancelled,
                deadlines,
                exams,
            },
        }
    }

    #[test]
    fn deadline_toasts_name_the_item_and_never_the_homework_text() {
        let due = datetime(2026, 12, 11, 8, 0, 0, 0);
        let one = deadlines(vec![deadline(DeadlineKind::Assignment, "Opgave 2", due)]);
        assert_eq!(
            render_alert(&en(), &one, false),
            (
                "Deadline: Opgave 2 (Matematik A)".to_owned(),
                "Due tomorrow at 08:00".to_owned()
            )
        );
        assert_eq!(
            render_alert(&da(), &one, false),
            (
                "Frist: Opgave 2 (Matematik A)".to_owned(),
                "Afleveres i morgen kl. 08:00".to_owned()
            )
        );
        let many = deadlines(vec![
            deadline(DeadlineKind::Homework, "", due),
            deadline(DeadlineKind::Assignment, "Opgave 2", due),
        ]);
        assert_eq!(
            render_alert(&en(), &many, false),
            (
                "2 deadlines coming up".to_owned(),
                "Homework in Matematik A: tomorrow 08:00; Opgave 2 (Matematik A): tomorrow 08:00"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_long_deadline_list_is_cut_to_four_lines_and_a_count() {
        let due = datetime(2026, 12, 11, 8, 0, 0, 0);
        let items = (0..6)
            .map(|_| deadline(DeadlineKind::Homework, "", due))
            .collect();
        let (title, body) = render_alert(&en(), &deadlines(items), false);
        assert_eq!(title, "6 deadlines coming up");
        assert_eq!(body.matches("Homework in").count(), 4);
        assert!(body.ends_with("+2 more"), "{body}");
    }

    #[test]
    fn new_grade_toasts_hide_the_grade_unless_allowed() {
        let one = grades(&[("Matematik", "10")]);
        assert_eq!(
            render_alert(&en(), &one, false),
            (
                "New grade in Matematik".to_owned(),
                "Open Lectica to see it.".to_owned()
            )
        );
        assert_eq!(
            render_alert(&en(), &one, true),
            ("New grade in Matematik".to_owned(), "Grade: 10".to_owned())
        );
        assert_eq!(
            render_alert(&da(), &one, false).0,
            "Ny karakter i Matematik"
        );
        let two = grades(&[("Dansk", "7"), ("Matematik", "10")]);
        assert_eq!(
            render_alert(&en(), &two, false),
            ("2 new grades".to_owned(), "Dansk, Matematik".to_owned())
        );
        assert_eq!(
            render_alert(&en(), &two, true),
            (
                "2 new grades".to_owned(),
                "Dansk: 7; Matematik: 10".to_owned()
            )
        );
        // The hidden form never carries the value, in any language.
        for id in [
            "en", "da", "ar", "uk", "tr", "pl", "so", "ur", "fa", "kl", "fo",
        ] {
            let (title, body) = render_alert(&locale(id), &one, false);
            assert!(
                !title.contains("10") && !body.contains("10"),
                "{id}: {body}"
            );
        }
    }

    #[test]
    fn the_weekly_preview_lists_only_the_nonzero_counts() {
        assert_eq!(
            render_alert(&en(), &weekly(3, 1, 2, 1), false),
            (
                "The week ahead".to_owned(),
                "3 schedule changes, 1 lesson cancelled, 2 deadlines, 1 exam".to_owned()
            )
        );
        assert_eq!(
            render_alert(&da(), &weekly(0, 0, 1, 0), false),
            ("Ugen der kommer".to_owned(), "1 frist".to_owned())
        );
    }

    #[test]
    fn extra_alerts_render_in_every_language_with_plural_forms() {
        let due = datetime(2026, 12, 11, 8, 0, 0, 0);
        for id in [
            "en", "da", "ar", "uk", "tr", "pl", "so", "ur", "fa", "kl", "fo",
        ] {
            let tr = locale(id);
            for n in [1_usize, 2, 3, 5, 11, 21] {
                let list = deadlines(
                    (0..n)
                        .map(|_| deadline(DeadlineKind::Homework, "", due))
                        .collect(),
                );
                let (title, body) = render_alert(&tr, &list, false);
                assert!(!title.is_empty() && !body.is_empty(), "{id} {n}");
                assert!(!title.contains("{{") && !body.contains("{{"), "{id} {n}");
            }
            let (title, body) = render_alert(&tr, &weekly(2, 2, 5, 1), false);
            assert!(!title.is_empty() && !body.contains("{{"), "{id}");
        }
    }

    #[test]
    fn alert_toasts_respect_pause_and_use_distinct_ids() {
        let mut dispatcher = NotificationDispatcher::new(MemorySink::default());
        let list = [weekly(1, 0, 0, 0), grades(&[("Dansk", "7")])];
        dispatcher.alerts(&en(), &list, true, false);
        assert!(dispatcher.sink.0.is_empty());
        dispatcher.alerts(&en(), &list, false, false);
        assert_eq!(dispatcher.sink.0.len(), 2);
        assert_ne!(dispatcher.sink.0[0].0, dispatcher.sink.0[1].0);
    }
}
