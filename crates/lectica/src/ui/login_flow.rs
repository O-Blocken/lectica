//! Sign-in state machine behind the login view (DESIGN §6.1).
//!
//! The UI mirrors `mitid-auth`'s caller-driven flow: `MitIdClient::begin` yields an
//! [`AppChallenge`] (open the app, a code to type, two alternating QR frames, or "approve in the
//! app"), `poll` yields a [`PollOutcome`], and failures are [`MitIdError`]s. [`Login::apply_poll`]
//! and [`Login::apply_error`] take exactly those types, so wiring the real client in later only
//! replaces the scripted driver below; the view and these transitions stay.
//!
//! Until then a scripted fake flow steps through the states (on Continue, then on timers, or
//! pinned by the demo controls). It never performs a request and uses a made-up channel binding.

use crate::app::{App, Screen, Session, View};
use crate::backend::BackendCommand;
use crate::real::SchoolChoice;
use crate::ui::login::strings;
use mitid_auth::flow::CodeAppChallenge;
use mitid_auth::qr::QrFrames;
use mitid_auth::{AppChallenge, AppSwitchLink, MitIdError, PollOutcome};
use rune::{Live, TextEdit, Tx, WakeKey};
use std::time::Duration;

/// Not a real MitID value: only its shape (ASCII, long enough for a version-5 QR code per half).
const FAKE_CHANNEL_BINDING: &str =
    "demo-binding-0f3a9c71d2b84e56a1c07f93e8d25b64-not-a-real-mitid-channel-value-7e1d4a9b02c5";
/// A made-up code for the code-app variant; real codes are server data of unknown length.
const FAKE_CODE: &str = "4821 7396";

const QR_WAKE: WakeKey = WakeKey::new(0x51);
const SCRIPT_WAKE: WakeKey = WakeKey::new(0x52);

/// Scripted pacing of the unpinned demo flow.
const OPEN_APP_SECS: f64 = 2.5;
const QR_SECS: f64 = 8.0;
const APPROVING_SECS: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginStep {
    /// Asking for the MitID username.
    Username,
    /// Running the broker chain before the first challenge, or exchanging the approved code.
    SigningIn,
    /// Waiting on the MitID app; `Login::challenge` says what to show.
    Challenge,
    /// The access token offers more than one school.
    School,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeKind {
    OpenApp,
    Code,
    Qr,
    AwaitingApproval,
}

/// Why sign-in stopped. Each variant is an inline banner with a retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginError {
    /// `security-check.stil.dk` challenged the request (VPN/proxy/bot heuristics).
    BotCheck,
    /// The user declined in the MitID app.
    Rejected,
    /// The approval window ran out.
    Expired,
    /// MitID or the network could not be reached, or answered unexpectedly.
    Network,
    /// MitID does not know that username.
    UnknownUser,
    /// Another MitID sign-in is already open in the app.
    ParallelSessions,
    /// The account has no MitID app authenticator.
    NoApp,
    /// MitID or KMD did not answer in time.
    Timeout,
    /// MitID refused a request (an HTTP error from the protocol, not the network).
    Protocol,
    /// The sign-in could not be verified (OAuth state mismatch or a rejected code exchange).
    Verification,
    /// Sign-in succeeded but the session could not be saved in the OS credential store.
    SessionSave,
    /// Signed in, but Studica could not load the account (schools, permissions, profile).
    Studica,
}

impl From<&MitIdError> for LoginError {
    fn from(error: &MitIdError) -> Self {
        match error {
            MitIdError::BotChallenge => LoginError::BotCheck,
            MitIdError::IdentityNotFound => LoginError::UnknownUser,
            MitIdError::ParallelSessions => LoginError::ParallelSessions,
            MitIdError::AppAuthenticatorUnavailable => LoginError::NoApp,
            MitIdError::AuthenticationRejected { .. } | MitIdError::UserCancelled { .. } => {
                LoginError::Rejected
            }
            MitIdError::AuthenticationExpired { .. } => LoginError::Expired,
            _ => LoginError::Network,
        }
    }
}

