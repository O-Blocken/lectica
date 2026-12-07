//! Application state and the messages that mutate it. Views read `App`; handlers call its
//! methods. Nothing here touches Rune's element tree, so navigation and keyboard rules are unit
//! tested directly.

use crate::demo;
use crate::timeline;
use jiff::civil::{Date, DateTime};
use rune::{Key, KeyEvent, Mods, TextEdit, Tx};
use std::time::Duration;
use studica_core::model::{Lesson, LessonId, Priority, ScheduleEvent, ScheduleSnapshot};

/// Top-level screen: the app shell, or the sign-in flow that replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Main,
    Login,
}

/// Primary views in the sidebar. Shortcut numbers are fixed by DESIGN §6 (1 and 5 are reserved
/// for the v1.1 Space and Absence views).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Schedule,
    Assignments,
    Changes,
}

impl View {
    pub const ALL: [View; 3] = [View::Schedule, View::Assignments, View::Changes];

    pub fn title(self) -> &'static str {
        match self {
            View::Schedule => "Schedule",
            View::Assignments => "Assignments",
            View::Changes => "Changes",
        }
    }

    pub fn shortcut(self) -> char {
        match self {
            View::Schedule => '2',
            View::Assignments => '3',
            View::Changes => '4',
        }
    }

    pub fn from_shortcut(c: char) -> Option<View> {
        View::ALL.into_iter().find(|v| v.shortcut() == c)
    }

    pub fn key(self) -> &'static str {
        match self {
            View::Schedule => "nav/schedule",
            View::Assignments => "nav/assignments",
            View::Changes => "nav/changes",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Week,
    Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    Active,
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginStep {
    Username,
    Qr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginError {
    /// `security-check.stil.dk` challenged the request (VPN/proxy/bot heuristics).
    BotCheck,
}

pub struct Login {
    pub step: LoginStep,
    pub username: TextEdit,
    pub error: Option<LoginError>,
    /// Dark = `true`; the QR frame `mitid-auth` will stream, row by row.
    pub qr: Vec<Vec<bool>>,
}

/// One detected change with the moment the poller noticed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeEntry {
    pub detected_at: DateTime,
    pub event: ScheduleEvent,
}

/// Where "now" comes from: a fixed demo instant (snapshots, tests) or the system clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    Fixed,
    System,
}

pub struct App {
    pub screen: Screen,
    pub view: View,
    pub mode: Mode,
    /// Any date inside the shown week (week mode) or the shown day (day mode).
    pub anchor: Date,
    pub clock: Clock,
    pub now: DateTime,
    pub snapshot: ScheduleSnapshot,
    /// Newest first.
    pub changes: Vec<ChangeEntry>,
    pub selected: Option<LessonId>,
    pub last_sync: Option<DateTime>,
    pub session: Session,
    pub login: Login,
}

impl Default for App {
    fn default() -> Self {
        App::fixed_demo()
    }
}

impl App {
    /// Deterministic demo state: fixed "now", fixed week. Used by every headless scene.
    pub fn fixed_demo() -> App {
        App::from_demo(Clock::Fixed, demo::fixed_now())
    }

    /// Demo data re-based onto the current week, with "now" following the system clock.
    pub fn live_demo() -> App {
        App::from_demo(Clock::System, system_now())
    }

    fn from_demo(clock: Clock, now: DateTime) -> App {
        let anchor = timeline::school_day(now.date());
        let monday = timeline::week_start(anchor);
        let data = demo::build(monday, now);
        App {
            screen: Screen::Main,
            view: View::Schedule,
            mode: Mode::Week,
            anchor,
            clock,
            now,
            snapshot: data.snapshot,
            changes: data.changes,
            selected: None,
            last_sync: timeline::add_minutes(now, -8),
            session: Session::Active,
            login: Login {
                step: LoginStep::Username,
                username: TextEdit::new(""),
                error: None,
                qr: demo::fake_qr(),
            },
        }
    }

    // --- Navigation -------------------------------------------------------------------

