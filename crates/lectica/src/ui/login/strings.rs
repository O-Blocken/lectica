//! Every user-facing string of the sign-in views, in one place.
//!
//! The i18n lane moves these into `rune-i18n` catalogs: each constant or function here becomes
//! one catalog key. Views never contain literal text. The app's name is the single
//! [`APP_NAME`] constant, so a rename touches one line; strings that mention it are functions.
//!
//! Wording follows MitID's published UX scheme for third parties: the wordmark is always
//! `MitID` (never "Mit ID" or "MITID"), the authenticator is the `MitID app`, and nothing here
//! uses the MitID logo or its call-to-action text. "Sign in with MitID" is plain nominative
//! text describing what the screen does.

/// The product name shown on screen. The only place it is spelled out in the login views.
pub const APP_NAME: &str = "Lectica";
/// The first letter of [`APP_NAME`] on the brand mark.
pub const APP_INITIAL: &str = "L";

// --- shared ------------------------------------------------------------------------------

pub const CANCEL: &str = "Cancel";
pub const USE_OTHER_USERNAME: &str = "Use a different username";
pub const TRY_AGAIN: &str = "Try again";

/// Accessible name of the whole sign-in page.
pub const PAGE_LABEL: &str = "Sign in";

pub fn never_asks_password() -> String {
    format!("{APP_NAME} never asks for your password.")
}

pub fn unofficial_note() -> String {
    format!("{APP_NAME} is an unofficial client. It isn’t affiliated with MitID or Studica.")
}

// --- username ----------------------------------------------------------------------------

pub const USERNAME_TITLE: &str = "Sign in with MitID";
pub const USERNAME_SUBTITLE: &str = "Use your MitID to see your Studica schedule.";
pub const USERNAME_LABEL: &str = "MitID username";
pub const USERNAME_PLACEHOLDER: &str = "Username";
pub const CONTINUE: &str = "Continue";

// --- signing in --------------------------------------------------------------------------

pub const SIGNING_TITLE: &str = "Connecting to MitID";
pub const SIGNING_SUBTITLE: &str =
    "Opening the secure sign-in. Your username is kept only in memory.";
pub const SIGNING_STATUS: &str = "Connecting…";

// --- the MitID app asks for something ---------------------------------------------------

pub const OPEN_APP_TITLE: &str = "Open the MitID app";
pub const OPEN_APP_SUBTITLE: &str = "A sign-in request is waiting in the MitID app on your phone. Open it and follow the steps there.";
pub const OPEN_APP_STATUS: &str = "Waiting for the MitID app…";
/// Android only: the button that switches to the MitID app on the same phone.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const OPEN_MITID_APP: &str = "Open MitID app";

pub const CODE_TITLE: &str = "Enter this code in the MitID app";
pub const CODE_SUBTITLE: &str =
    "Open the MitID app and type the code when it asks. The code only works for this sign-in.";

pub fn code_label(code: &str) -> String {
    format!("Your code is {code}")
}

pub const QR_TITLE: &str = "Scan with the MitID app";
pub const QR_STEPS: [&str; 3] = [
    "Open the MitID app on your phone.",
    "Choose Scan QR code.",
    "Point the camera at this code.",
];
pub const QR_STEPS_LABEL: &str = "How to scan";
pub const QR_HINT: &str = "The code switches between two images, about once a second. Keep it in view until the app has read both.";
/// Caption under the code saying which of its two images is showing (one per image).
pub const QR_IMAGE_CAPTIONS: [&str; 2] = ["Image 1 of 2", "Image 2 of 2"];
pub const QR_STATUS: &str = "Waiting for you to scan…";
pub const QR_LABEL: &str = "MitID QR code, scan with the MitID app";
pub const QR_DESCRIPTION: &str =
    "The code alternates between two images; the app needs to read both.";

pub const APPROVE_TITLE: &str = "Approve in the MitID app";
pub const APPROVE_SUBTITLE: &str =
    "Check the details in the app, then approve with your fingerprint, face or PIN.";