impl LoginError {
    /// What happened, in a few words (text lives in `login::strings`).
    pub fn title(self) -> &'static str {
        match self {
            LoginError::BotCheck => strings::BOT_CHECK_TITLE,
            LoginError::Rejected => strings::REJECTED_TITLE,
            LoginError::Expired => strings::EXPIRED_TITLE,
            LoginError::Network => strings::NETWORK_TITLE,
            LoginError::UnknownUser => strings::UNKNOWN_USER_TITLE,
            LoginError::ParallelSessions => strings::PARALLEL_TITLE,
            LoginError::NoApp => strings::NO_APP_TITLE,
            LoginError::Timeout => strings::TIMEOUT_TITLE,
            LoginError::Protocol => strings::PROTOCOL_TITLE,
            LoginError::Verification => strings::VERIFICATION_TITLE,
            LoginError::SessionSave => strings::SESSION_SAVE_TITLE,
            LoginError::Studica => strings::STUDICA_TITLE,
        }
    }

    /// What to do next.
    pub fn body(self) -> String {
        match self {
            LoginError::BotCheck => strings::bot_check_body(),
            LoginError::Rejected => strings::REJECTED_BODY.to_owned(),
            LoginError::Expired => strings::EXPIRED_BODY.to_owned(),
            LoginError::Network => strings::NETWORK_BODY.to_owned(),
            LoginError::UnknownUser => strings::UNKNOWN_USER_BODY.to_owned(),
            LoginError::ParallelSessions => strings::PARALLEL_BODY.to_owned(),
            LoginError::NoApp => strings::no_app_body(),
            LoginError::Timeout => strings::TIMEOUT_BODY.to_owned(),
            LoginError::Protocol => strings::protocol_body(),
            LoginError::Verification => strings::VERIFICATION_BODY.to_owned(),
            LoginError::SessionSave => strings::SESSION_SAVE_BODY.to_owned(),
            LoginError::Studica => strings::STUDICA_BODY.to_owned(),
        }
    }
}

/// How much room the window gives the sign-in: a maximised window on a large display gets
/// bigger type, controls and QR code instead of a small card lost in empty space, and a short
/// window gets tighter spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SizeClass {
    /// A short window (the 900x600 minimum): tighter spacing and a smaller QR code, so the card
    /// still clears the demo band.
    Compact,
    #[default]
    Regular,
    Large,
}

impl SizeClass {
    /// From the window's size in layout points.
    pub fn of(width: f32, height: f32) -> SizeClass {
        if width >= 1400.0 && height >= 860.0 {
            SizeClass::Large
        } else if height < 680.0 {
            SizeClass::Compact
        } else {
            SizeClass::Regular
        }
    }
}

/// Which of the two QR frames is on screen, driven on the render thread: both canvases stay in
/// the tree and their opacities are [`Live`] values flipped from `poll`, so a swap never
/// rebuilds the view.
pub struct QrPlayer {
    /// Animation sequence number (`QrFrames::frame` takes it modulo 2).
    pub shown: usize,
    /// Held on `shown` (headless snapshots, tests).
    pub pinned: bool,
    /// Opacity of frame 1 (index 0) and frame 2 (index 1): exactly one is `1.0`.
    pub live: [Live<f32>; 2],
    started: Option<f64>,
}

impl QrPlayer {
    fn new() -> QrPlayer {
        let player = QrPlayer {
            shown: 0,
            pinned: false,
            live: [Live::new(1.0), Live::new(0.0)],
            started: None,
        };
        player.apply();
        player
    }

    fn apply(&self) {
        let first = self.shown.is_multiple_of(2);
        self.live[0].snap(if first { 1.0 } else { 0.0 });
        self.live[1].snap(if first { 0.0 } else { 1.0 });
    }

    fn restart(&mut self) {
        self.shown = 0;
        self.started = None;
        self.apply();
    }