    pub fn set_view(&mut self, view: View) {
        self.view = view;
        self.selected = None;
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            if mode == Mode::Day {
                self.anchor = timeline::school_day(self.anchor);
            }
        }
    }

    /// Previous (`-1`) or next (`1`) week or day, following the Week | Day toggle.
    pub fn step(&mut self, dir: i32) {
        self.anchor = match self.mode {
            Mode::Week => timeline::add_days(self.anchor, 7 * dir.signum()),
            Mode::Day => timeline::step_school_day(self.anchor, dir),
        };
    }

    pub fn go_today(&mut self) {
        self.anchor = timeline::school_day(self.now.date());
    }

    pub fn is_on_today(&self) -> bool {
        match self.mode {
            Mode::Week => {
                timeline::week_start(self.anchor)
                    == timeline::week_start(timeline::school_day(self.now.date()))
            }
            Mode::Day => self.anchor == timeline::school_day(self.now.date()),
        }
    }

    // --- Selection (detail slide-over) -------------------------------------------------

    pub fn select(&mut self, id: LessonId) {
        self.selected = Some(id);
    }

    /// Closes the slide-over; `true` when one was open.
    pub fn close_detail(&mut self) -> bool {
        self.selected.take().is_some()
    }

    pub fn selected_lesson(&self) -> Option<&Lesson> {
        let id = self.selected.as_ref()?;
        self.snapshot
            .lessons
            .iter()
            .find(|l| &l.id == id)
            .or_else(|| {
                self.changes
                    .iter()
                    .map(|c| c.event.lesson())
                    .find(|l| &l.id == id)
            })
    }

    /// Change history of one lesson, newest first.
    pub fn history(&self, id: &LessonId) -> Vec<&ChangeEntry> {
        self.changes
            .iter()
            .filter(|c| &c.event.lesson().id == id)
            .collect()
    }

    /// Events for [`timeline::Marks`] (clones are cheap enough at demo scale; the real cache
    /// will hand out a borrowed slice).
    pub fn events(&self) -> Vec<ScheduleEvent> {
        self.changes.iter().map(|c| c.event.clone()).collect()
    }

    pub fn high_priority_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| c.event.priority() == Priority::High)
            .count()
    }

    // --- Sync (stubbed) -----------------------------------------------------------------

    /// Stand-in for "force a background sync": stamps the last-synced time with `now`.
    pub fn request_sync(&mut self) {
        self.last_sync = Some(self.now);
    }

    // --- Login ---------------------------------------------------------------------------

    pub fn login_continue(&mut self) {
        self.login.error = None;
        self.login.step = LoginStep::Qr;
    }

    pub fn login_back(&mut self) {
        self.login.step = LoginStep::Username;
    }

    pub fn login_dismiss_error(&mut self) {
        self.login.error = None;
    }

    pub fn open_login(&mut self) {
        self.screen = Screen::Login;
        self.selected = None;
    }

    // --- Keyboard (DESIGN §8) ---------------------------------------------------------------

    /// Window-level shortcuts: `2`/`3`/`4` views, `←`/`→` previous/next week or day, `T` today,
    /// `R` sync, `Esc` close the slide-over. Returns whether the key was consumed. Rune only
    /// offers keys here that no focused control (a text field, say) took first.
    pub fn handle_key(&mut self, ev: &KeyEvent) -> bool {
        if self.screen != Screen::Main {
            return false;
        }
        let plain = ev.mods == Mods::default()
            || ev.mods
                == Mods {
                    shift: true,
                    ..Mods::default()
                };
        match &ev.key {
            Key::Escape => self.close_detail(),
            Key::Left | Key::Right if ev.mods == Mods::default() => {
                if self.view != View::Schedule || self.selected.is_some() {
                    return false;
                }
                self.step(if ev.key == Key::Left { -1 } else { 1 });
                true
            }
            Key::Text(text) if plain => {
                let mut chars = text.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return false;
                };
                match c.to_ascii_lowercase() {
                    c if View::from_shortcut(c).is_some() => {
                        if let Some(view) = View::from_shortcut(c) {
                            self.set_view(view);
                        }
                        true
                    }
                    't' => {
                        self.go_today();
                        true
                    }
                    'r' => {
                        self.request_sync();
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Re-reads the system clock when it follows it. `true` when the minute changed.
    pub fn tick(&mut self) -> bool {
        if self.clock != Clock::System {
            return false;
        }
        let now = system_now();
        let changed = (now.date(), now.hour(), now.minute())
            != (self.now.date(), self.now.hour(), self.now.minute());
        if changed {
            self.now = now;
        }
        changed
    }
}

/// `AppSpec::on_key`: window-level shortcuts for keys no focused control consumed.
pub fn on_key(app: &mut App, ev: &KeyEvent, _: &mut Tx) -> bool {
    app.handle_key(ev)
}

/// `AppSpec::poll`: follows the system clock once a minute (only when the app runs on it).
/// A resting window does nothing between wakes, and the view only rebuilds when the minute
/// actually changed.
pub fn poll(app: &mut App, _t: f64, tx: &mut Tx) -> bool {
    let changed = app.tick();
    if app.clock == Clock::System {
        let secs = 60 - u64::from(system_now().second().unsigned_abs());
        tx.wake_after(Duration::from_secs(secs.clamp(1, 60)));
    }
    changed
}

pub fn system_now() -> DateTime {
    jiff::ZonedDateTime::now().datetime()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn key(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            mods: Mods::default(),
        }
    }

    fn text(s: &str) -> KeyEvent {
        key(Key::Text(s.to_owned()))
    }

    #[test]
    fn number_keys_switch_views_and_reserved_numbers_do_nothing() {
        let mut app = App::fixed_demo();
        assert!(app.handle_key(&text("4")));
        assert_eq!(app.view, View::Changes);
        assert!(app.handle_key(&text("3")));
        assert_eq!(app.view, View::Assignments);
        assert!(app.handle_key(&text("2")));
        assert_eq!(app.view, View::Schedule);
        assert!(!app.handle_key(&text("1")));
        assert!(!app.handle_key(&text("5")));
        assert_eq!(app.view, View::Schedule);
    }

    #[test]
    fn arrows_step_weeks_or_days_and_t_returns_to_today() {
        let mut app = App::fixed_demo();
        assert_eq!(timeline::iso_week(app.anchor), 50);
        assert!(app.handle_key(&key(Key::Right)));
        assert_eq!(timeline::iso_week(app.anchor), 51);
        assert!(app.handle_key(&key(Key::Left)));
        assert!(app.handle_key(&key(Key::Left)));
        assert_eq!(timeline::iso_week(app.anchor), 49);
        assert!(!app.is_on_today());
        assert!(app.handle_key(&text("t")));
        assert!(app.is_on_today());
        assert_eq!(app.anchor, date(2026, 12, 9));

        app.set_mode(Mode::Day);
        app.anchor = date(2026, 12, 11);
        app.step(1);
        assert_eq!(app.anchor, date(2026, 12, 14), "Friday steps to Monday");
        app.step(-1);
        assert_eq!(app.anchor, date(2026, 12, 11));
    }

    #[test]
    fn arrows_only_navigate_the_schedule() {
        let mut app = App::fixed_demo();
        app.set_view(View::Changes);
        let before = app.anchor;
        assert!(!app.handle_key(&key(Key::Right)));
        assert_eq!(app.anchor, before);
    }

    #[test]
    fn escape_closes_the_detail_panel_only_when_open() {
        let mut app = App::fixed_demo();
        assert!(!app.handle_key(&key(Key::Escape)));
        app.select(demo::lesson_id(2, 2));
        assert!(app.selected_lesson().is_some());
        assert!(app.handle_key(&key(Key::Escape)));
        assert!(app.selected.is_none());
    }

    #[test]
    fn r_stubs_a_sync_and_modified_keys_pass_through() {
        let mut app = App::fixed_demo();
        app.last_sync = None;
        assert!(app.handle_key(&text("r")));
        assert_eq!(app.last_sync, Some(app.now));
        let ctrl_r = KeyEvent {
            key: Key::Text("r".to_owned()),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        };
        assert!(!app.handle_key(&ctrl_r));
    }

    #[test]
    fn login_screen_ignores_global_shortcuts() {
        let mut app = App::fixed_demo();
        app.open_login();
        assert!(!app.handle_key(&text("4")));
        assert_eq!(app.view, View::Schedule);
    }

    #[test]
    fn history_lists_every_event_of_one_lesson() {
        let app = App::fixed_demo();
        let history = app.history(&demo::lesson_id(2, 2));
        assert_eq!(history.len(), 2);
        assert!(history[0].detected_at >= history[1].detected_at);
        assert_eq!(app.high_priority_count(), 4);
    }
}
