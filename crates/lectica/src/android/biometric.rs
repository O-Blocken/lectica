//! Fingerprint / face unlock through Android's `BiometricPrompt` (`robius-authentication`).
//!
//! The lock is a gate in front of the UI: it decides whether the saved session is shown, not
//! whether it can be read. The refresh token stays readable without a prompt so the background
//! sync job can keep the schedule current while the phone is locked.

use crate::lock::Outcome;
use robius_authentication::{
    AndroidText, BiometricStrength, Context, Error, PolicyBuilder, Text, WindowsText,
};

/// Starts one prompt. It returns at once; `done` runs exactly once, on an Android thread, when
/// the prompt ends.
///
/// Weak biometrics are accepted (most face unlock is class 2), and so is the device PIN,
/// pattern or password, so the person can always get in when a sensor fails.
pub fn authenticate(title: &str, subtitle: &str, done: impl Fn(Outcome) + Send + Sync + 'static) {
    let Some(policy) = PolicyBuilder::new()
        .biometrics(Some(BiometricStrength::Weak))
        .password(true)
        .build()
    else {
        done(Outcome::Unavailable);
        return;
    };
    let text = Text {
        android: AndroidText {
            title,
            subtitle: Some(subtitle),
            description: None,
        },
        apple: title,
        windows: WindowsText::new_truncated(title, subtitle),
    };
    let done = std::sync::Arc::new(done);
    let callback = done.clone();
    let started = Context::new(()).authenticate(text, &policy, move |result| {
        callback(outcome(result));
    });
    if let Err(error) = started {
        tracing::warn!(
            category = category(&error),
            "biometric prompt could not start"
        );
        done(outcome(Err(error)));
    }
}

fn outcome(result: robius_authentication::Result<()>) -> Outcome {
    match result {
        Ok(()) => Outcome::Unlocked,
        Err(Error::UserCanceled | Error::SystemCanceled | Error::AppCanceled) => Outcome::Cancelled,
        Err(Error::Unavailable | Error::Exhausted | Error::UpdateRequired) => Outcome::Unavailable,
        Err(error) => {
            tracing::warn!(category = category(&error), "biometric prompt failed");
            Outcome::Failed
        }
    }
}

fn category(error: &Error) -> &'static str {
    match error {
        Error::Java(_) => "java",
        Error::Authentication => "authentication",
        Error::Exhausted => "exhausted",
        Error::Unavailable => "unavailable",
        Error::UserCanceled => "user-canceled",
        Error::SystemCanceled => "system-canceled",
        Error::InvalidText => "invalid-text",
        Error::Timeout => "timeout",
        _ => "other",
    }
}
