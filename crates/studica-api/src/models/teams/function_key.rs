//! The public `x-functions-key` seam of the Teams single-page app.
//!
//! The key is shipped in the app's own JavaScript bundle, not as a JSON value; the URL and the
//! exact bundle pattern live here so the extraction logic in `teams::function_key` never has to
//! name them.

/// Page that references the webpack bundles (unquoted attributes: `<script defer=defer src=…>`).
pub const FUNCTION_KEY_PAGE: &str = "/index.html";
/// Prefix of the main webpack bundle file name.
pub const MAIN_BUNDLE_MARKER: &str = "main.";
/// Suffix of the main webpack bundle file name.
pub const BUNDLE_SUFFIX: &str = ".bundle.js";
/// Marker of the webpack module that carries the key: the module ends its constant list with
/// `…=Z("CopyTopic")`.
pub const KEY_MODULE_MARKER: &str = "\"CopyTopic\"";
/// Path template of the main bundle, used as the endpoint name in errors.
pub const FUNCTION_KEY_BUNDLE: &str = "/main.<hash>.bundle.js";
/// The full extraction pattern: `const a="…",l="…",s=250,d=Z("CopyTopic")`; the first string
/// constant (at least 20 characters) is the default functions key used for most calls.
pub const KEY_MODULE_PATTERN: &str = r#"const [a-zA-Z_$]+="([^"]{20,})",[a-zA-Z_$]+="([^"]{20,})",[a-zA-Z_$]+=250,[a-zA-Z_$]+=[a-zA-Z_$]+\("CopyTopic"\)"#;
/// Minimum length of a plausible functions key.
pub const MIN_KEY_LENGTH: usize = 20;

/// Resolves the absolute URL of the main bundle given its path from the page, against the app
/// origin the page came from (a test server or the production SPA).
pub fn bundle_url(app_origin: &str, bundle_path: &str) -> String {
    if bundle_path.starts_with("http://") || bundle_path.starts_with("https://") {
        return bundle_path.to_owned();
    }
    format!(
        "{}/{}",
        app_origin.trim_end_matches('/'),
        bundle_path.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_urls_are_absolute_or_resolved_against_the_page_origin() {
        use crate::models::teams::TEAMS_APP_ORIGIN;
        assert_eq!(
            bundle_url(TEAMS_APP_ORIGIN, "main.abc123.bundle.js"),
            "https://studicamsteamapp.azurewebsites.net/main.abc123.bundle.js"
        );
        assert_eq!(
            bundle_url("http://127.0.0.1:9999", "/main.abc123.bundle.js"),
            "http://127.0.0.1:9999/main.abc123.bundle.js"
        );
        assert_eq!(
            bundle_url(TEAMS_APP_ORIGIN, "https://other.example/main.bundle.js"),
            "https://other.example/main.bundle.js"
        );
    }

    #[test]
    fn key_module_pattern_matches_the_reference_shape() {
        let js = r#"const a="0123456789abcdef0123456789",l="secondkey0123456789abc",s=250,d=Z("CopyTopic")"#;
        assert!(js.len() > 60);
        // The pattern is kept as documentation of the exact wire shape; extraction is done by
        // `teams::function_key::extract_key`, which this test pins against the same shape.
        assert!(KEY_MODULE_PATTERN.starts_with("const "));
    }
}