    /// Shows frame `n` and holds it.
    pub fn pin(&mut self, n: usize) {
        self.shown = n;
        self.pinned = true;
        self.apply();
    }
}

/// Sequence number on screen `elapsed` seconds after the QR code appeared: the first frame holds
/// for `hold_for(0)` (2 s), every later one for `hold_for(n)` (1 s).
pub fn qr_sequence_at(frames: &QrFrames, elapsed: f64) -> usize {
    let mut n = 0;
    let mut end = frames.hold_for(0).as_secs_f64();
    while elapsed >= end && n < 100_000 {
        n += 1;
        end += frames.hold_for(n).as_secs_f64();
    }
    n
}

/// Seconds from the QR code appearing until frame `n` is replaced.
fn qr_frame_end(frames: &QrFrames, n: usize) -> f64 {
    (0..=n).map(|i| frames.hold_for(i).as_secs_f64()).sum()
}

pub struct Login {
    pub step: LoginStep,
    pub username: TextEdit,
    pub error: Option<LoginError>,
    /// `Some` exactly while `step` is [`LoginStep::Challenge`].
    pub challenge: Option<AppChallenge>,
    /// MitID's same-device link for the current app request: on Android the Open MitID app
    /// button opens it, so the MitID app skips its QR scan. Redacted in `Debug`; never logged.
    pub app_switch: Option<AppSwitchLink>,
    pub qr: QrPlayer,
    /// The scripted demo flow advances on its own; a demo control or a scene pins it.
    pub auto: bool,
    /// Show the "Demo flow" control strip (removed together with the scripted driver).
    pub demo_controls: bool,
    /// Counts QR refreshes, like the `updateCount` of the real long poll.
    update_count: u64,
    /// Clock reading when the current challenge appeared.
    entered: Option<f64>,
    /// Non-secret choices supplied by AvailableSchools.
    pub schools: Vec<SchoolChoice>,
    /// Device pixel ratio last reported to `poll`: the QR code sizes its modules to whole
    /// device pixels with it. `1.0` until the first frame.
    pub scale: f32,
    /// Window-size class reported by the view's layout callback.
    pub size: SizeClass,
    /// What the last `login_tick` moved focus for, so focus is requested once per state.
    focus_seen: Option<FocusSig>,
}

/// The parts of the login state that decide which control should hold focus.
type FocusSig = (LoginStep, Option<LoginError>, Option<ChallengeKind>);

impl Login {
    pub fn new() -> Login {
        Login {
            step: LoginStep::Username,
            username: TextEdit::new(""),
            error: None,
            challenge: None,
            app_switch: None,
            qr: QrPlayer::new(),
            auto: true,
            demo_controls: true,
            update_count: 0,
            entered: None,
            schools: Vec::new(),
            scale: 1.0,
            size: SizeClass::Regular,
            focus_seen: None,
        }
    }

    pub fn real() -> Login {
        let mut login = Login::new();
        login.auto = false;
        login.demo_controls = false;
        login
    }

    pub fn kind(&self) -> Option<ChallengeKind> {
        self.challenge.as_ref().map(|challenge| match challenge {
            AppChallenge::OpenApp => ChallengeKind::OpenApp,
            AppChallenge::CodeApp(_) => ChallengeKind::Code,
            AppChallenge::Qr(_) => ChallengeKind::Qr,
            AppChallenge::AwaitingApproval => ChallengeKind::AwaitingApproval,
        })
    }

    pub fn qr_frames(&self) -> Option<&QrFrames> {
        match &self.challenge {
            Some(AppChallenge::Qr(frames)) => Some(frames),
            _ => None,
        }
    }

    /// Layout callback: the window is `width` x `height` points. `true` when the size class
    /// changed (the view then rebuilds with the other metrics).
    pub fn set_viewport(&mut self, width: f32, height: f32) -> bool {
        let size = SizeClass::of(width, height);
        let changed = size != self.size;
        self.size = size;
        changed
    }

    pub fn can_continue(&self) -> bool {
        !self.username.text.trim().is_empty()
    }

