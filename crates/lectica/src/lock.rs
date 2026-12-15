//! The biometric app lock: asks for the fingerprint, face or device screen lock before a saved
//! session is shown (Settings → Security). Only Android has a prompt today ([`SUPPORTED`]);
//! elsewhere the setting is hidden and the app never locks.
//!
//! The lock guards the UI, not the stored session: the background sync keeps working while the
//! app is locked. It engages at start-up when a session is active, and again when the app comes
//! back after [`RELOCK_AFTER`] in the background. The lock screen always offers Sign out, so a
//! phone whose screen lock was removed cannot strand anyone: signing in again needs MitID.

use crate::app::{App, Session};
use crate::i18n::{self, k};
use rune::Tx;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Whether this platform can show the unlock prompt.
pub const SUPPORTED: bool = cfg!(target_os = "android");

/// How long the app may sit in the background before it asks again.
pub const RELOCK_AFTER: Duration = Duration::from_secs(60);

/// How often `poll` looks for the prompt's answer while one is open.
const PROMPT_POLL: Duration = Duration::from_millis(250);

/// How one prompt ended. (Only Android's prompt reports every variant.)
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Unlocked,
    /// The person dismissed the prompt; they can try again.
    Cancelled,
    /// No fingerprint, face or screen lock is set up, or the sensor is locked out.
    Unavailable,
    /// The prompt failed for another reason.
    Failed,
}

/// What a failed prompt tells the person, on the lock screen or under the Settings toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Unavailable,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    /// Open the locked app.
    Unlock,
    /// Confirm the person can unlock before the setting is turned on.
    Enable,
}

#[derive(Default)]
pub struct Lock {
    pub locked: bool,
    /// Shown on the lock screen after a failed unlock.
    pub notice: Option<Notice>,
    /// Shown under the Settings toggle after a failed attempt to turn the lock on.
    pub settings_notice: Option<Notice>,
    prompt: Option<(Purpose, mpsc::Receiver<Outcome>)>,
    /// Open the prompt on the next `poll` (at start-up and when re-locking).
    auto_prompt: bool,
    away_since: Option<Instant>,
}

impl App {
    fn lock_applies(&self) -> bool {
        SUPPORTED && self.settings.biometric_lock && self.session == Session::Active
    }

    /// Locks a restored session at start-up; the prompt opens on the first `poll`.
    pub(crate) fn lock_on_start(&mut self) {
        if self.lock_applies() {
            self.lock.locked = true;
            self.lock.auto_prompt = true;
        }
    }

    /// The lock screen's Unlock button.
    pub fn request_unlock(&mut self) {
        self.start_prompt(Purpose::Unlock);
    }

    /// Settings → Security. Turning the lock on first proves the person can unlock; turning it
    /// off needs no prompt (whoever can see Settings has already unlocked).
    pub fn toggle_biometric_lock(&mut self) {
        self.lock.settings_notice = None;
        if self.settings.biometric_lock {
            self.settings.biometric_lock = false;
        } else {
            self.start_prompt(Purpose::Enable);
        }
    }

    /// The lock screen's Sign out: drops the saved session, so the next sign-in needs MitID.
    pub fn sign_out_from_lock(&mut self) {
        self.lock.locked = false;
        self.lock.notice = None;
        self.sign_out();
    }

    fn start_prompt(&mut self, purpose: Purpose) {
        if self.lock.prompt.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        self.lock.prompt = Some((purpose, receiver));
        let tr = self.tr();
        show_prompt(
            &i18n::t(tr, k::LOCK_PROMPT_TITLE),
            &i18n::t(tr, k::LOCK_PROMPT_SUBTITLE),
            sender,
        );
    }

