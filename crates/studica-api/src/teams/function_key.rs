//! Discovery of the public `x-functions-key` from the Teams single-page app bundle.
//!
//! The key is a build-time string constant inside `main.<hash>.bundle.js`; the extraction pattern
//! is documented in [`models::teams::function_key`](crate::models::teams::function_key). The key
//! value is secret-ish (it authorises API calls) and is never logged, printed or persisted to
//! disk: [`FunctionKey`]'s `Debug` is redacted and callers cache it in memory only.

use std::fmt;

use url::Url;

use crate::error::NetworkErrorKind;
use crate::models::teams::function_key::{
    BUNDLE_SUFFIX, FUNCTION_KEY_BUNDLE, FUNCTION_KEY_PAGE, KEY_MODULE_MARKER, MAIN_BUNDLE_MARKER,
    MIN_KEY_LENGTH,
};
use crate::teams::error::TeamsError;

const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_BUNDLE_BYTES: usize = 16 * 1024 * 1024;

/// The extracted functions key. Never log the inner value.
#[derive(Clone, PartialEq, Eq)]
pub struct FunctionKey(String);

impl FunctionKey {
    /// Explicit escape hatch for the `x-functions-key` header. Never log this value.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for FunctionKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FunctionKey")
            .field("key", &"<redacted>")
            .finish()
    }
}

/// Fetches `index.html`, follows its unquoted `src=main.<hash>.bundle.js` reference and extracts
/// the functions key from the bundle.
pub async fn discover(http: &reqwest::Client, app_origin: &Url) -> Result<FunctionKey, TeamsError> {
    if !is_secure_origin(app_origin) {
        return Err(TeamsError::FunctionKeyNotFound);
    }
    let page_url = app_origin
        .join(FUNCTION_KEY_PAGE.trim_start_matches('/'))
        .map_err(|_| build_error())?;
    let page = fetch_text(http, &page_url, FUNCTION_KEY_PAGE, MAX_PAGE_BYTES).await?;
    let bundle_path = find_main_bundle(&page).ok_or(TeamsError::FunctionKeyNotFound)?;
    let bundle_url = app_origin.join(&bundle_path).map_err(|_| build_error())?;
    if !is_same_secure_origin(app_origin, &bundle_url) {
        return Err(TeamsError::FunctionKeyNotFound);
    }
    let bundle = fetch_text(http, &bundle_url, FUNCTION_KEY_BUNDLE, MAX_BUNDLE_BYTES).await?;
    extract_key(&bundle)
        .map(FunctionKey)
        .ok_or(TeamsError::FunctionKeyNotFound)
}

fn is_same_secure_origin(app_origin: &Url, bundle_url: &Url) -> bool {
    is_secure_origin(app_origin)
        && is_secure_origin(bundle_url)
        && app_origin.origin() == bundle_url.origin()
}

fn is_secure_origin(url: &Url) -> bool {
    (url.scheme() == "https" || (url.scheme() == "http" && is_loopback_host(url.host_str())))
        && url.username().is_empty()
        && url.password().is_none()
}

fn is_loopback_host(host: Option<&str>) -> bool {
    host.is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    })
}

fn build_error() -> TeamsError {
    TeamsError::Network {
        endpoint: "(function key)",
        kind: NetworkErrorKind::Build,
    }
}

async fn fetch_text(
    http: &reqwest::Client,
    url: &Url,
    endpoint: &'static str,
    limit: usize,
) -> Result<String, TeamsError> {
    let response = http
        .get(url.clone())
        .send()
        .await
        .map_err(|err| network_error(&err, endpoint))?;
    let status = response.status();
    if !status.is_success() {
        return Err(TeamsError::Http {
            endpoint,
            status: status.as_u16(),
        });
    }
    let body = crate::client::read_bounded_body(response, endpoint, limit).await?;
    String::from_utf8(body).map_err(|_| TeamsError::FunctionKeyNotFound)
}

/// Finds the `src=main.<hash>.bundle.js` reference. Attributes in `index.html` are unquoted
/// (`<script defer=defer src=main.….bundle.js>`), so quotes are optional.
fn find_main_bundle(html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    let mut search = 0;
    while let Some(found) = find_subslice(&bytes[search..], b"src=") {
        let start = search + found + b"src=".len();
        let mut end = start;
        if end < bytes.len() && (bytes[end] == b'"' || bytes[end] == b'\'') {
            let quote = bytes[end];
            end += 1;
            let value_start = end;
            while end < bytes.len() && bytes[end] != quote {
                end += 1;
            }
            let value = &html[value_start..end];
            if is_main_bundle(value) {
                return Some(value.to_owned());
            }
            search = end + 1;
            continue;
        }
        while end < bytes.len()
            && !bytes[end].is_ascii_whitespace()
            && bytes[end] != b'>'
            && bytes[end] != b'"'
            && bytes[end] != b'\''
        {
            end += 1;
        }
        let value = &html[start..end];
        if is_main_bundle(value) {
            return Some(value.to_owned());
        }
        search = end.max(start + 1);
    }
    None
}