    /// The control that should take focus when the view changes to the current state: the
    /// username field, the failure's main action or the first school. Waiting states keep focus
    /// where it is so a second Enter cannot cancel a sign-in by accident.
    fn focus_target(&self) -> Option<String> {
        match (self.step, self.error) {
            (LoginStep::Username, None | Some(LoginError::UnknownUser)) => {
                Some("login/username".to_owned())
            }
            (LoginStep::Username, Some(LoginError::NoApp)) => Some("login/back".to_owned()),
            (LoginStep::Username, Some(_)) => Some("login/retry".to_owned()),
            (LoginStep::School, _) => self
                .schools
                .first()
                .map(|school| format!("login/school/{}", school.code)),
            _ => None,
        }
    }

    /// Starts (or restarts) the scripted flow: `MitIdClient::begin`'s stand-in.
    pub fn begin(&mut self) {
        self.error = None;
        self.step = LoginStep::Challenge;
        self.auto = true;
        self.set_challenge(AppChallenge::OpenApp);
    }

    /// Real mode shows progress until the backend produces the first server challenge.
    pub fn signing_in(&mut self) {
        self.error = None;
        self.challenge = None;
        self.app_switch = None;
        self.schools.clear();
        self.step = LoginStep::SigningIn;
        self.auto = false;
        self.entered = None;
    }

    pub fn show_schools(&mut self, schools: Vec<SchoolChoice>) {
        self.error = None;
        self.challenge = None;
        self.app_switch = None;
        self.schools = schools;
        self.step = LoginStep::School;
        self.auto = false;
        self.entered = None;
    }

    /// Back to the username step, dropping any challenge and error.
    pub fn cancel(&mut self) {
        self.error = None;
        self.challenge = None;
        self.app_switch = None;
        self.schools.clear();
        self.step = LoginStep::Username;
        self.entered = None;
    }

    fn set_challenge(&mut self, challenge: AppChallenge) {
        if matches!(challenge, AppChallenge::Qr(_)) {
            self.qr.restart();
        }
        self.step = LoginStep::Challenge;
        self.error = None;
        self.schools.clear();
        self.challenge = Some(challenge);
        self.entered = None;
    }

    pub(crate) fn fail(&mut self, error: LoginError) {
        self.challenge = None;
        self.app_switch = None;
        self.schools.clear();
        self.step = LoginStep::Username;
        self.error = Some(error);
        self.entered = None;
    }

    /// Feeds one `MitIdClient::poll` result. `true` when it approved the sign-in.
    pub fn apply_poll(&mut self, outcome: PollOutcome) -> bool {
        match outcome {
            PollOutcome::Pending(pending) => {
                // A repoll of the same QR pair (same `updateCount`) must not restart its
                // animation; a new count means new frames.
                let repoll = matches!(
                    (&self.challenge, &pending.challenge),
                    (Some(AppChallenge::Qr(_)), AppChallenge::Qr(_))
                ) && pending.update_count == self.update_count;
                self.update_count = pending.update_count;
                if pending.app_switch.is_some() {
                    self.app_switch = pending.app_switch;
                }
                if !repoll {
                    self.set_challenge(pending.challenge);
                }
                false
            }
            PollOutcome::Approved => true,
            PollOutcome::Rejected => {
                self.fail(LoginError::Rejected);
                false
            }
            PollOutcome::Expired => {
                self.fail(LoginError::Expired);
                false
            }
        }
    }

    /// Feeds a failed `begin`/`poll`.
    pub fn apply_error(&mut self, error: &MitIdError) {
        self.fail(LoginError::from(error));
    }