    /// From `poll`: opens a pending automatic prompt and applies a finished one. Returns whether
    /// the view changed.
    pub(crate) fn lock_tick(&mut self, tx: &mut Tx) -> bool {
        if self.lock.locked && !self.lock_applies() {
            // Signed out or expired meanwhile: the login screen replaces the lock screen.
            self.lock.locked = false;
            self.lock.auto_prompt = false;
            return true;
        }
        if self.lock.auto_prompt && self.lock.locked && self.lock.prompt.is_none() {
            self.lock.auto_prompt = false;
            self.start_prompt(Purpose::Unlock);
        }
        let Some((purpose, receiver)) = &self.lock.prompt else {
            return false;
        };
        let outcome = match receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => {
                tx.wake_after(PROMPT_POLL);
                return false;
            }
            Err(mpsc::TryRecvError::Disconnected) => Outcome::Failed,
        };
        let purpose = *purpose;
        self.lock.prompt = None;
        self.apply_outcome(purpose, outcome);
        true
    }

    fn apply_outcome(&mut self, purpose: Purpose, outcome: Outcome) {
        let notice = match outcome {
            Outcome::Unlocked | Outcome::Cancelled => None,
            Outcome::Unavailable => Some(Notice::Unavailable),
            Outcome::Failed => Some(Notice::Failed),
        };
        match purpose {
            Purpose::Unlock => {
                if outcome == Outcome::Unlocked {
                    self.lock.locked = false;
                }
                self.lock.notice = notice;
            }
            Purpose::Enable => {
                if outcome == Outcome::Unlocked {
                    self.settings.biometric_lock = true;
                }
                self.lock.settings_notice = notice;
            }
        }
    }

    /// `rune::App::on_focus`: Android reports the activity pausing and resuming here.
    pub(crate) fn lock_focus(&mut self, focused: bool, tx: &mut Tx) {
        if self.lock.prompt.is_some() {
            // The system prompt itself takes focus; that is not the app going away.
            return;
        }
        if !focused {
            self.lock.away_since = Some(Instant::now());
            return;
        }
        let away = self.lock.away_since.take();
        if !self.lock.locked
            && self.lock_applies()
            && away.is_some_and(|since| since.elapsed() >= RELOCK_AFTER)
        {
            self.lock.locked = true;
            self.lock.notice = None;
            self.lock.auto_prompt = true;
            tx.wake_after(Duration::ZERO);
        }
    }
}

/// `rune::App::on_focus` hook.
pub fn on_focus(app: &mut App, focused: bool, tx: &mut Tx) {
    // Android reports the activity's resume and pause instead (`android::set_in_front`): Rune's
    // focus there follows the page's surface, not whether another app covers it.
    #[cfg(not(target_os = "android"))]
    crate::focus::set_in_front(focused);
    app.lock_focus(focused, tx);
}

#[cfg(target_os = "android")]
fn show_prompt(title: &str, subtitle: &str, sender: mpsc::Sender<Outcome>) {
    crate::android::biometric::authenticate(title, subtitle, move |outcome| {
        let _ = sender.send(outcome);
    });
}

#[cfg(not(target_os = "android"))]
fn show_prompt(_: &str, _: &str, sender: mpsc::Sender<Outcome>) {
    let _ = sender.send(Outcome::Unavailable);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked_app() -> App {
        let mut app = App::fixed_demo();
        app.settings.biometric_lock = true;
        app.lock.locked = true;
        app
    }

    #[test]
    fn an_unlock_opens_the_app_and_a_failure_keeps_it_locked() {
        let mut app = locked_app();
        app.apply_outcome(Purpose::Unlock, Outcome::Failed);
        assert!(app.lock.locked);
        assert_eq!(app.lock.notice, Some(Notice::Failed));
        app.apply_outcome(Purpose::Unlock, Outcome::Cancelled);
        assert!(app.lock.locked);
        assert_eq!(app.lock.notice, None);
        app.apply_outcome(Purpose::Unlock, Outcome::Unlocked);
        assert!(!app.lock.locked);
    }

    #[test]
    fn the_setting_turns_on_only_after_a_successful_prompt() {
        let mut app = App::fixed_demo();
        app.apply_outcome(Purpose::Enable, Outcome::Unavailable);
        assert!(!app.settings.biometric_lock);
        assert_eq!(app.lock.settings_notice, Some(Notice::Unavailable));
        app.apply_outcome(Purpose::Enable, Outcome::Unlocked);
        assert!(app.settings.biometric_lock);
        assert_eq!(app.lock.settings_notice, None);
        app.toggle_biometric_lock();
        assert!(!app.settings.biometric_lock);
    }

    #[test]
    fn signing_out_from_the_lock_screen_unlocks_into_the_login() {
        let mut app = locked_app();
        app.sign_out_from_lock();
        assert!(!app.lock.locked);
        assert_eq!(app.session, Session::SignedOut);
    }
}