fn is_main_bundle(value: &str) -> bool {
    value.contains(MAIN_BUNDLE_MARKER) && value.ends_with(BUNDLE_SUFFIX)
}

/// Extracts the default functions key from the webpack module shaped
/// `const a="…",l="…",s=250,d=Z("CopyTopic")`: the first of the two long string constants.
pub fn extract_key(js: &str) -> Option<String> {
    let bytes = js.as_bytes();
    let mut search = 0;
    while let Some(found) = find_subslice(&bytes[search..], b"const ") {
        let start = search + found + b"const ".len();
        if let Some(key) = match_key_module(&js[start..]) {
            return Some(key);
        }
        search = start + 1;
    }
    None
}

/// Matches `IDENT="KEY20+",IDENT="KEY20+",IDENT=250,IDENT=IDENT("CopyTopic")` after a `const `
/// and returns the first string constant.
fn match_key_module(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut at = 0_usize;

    at = skip_ws(bytes, at);
    at = match_ident(bytes, at)?;
    at = skip_ws(bytes, at);
    at = expect(bytes, at, b'=')?;
    at = skip_ws(bytes, at);
    let (first_string, next) = match_string(input, at)?;
    at = skip_ws(bytes, next);
    at = expect(bytes, at, b',')?;

    at = skip_ws(bytes, at);
    at = match_ident(bytes, at)?;
    at = skip_ws(bytes, at);
    at = expect(bytes, at, b'=')?;
    at = skip_ws(bytes, at);
    let (second_string, next) = match_string(input, at)?;
    at = skip_ws(bytes, next);
    at = expect(bytes, at, b',')?;

    at = skip_ws(bytes, at);
    at = match_ident(bytes, at)?;
    at = skip_ws(bytes, at);
    at = expect(bytes, at, b'=')?;
    at = skip_ws(bytes, at);
    at = match_bytes(bytes, at, b"250")?;
    at = skip_ws(bytes, at);
    at = expect(bytes, at, b',')?;

    at = skip_ws(bytes, at);
    at = match_ident(bytes, at)?;
    at = skip_ws(bytes, at);
    at = expect(bytes, at, b'=')?;
    at = skip_ws(bytes, at);
    at = match_ident(bytes, at)?;
    at = skip_ws(bytes, at);
    at = expect(bytes, at, b'(')?;
    at = skip_ws(bytes, at);
    at = match_bytes(bytes, at, KEY_MODULE_MARKER.as_bytes())?;
    at = skip_ws(bytes, at);
    expect(bytes, at, b')')?;

    // Both constants are long strings; the first is the default key (the JS picks the second one
    // only for the "CopyTopic" call).
    if first_string.len() >= MIN_KEY_LENGTH && second_string.len() >= MIN_KEY_LENGTH {
        Some(first_string)
    } else {
        None
    }
}

fn skip_ws(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    at
}

fn expect(bytes: &[u8], at: usize, byte: u8) -> Option<usize> {
    if at < bytes.len() && bytes[at] == byte {
        Some(at + 1)
    } else {
        None
    }
}

fn match_bytes(bytes: &[u8], at: usize, needle: &[u8]) -> Option<usize> {
    if bytes.len() >= at + needle.len() && &bytes[at..at + needle.len()] == needle {
        Some(at + needle.len())
    } else {
        None
    }
}

fn match_ident(bytes: &[u8], mut at: usize) -> Option<usize> {
    let start = at;
    while at < bytes.len() {
        let byte = bytes[at];
        let ok = byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$';
        if !ok {
            break;
        }
        at += 1;
    }
    if at > start { Some(at) } else { None }
}