    /// Jumps the scripted flow to a challenge or error and pins it (the demo controls and the
    /// scenes). Approval, which signs in, goes through [`App::login_poll`] instead.
    pub fn show(&mut self, step: DemoStep) {
        self.auto = false;
        match step {
            DemoStep::OpenApp => self.set_challenge(AppChallenge::OpenApp),
            DemoStep::Code => {
                self.set_challenge(AppChallenge::CodeApp(CodeAppChallenge::new(FAKE_CODE)))
            }
            DemoStep::Qr => {
                let qr = self.fake_qr();
                self.set_challenge(qr);
            }
            DemoStep::Approving => self.set_challenge(AppChallenge::AwaitingApproval),
            DemoStep::Approved | DemoStep::Rejected | DemoStep::Expired => {}
            DemoStep::BotCheck => self.apply_error(&MitIdError::BotChallenge),
            DemoStep::Offline => self.fail(LoginError::Network),
        }
    }

    fn fake_qr(&mut self) -> AppChallenge {
        self.update_count += 1;
        match QrFrames::new(FAKE_CHANNEL_BINDING, self.update_count) {
            Ok(frames) => AppChallenge::Qr(frames),
            // Cannot happen for the fixed ASCII binding; degrade to the code-app variant.
            Err(_) => AppChallenge::CodeApp(CodeAppChallenge::new(FAKE_CODE)),
        }
    }

    /// How long the scripted flow stays on the current challenge and what follows it.
    /// `None` for the code-app variant, which only a demo control reaches and leaves.
    fn script_step(&self) -> Option<(f64, ScriptNext)> {
        match self.kind()? {
            ChallengeKind::OpenApp => Some((OPEN_APP_SECS, ScriptNext::Qr)),
            ChallengeKind::Qr => Some((QR_SECS, ScriptNext::Approving)),
            ChallengeKind::AwaitingApproval => Some((APPROVING_SECS, ScriptNext::SignIn)),
            ChallengeKind::Code => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptNext {
    Qr,
    Approving,
    SignIn,
}

impl Default for Login {
    fn default() -> Self {
        Login::new()
    }
}

/// States the demo controls (and scenes) can jump to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoStep {
    OpenApp,
    Code,
    Qr,
    Approving,
    Approved,
    Rejected,
    Expired,
    BotCheck,
    Offline,
}

impl DemoStep {
    pub const ALL: [DemoStep; 9] = [
        DemoStep::OpenApp,
        DemoStep::Code,
        DemoStep::Qr,
        DemoStep::Approving,
        DemoStep::Approved,
        DemoStep::Rejected,
        DemoStep::Expired,
        DemoStep::BotCheck,
        DemoStep::Offline,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DemoStep::OpenApp => strings::DEMO_OPEN_APP,
            DemoStep::Code => strings::DEMO_CODE,
            DemoStep::Qr => strings::DEMO_QR,
            DemoStep::Approving => strings::DEMO_APPROVING,
            DemoStep::Approved => strings::DEMO_APPROVE,
            DemoStep::Rejected => strings::DEMO_DECLINE,
            DemoStep::Expired => strings::DEMO_EXPIRE,
            DemoStep::BotCheck => strings::DEMO_BOT_CHECK,
            DemoStep::Offline => strings::DEMO_OFFLINE,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            DemoStep::OpenApp => "open-app",
            DemoStep::Code => "code",
            DemoStep::Qr => "qr",
            DemoStep::Approving => "approving",
            DemoStep::Approved => "approved",
            DemoStep::Rejected => "rejected",
            DemoStep::Expired => "expired",
            DemoStep::BotCheck => "botcheck",
            DemoStep::Offline => "offline",
        }
    }
}

impl App {
    fn fresh_login(&self) -> Login {
        if self.demo_mode {
            Login::new()
        } else {
            Login::real()
        }
    }

    /// "Continue" on the username step: starts the flow when a username is present. `true` when
    /// it started (the caller then wakes `poll` so timers begin).
    pub fn login_continue(&mut self) -> bool {
        if !self.login.can_continue() {
            return false;
        }
        if self.demo_mode || self.backend.is_none() {
            self.login.begin();
            return true;
        }
        let attempt = self.login_attempt.wrapping_add(1);
        let username = self.login.username.text.trim().to_owned();
        let started = self
            .backend
            .as_ref()
            .is_some_and(|backend| backend.send(BackendCommand::StartLogin { attempt, username }));
        if started {
            self.login_attempt = attempt;
            self.login.signing_in();
        }
        started
    }

