//! Native toast delivery and the small amount of de-duplication Lectica adds on top of the core.

use studica_core::Notification as CoreNotification;

/// One Windows / macOS / Linux toast identity chosen by Lectica itself.
pub fn register() -> Result<(), String> {
    rune_notify::register(&rune_notify::Identity::new(crate::APP_ID, "Lectica"))
}

pub trait ToastSink {
    fn post(&mut self, id: &str, title: &str, body: &str) -> bool;
}

#[derive(Default)]
pub struct RuneToastSink;

impl ToastSink for RuneToastSink {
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

    pub fn schedule(&mut self, notifications: &[CoreNotification], paused: bool) {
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
            let posted = self.sink.post(&id, &notification.title, &notification.body);
            tracing::info!(posted, "schedule notification dispatched");
        }
    }

    pub fn session_expired(&mut self) {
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
            "Session expired",
            "Sign in again to resume schedule updates.",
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
    use studica_core::{Lesson, LessonId, Priority, ScheduleEvent, TimeRange};

    #[derive(Default)]
    struct MemorySink(Vec<(String, String, String)>);

    impl ToastSink for MemorySink {
        fn post(&mut self, id: &str, title: &str, body: &str) -> bool {
            self.0
                .push((id.to_owned(), title.to_owned(), body.to_owned()));
            true
        }
    }

    fn notification() -> CoreNotification {
        let lesson = Lesson {
            id: LessonId("lesson".to_owned()),
            subject: "Matematik A".to_owned(),
            time: TimeRange::new(
                datetime(2026, 12, 9, 12, 10, 0, 0),
                datetime(2026, 12, 9, 13, 40, 0, 0),
            ),
            rooms: vec!["214".to_owned()],
            teachers: Vec::new(),
            status: studica_core::LessonStatus::Cancelled,
            note: None,
            has_homework: false,
        };
        CoreNotification {
            title: "Matematik A — Cancelled".to_owned(),
            body: "Today 12:10–13:40".to_owned(),
            priority: Priority::High,
            events: vec![ScheduleEvent::LessonCancelled { lesson }],
        }
    }

    #[test]
    fn schedule_toasts_respect_pause() {
        let mut dispatcher = NotificationDispatcher::new(MemorySink::default());
        dispatcher.schedule(&[notification()], true);
        assert!(dispatcher.sink.0.is_empty());
        dispatcher.schedule(&[notification()], false);
        assert_eq!(dispatcher.sink.0.len(), 1);
        assert_eq!(dispatcher.sink.0[0].1, "Matematik A — Cancelled");
    }

    #[test]
    fn expired_session_posts_once_until_restored_even_while_schedule_is_paused() {
        let mut dispatcher = NotificationDispatcher::new(MemorySink::default());
        dispatcher.session_expired();
        dispatcher.session_expired();
        assert_eq!(dispatcher.sink.0.len(), 1);
        assert_eq!(dispatcher.sink.0[0].0, "session-expired");
        dispatcher.session_restored();
        dispatcher.session_expired();
        assert_eq!(dispatcher.sink.0.len(), 2);
    }
}