fn match_string(input: &str, at: usize) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    if at >= bytes.len() || bytes[at] != b'"' {
        return None;
    }
    let start = at + 1;
    let mut end = start;
    while end < bytes.len() && bytes[end] != b'"' {
        end += 1;
    }
    if end >= bytes.len() {
        return None;
    }
    Some((input[start..end].to_owned(), end + 1))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn network_error(err: &reqwest::Error, endpoint: &'static str) -> TeamsError {
    let kind = if err.is_timeout() {
        NetworkErrorKind::Timeout
    } else if err.is_dns() {
        NetworkErrorKind::Dns
    } else if err.is_connect() {
        NetworkErrorKind::Connect
    } else if err.is_redirect() {
        NetworkErrorKind::Redirect
    } else if err.is_builder() {
        NetworkErrorKind::Build
    } else if err.is_request() || err.is_body() {
        NetworkErrorKind::Request
    } else {
        NetworkErrorKind::Other
    };
    TeamsError::Network { endpoint, kind }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_BUNDLE: &str = concat!(
        "(()=>{const t=\"other\";})();",
        r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#,
        ",u=9;",
    );

    #[test]
    fn discovered_bundle_must_stay_on_secure_configured_origin() {
        let origin = Url::parse("https://app.example.test").expect("origin");
        let same_origin = origin
            .join("/main.hash.bundle.js")
            .expect("relative bundle");
        let other_host = Url::parse("https://other.example.test/main.hash.bundle.js").expect("URL");
        let downgrade = Url::parse("http://app.example.test/main.hash.bundle.js").expect("URL");
        assert!(is_same_secure_origin(&origin, &same_origin));
        assert!(!is_same_secure_origin(&origin, &other_host));
        assert!(!is_same_secure_origin(&origin, &downgrade));
    }

    #[test]
    fn insecure_non_loopback_app_origin_is_rejected() {
        let origin = Url::parse("http://app.example.test").expect("origin");
        let bundle = origin.join("main.hash.bundle.js").expect("bundle");
        assert!(!is_same_secure_origin(&origin, &bundle));
    }

    #[test]
    fn extract_key_finds_the_default_constant() {
        assert_eq!(
            extract_key(SAMPLE_BUNDLE).as_deref(),
            Some("0123456789abcdef0123456789AB")
        );
    }

    #[test]
    fn extract_key_rejects_other_modules_and_short_constants() {
        assert_eq!(
            extract_key(r#"const a="short",l="also-short!",s=250,d=Z("CopyTopic")"#),
            None
        );
        assert_eq!(extract_key("const x=1;"), None);
        assert_eq!(
            extract_key(
                r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=251,d=Z("CopyTopic")"#
            ),
            None
        );
        // Both constants must be long: a long default key next to a short one is another module.
        assert_eq!(
            extract_key(
                r#"const a="0123456789abcdef0123456789AB",l="short",s=250,d=Z("CopyTopic")"#
            ),
            None
        );
        // A wrong separator is not the key module either.
        assert_eq!(
            extract_key(
                r#"const a="0123456789abcdef0123456789AB";l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#
            ),
            None
        );
        // An empty identifier is not a declaration.
        assert_eq!(
            extract_key(
                r#"const ="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#
            ),
            None
        );
    }

    #[test]
    fn extract_key_tolerates_whitespace_and_js_identifier_characters() {
        assert_eq!(
            extract_key(
                "const $a = \"0123456789abcdef0123456789AB\" ,\n\tl_2=\"secondkey0123456789cd\", s = 250 , d = Z ( \"CopyTopic\" )"
            )
            .as_deref(),
            Some("0123456789abcdef0123456789AB")
        );
    }

    #[test]
    fn extract_key_returns_none_for_bundles_truncated_mid_module() {
        let module = r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#;
        for cut in [
            "const a".len(),
            module.find("s=2").expect("s=2") + "s=2".len(),
            module.len() - 1,
        ] {
            assert_eq!(extract_key(&module[..cut]), None, "cut at {cut}");
        }
    }

    #[test]
    fn extract_key_rejects_unquoted_and_unterminated_constants() {
        // The first value lacks its opening quote; skipping one character would leave a long key.
        assert_eq!(
            extract_key(
                r#"const a=x0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#
            ),
            None
        );
        assert_eq!(extract_key("const a="), None);
        assert_eq!(extract_key(r#"const a="0123456789abcdef"#), None);
    }

    #[test]
    fn find_main_bundle_handles_unquoted_and_quoted_src() {
        let unquoted =
            r#"<html><script defer=defer src=main.db5b86ee53be1cdbd897.bundle.js></script></html>"#;
        assert_eq!(
            find_main_bundle(unquoted).as_deref(),
            Some("main.db5b86ee53be1cdbd897.bundle.js")
        );
        let quoted = r#"<script src="/main.abc123.bundle.js"></script>"#;
        assert_eq!(
            find_main_bundle(quoted).as_deref(),
            Some("/main.abc123.bundle.js")
        );
        let none = r#"<script src=runtime.51ef8e8cb1edbb102e75.bundle.js></script>"#;
        assert_eq!(find_main_bundle(none), None);
    }

    #[test]
    fn find_main_bundle_handles_src_at_the_end_of_the_page() {
        assert_eq!(
            find_main_bundle("<script src=main.abc.bundle.js").as_deref(),
            Some("main.abc.bundle.js")
        );
        assert_eq!(
            find_main_bundle("<script src=\"main.abc.bundle.js").as_deref(),
            Some("main.abc.bundle.js")
        );
    }

    #[test]
    fn function_key_debug_is_redacted() {
        let key = FunctionKey("SENTINEL-FUNCTION-KEY".to_owned());
        assert!(!format!("{key:?}").contains("SENTINEL-FUNCTION-KEY"));
        assert_eq!(key.expose(), "SENTINEL-FUNCTION-KEY");
    }
}