    /// Leaves the challenge (or dismisses an error banner) and returns to the username step.
    pub fn login_back(&mut self) {
        if !self.demo_mode {
            if let Some(backend) = &self.backend {
                backend.cancel_login(self.login_attempt);
            }
            // Invalidate every outcome the cancelled driver may already have queued.
            self.login_attempt = self.login_attempt.wrapping_add(1);
        }
        self.login.cancel();
    }

    /// Select one of the schools returned by AvailableSchools.
    pub fn select_school(&mut self, code: String) -> bool {
        if self.demo_mode {
            return false;
        }
        let attempt = self.login_attempt;
        let sent = self
            .backend
            .as_ref()
            .is_some_and(|backend| backend.send(BackendCommand::SelectSchool { attempt, code }));
        if sent {
            self.login.signing_in();
        }
        sent
    }

    /// The banner's Retry: starts over with the typed username, or just clears the banner when
    /// there is none. `true` when a new flow started.
    pub fn login_retry(&mut self) -> bool {
        self.login.error = None;
        self.login_continue()
    }

    pub fn open_login(&mut self) {
        self.screen = Screen::Login;
        self.selected = None;
        // The Microsoft sheet and calendar belong to the signed-in app; a pending sign-in keeps running.
        self.ms.open = false;
        self.picker.close();
        // The palette is a dialog of the signed-in app too: it cannot outlive the session.
        self.close_palette();
    }

    /// Jumps the scripted flow to `step`, through the same entry points real poll results use;
    /// approving signs in.
    pub fn login_demo(&mut self, step: DemoStep) {
        self.login.auto = false;
        match step {
            DemoStep::Approved => self.login_poll(PollOutcome::Approved),
            DemoStep::Rejected => self.login_poll(PollOutcome::Rejected),
            DemoStep::Expired => self.login_poll(PollOutcome::Expired),
            other => self.login.show(other),
        }
    }

    /// Feeds a real or scripted poll result; an approval signs in.
    pub fn login_poll(&mut self, outcome: PollOutcome) {
        if self.login.apply_poll(outcome) {
            self.finish_login();
        }
    }

    /// Sign-in succeeded: into the app shell with a live session.
    pub fn finish_login(&mut self) {
        self.login = self.fresh_login();
        self.screen = Screen::Main;
        self.session = Session::Active;
        self.resume_needed = false;
        self.sign_out_sent = false;
        self.notifications.session_restored();
    }

    /// "Sign out": drops the session and shows the login screen. The backend clears the stored
    /// credentials when it sees [`Session::SignedOut`].
    pub fn sign_out(&mut self) {
        if !self.demo_mode
            && let Some(backend) = &self.backend
        {
            backend.cancel_login(self.login_attempt);
        }
        self.login_attempt = self.login_attempt.wrapping_add(1);
        self.login = self.fresh_login();
        self.settings.clear_session_identity();
        self.session = Session::SignedOut;
        // Signing out covers the school Microsoft account too: the backend drops its credential
        // and the cached work, so the lists go at once.
        self.microsoft = crate::app::MicrosoftStatus::SignedOut;
        self.microsoft_error = None;
        self.microsoft_expired = false;
        self.ms.open = false;
        self.assignments.clear();
        self.homework.clear();
        self.view = View::Dashboard;
        self.selected = None;
        self.more_open = false;
        self.logout_confirm = false;
        self.screen = Screen::Login;
    }

