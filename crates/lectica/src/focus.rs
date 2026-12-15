//! Whether Lectica's window is in front, for work that must not run behind another app.
//!
//! On Android the MitID app opens on top of Lectica, and Android restricts the network of an app
//! that is not in front: a request made then can fail or stall. The MitID approval itself is
//! collected by a poll that keeps working, but the requests that finish the sign-in after it are
//! held until Lectica is back in front ([`wait_until_in_front`]).
//!
//! On Android `LecticaActivity`'s resume and pause set the state (`android::set_in_front`); on the
//! desktop Rune's focus callback ([`crate::lock::on_focus`]) does. It starts as in front.

use std::sync::LazyLock;
use tokio::sync::watch;

static APP: LazyLock<Focus> = LazyLock::new(Focus::new);

/// Records whether the window is in front; a no-op when nothing changed.
pub fn set_in_front(in_front: bool) {
    if APP.set(in_front) {
        tracing::info!(in_front, "window focus changed");
    }
}

/// Whether the window is in front now.
#[cfg_attr(not(target_os = "android"), allow(dead_code))] // only the Android login waits
pub fn in_front() -> bool {
    APP.in_front()
}

/// Returns once the window is in front (at once when it already is).
#[cfg_attr(not(target_os = "android"), allow(dead_code))] // only the Android login waits
pub async fn wait_until_in_front() {
    APP.wait_until_in_front().await;
}

/// One in-front flag that waiters can watch.
struct Focus(watch::Sender<bool>);

impl Focus {
    fn new() -> Self {
        Self(watch::Sender::new(true))
    }

    /// Whether anything changed.
    fn set(&self, in_front: bool) -> bool {
        self.0.send_if_modified(|current| {
            let changed = *current != in_front;
            *current = in_front;
            changed
        })
    }

    fn in_front(&self) -> bool {
        *self.0.borrow()
    }

    async fn wait_until_in_front(&self) {
        let mut receiver = self.0.subscribe();
        // `self` owns the sender, so it outlives the wait and `wait_for` cannot fail.
        let _ = receiver.wait_for(|in_front| *in_front).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn waiting_ends_when_the_window_comes_back_in_front() {
        let focus = Arc::new(Focus::new());
        assert!(focus.in_front(), "starts in front");
        focus.set(false);
        assert!(!focus.in_front());
        let waiter = tokio::spawn({
            let focus = Arc::clone(&focus);
            async move { focus.wait_until_in_front().await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished(), "still behind another app");
        focus.set(true);
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("woken")
            .expect("joined");
        // Already in front: no wait at all.
        tokio::time::timeout(Duration::from_millis(50), focus.wait_until_in_front())
            .await
            .expect("immediate");
    }
}