pub const APPROVE_STATUS: &str = "Waiting for your approval…";

// --- school picker -----------------------------------------------------------------------

pub const SCHOOL_TITLE: &str = "Choose your school";
/// Shown for a school the server sent without a name.
pub const SCHOOL_FALLBACK_NAME: &str = "Studica school";

pub fn school_subtitle() -> String {
    format!(
        "This account can access more than one school. Pick the one whose schedule {APP_NAME} should show."
    )
}

// --- failures ----------------------------------------------------------------------------

pub const BOT_CHECK_TITLE: &str = "Security check required";
pub const REJECTED_TITLE: &str = "Sign-in was declined";
pub const EXPIRED_TITLE: &str = "Sign-in timed out";
pub const NETWORK_TITLE: &str = "Couldn’t reach MitID";
pub const UNKNOWN_USER_TITLE: &str = "MitID doesn’t know that username";
pub const PARALLEL_TITLE: &str = "Another sign-in is open";
pub const NO_APP_TITLE: &str = "MitID app not set up";

pub fn bot_check_body() -> String {
    format!(
        "Unilogin asked for a security check that {APP_NAME} can’t complete. Turn off any VPN or proxy, then try again."
    )
}

pub const REJECTED_BODY: &str = "The request was declined in the MitID app, so nothing was signed in. Try again when you’re ready.";
pub const EXPIRED_BODY: &str =
    "The request wasn’t approved in time, so nothing was signed in. Try again to get a new one.";
pub const NETWORK_BODY: &str =
    "Check your internet connection, then try again. Nothing was signed in.";
pub const UNKNOWN_USER_BODY: &str = "Check the spelling and try again.";
pub const PARALLEL_BODY: &str = "Close the other MitID request in the app, then try again.";
pub const TIMEOUT_TITLE: &str = "MitID didn’t answer in time";
pub const TIMEOUT_BODY: &str =
    "Check your internet connection, then try again. Nothing was signed in.";
pub const PROTOCOL_TITLE: &str = "MitID refused the request";
pub fn protocol_body() -> String {
    format!(
        "Try again. If it keeps happening, MitID may have changed something and {APP_NAME} needs an update."
    )
}
pub const VERIFICATION_TITLE: &str = "Sign-in couldn’t be verified";
pub const VERIFICATION_BODY: &str =
    "The sign-in answer didn’t match this request, so nothing was signed in. Try again.";
pub const SESSION_SAVE_TITLE: &str = "Couldn’t save your sign-in";
pub const SESSION_SAVE_BODY: &str = "You were signed in, but your system’s credential store refused to save the session. Try again.";
pub const STUDICA_TITLE: &str = "Studica couldn’t load your account";
pub const STUDICA_BODY: &str = "You were signed in, but Studica didn’t return your school or schedule details. Try again in a moment.";

pub fn no_app_body() -> String {
    format!(
        "This MitID has no MitID app set up, and {APP_NAME} needs it. Set it up at mitid.dk, then sign in again."
    )
}

// --- demo mode ---------------------------------------------------------------------------

pub const DEMO_BADGE: &str = "Demo";
pub const DEMO_CAPTION: &str = "Simulates MitID’s answers. Not part of the real sign-in.";
pub const DEMO_GROUP_LABEL: &str = "Demo flow controls";
pub const DEMO_CHIP_PREFIX: &str = "Demo: ";

pub const DEMO_OPEN_APP: &str = "Open app";
pub const DEMO_CODE: &str = "Code";
pub const DEMO_QR: &str = "QR";
pub const DEMO_APPROVING: &str = "Approving";
pub const DEMO_APPROVE: &str = "Approve";
pub const DEMO_DECLINE: &str = "Decline";
pub const DEMO_EXPIRE: &str = "Expire";
pub const DEMO_BOT_CHECK: &str = "Bot check";
pub const DEMO_OFFLINE: &str = "Offline";