    /// Advances the scripted flow and the QR alternation. Called from `poll` with the render
    /// clock. Returns `true` only when the view must rebuild (a state change); a QR frame swap
    /// flips [`Live`] opacities and returns `false`.
    pub fn login_tick(&mut self, t: f64, tx: &mut Tx) -> bool {
        if self.screen != Screen::Login {
            self.login.focus_seen = None;
            return false;
        }
        // The QR code needs the device pixel ratio to land its modules on whole pixels; a
        // change (window dragged to another display) rebuilds the view once.
        let mut rebuild = false;
        let scale = tx.scale();
        if (scale - self.login.scale).abs() > 1e-3 {
            self.login.scale = scale;
            rebuild = true;
        }
        let sig = (self.login.step, self.login.error, self.login.kind());
        if self.login.focus_seen != Some(sig) {
            self.login.focus_seen = Some(sig);
            if let Some(key) = self.login.focus_target() {
                tx.focus_when_shown(key, false);
            }
        }
        if self.login.step != LoginStep::Challenge {
            return rebuild;
        }
        let entered = *self.login.entered.get_or_insert(t);
        let elapsed = (t - entered).max(0.0);

        if self.login.auto
            && let Some((limit, next)) = self.login.script_step()
        {
            if elapsed >= limit {
                match next {
                    ScriptNext::Qr => {
                        let qr = self.login.fake_qr();
                        self.login.set_challenge(qr);
                    }
                    ScriptNext::Approving => {
                        self.login.set_challenge(AppChallenge::AwaitingApproval);
                    }
                    ScriptNext::SignIn => self.finish_login(),
                }
                self.login.entered = Some(t);
                tx.wake_after(Duration::ZERO);
                return true;
            }
            tx.wake_after_key(SCRIPT_WAKE, Duration::from_secs_f64(limit - elapsed));
        }

        if let Some(AppChallenge::Qr(frames)) = &self.login.challenge
            && !self.login.qr.pinned
        {
            let started = *self.login.qr.started.get_or_insert(t);
            let since = (t - started).max(0.0);
            let seq = qr_sequence_at(frames, since);
            if seq != self.login.qr.shown {
                self.login.qr.shown = seq;
                self.login.qr.apply();
            }
            let left = (qr_frame_end(frames, seq) - since).max(0.001);
            tx.wake_after_key(QR_WAKE, Duration::from_secs_f64(left));
        }
        rebuild
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mitid_auth::flow::{CodeAppChallenge, Pending};

    fn pending(challenge: AppChallenge, update_count: u64) -> PollOutcome {
        PollOutcome::Pending(Pending {
            challenge,
            update_count,
            repoll_after: Duration::from_millis(500),
            app_switch: None,
        })
    }

    fn started() -> Login {
        let mut login = Login::new();
        login.username = TextEdit::new("demo.student");
        login.begin();
        login
    }

    #[test]
    fn begin_opens_the_app_prompt() {
        let login = started();
        assert_eq!(login.step, LoginStep::Challenge);
        assert_eq!(login.kind(), Some(ChallengeKind::OpenApp));
        assert!(login.auto && login.error.is_none());
    }

    #[test]
    fn pending_outcomes_map_to_each_challenge() {
        let mut login = started();
        assert!(!login.apply_poll(pending(AppChallenge::AwaitingApproval, 0)));
        assert_eq!(login.kind(), Some(ChallengeKind::AwaitingApproval));
        let frames = QrFrames::new(FAKE_CHANNEL_BINDING, 3);
        let Ok(frames) = frames else {
            panic!("the fake binding encodes");
        };
        login.apply_poll(pending(AppChallenge::Qr(frames), 3));
        assert_eq!(login.kind(), Some(ChallengeKind::Qr));
        assert!(login.qr_frames().is_some());
        login.apply_poll(pending(AppChallenge::OpenApp, 3));
        assert_eq!(login.kind(), Some(ChallengeKind::OpenApp));
    }

    #[test]
    fn code_app_pending_uses_the_mitid_auth_challenge_directly() {
        let mut login = started();
        login.apply_poll(pending(
            AppChallenge::CodeApp(CodeAppChallenge::new(FAKE_CODE)),
            0,
        ));
        assert!(matches!(
            &login.challenge,
            Some(AppChallenge::CodeApp(code)) if code.code() == FAKE_CODE
        ));
    }

    #[test]
    fn a_repoll_of_the_same_qr_pair_keeps_its_animation() {
        let mut login = started();
        let Ok(frames) = QrFrames::new(FAKE_CHANNEL_BINDING, 5) else {
            panic!("the fake binding encodes");
        };
        login.apply_poll(pending(AppChallenge::Qr(frames.clone()), 5));
        login.qr.shown = 3;
        login.apply_poll(pending(AppChallenge::Qr(frames.clone()), 5));
        assert_eq!(login.qr.shown, 3, "same updateCount: no restart");
        login.apply_poll(pending(AppChallenge::Qr(frames), 6));
        assert_eq!(login.qr.shown, 0, "new updateCount: new frames start over");
    }

    #[test]
    fn terminal_outcomes_become_banners_with_a_way_back() {
        for (outcome, error) in [
            (PollOutcome::Rejected, LoginError::Rejected),
            (PollOutcome::Expired, LoginError::Expired),
        ] {
            let mut login = started();
            assert!(!login.apply_poll(outcome));
            assert_eq!(login.error, Some(error));
            assert_eq!(login.step, LoginStep::Username);
            assert!(login.challenge.is_none());
        }
        let mut login = started();
        assert!(login.apply_poll(PollOutcome::Approved), "approval signs in");
    }

    #[test]
    fn mitid_errors_map_to_banners() {
        let cases = [
            (MitIdError::BotChallenge, LoginError::BotCheck),
            (MitIdError::IdentityNotFound, LoginError::UnknownUser),
            (MitIdError::ParallelSessions, LoginError::ParallelSessions),
            (MitIdError::AppAuthenticatorUnavailable, LoginError::NoApp),
            (
                MitIdError::AuthenticationRejected { step: "test" },
                LoginError::Rejected,
            ),
            (
                MitIdError::UserCancelled { step: "test" },
                LoginError::Rejected,
            ),
            (
                MitIdError::AuthenticationExpired { step: "test" },
                LoginError::Expired,
            ),
            (MitIdError::InvalidPollUrl, LoginError::Network),
        ];
        for (error, want) in cases {
            let mut login = started();
            login.apply_error(&error);
            assert_eq!(login.error, Some(want), "{error}");
            assert_eq!(login.step, LoginStep::Username);
        }
    }

    #[test]
    fn qr_timing_holds_the_first_frame_two_seconds_then_swaps_every_second() {
        let Ok(frames) = QrFrames::new(FAKE_CHANNEL_BINDING, 1) else {
            panic!("the fake binding encodes");
        };
        let at = |secs: f64| qr_sequence_at(&frames, secs);
        assert_eq!([at(0.0), at(1.99)], [0, 0]);
        assert_eq!([at(2.0), at(2.99)], [1, 1]);
        assert_eq!([at(3.0), at(3.99)], [2, 2]);
        assert_eq!(at(10.5), 9);
        assert_eq!(qr_frame_end(&frames, 0), 2.0);
        assert_eq!(qr_frame_end(&frames, 2), 4.0);
    }

    #[test]
    fn the_fake_binding_gives_two_distinct_scannable_sized_frames() {
        let Ok(frames) = QrFrames::new(FAKE_CHANNEL_BINDING, 1) else {
            panic!("the fake binding encodes");
        };
        let (a, b) = (frames.frame(0), frames.frame(1));
        assert_ne!(a.payload(), b.payload());
        assert!((30..60).contains(&a.matrix().width()), "{:?}", a.matrix());
    }

    #[test]
    fn sign_out_resets_to_a_fresh_login() {
        let mut app = App::fixed_demo();
        app.set_view(View::Changes);
        app.sign_out();
        assert_eq!(app.screen, Screen::Login);
        assert_eq!(app.session, Session::SignedOut);
        assert_eq!(app.view, View::Dashboard);
        assert!(app.login.username.text.is_empty());
        app.login_poll(PollOutcome::Approved);
        assert_eq!(app.screen, Screen::Main);
        assert_eq!(app.session, Session::Active);
    }
}
