//! Opt-in launch-at-login integration. Rune owns the native registry / login-item details.

use rune::{LoginItemError, LoginItemOptions, LoginItemStatus};

use crate::APP_ID;

/// Apply an explicit user preference. Startup never calls this implicitly.
pub fn apply(enabled: bool) -> Result<LoginItemStatus, LoginItemError> {
    let options = LoginItemOptions::new()
        .app_id(APP_ID)
        .display_name("Lectica")
        .arg("--hidden");
    rune::login_item::set_enabled_with(enabled, &options)
}
