//! Session credentials carried by Studica requests.
//!
//! Captured API calls authenticate with a bearer access token and no cookies. Cookie support is
//! retained as a compatibility fallback for other Studica deployments; [`Session`] can hold both.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

/// A small owned secret for cross-crate credential persistence. Clones are independently
/// zeroized on drop, `Debug` is redacted, and serialization is explicit for the versioned
/// credential envelope. There is deliberately no `Display` implementation.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Explicit escape hatch for a credential form or OS credential write. Never log it.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretString(<redacted>)")
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Zeroizes a temporary serialization buffer after the OS credential API has consumed it.
pub fn scrub_bytes(bytes: &mut [u8]) {
    bytes.zeroize();
}

/// SHA-256 used only to detect incomplete or mixed credential chunks during reassembly.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

/// Credentials sent with every request: HTTP cookies and/or a bearer token.
///
/// Values are secret. [`Debug`](fmt::Debug) shows cookie *names* only, and there is
/// deliberately no [`Display`](fmt::Display) implementation. Every value is zeroized on drop.
#[derive(Clone, Default)]
pub struct Session {
    /// Cookie name -> value, sent as a single `Cookie` header. Ordered for deterministic output.
    cookies: BTreeMap<String, String>,
    /// Sent as `Authorization: Bearer <token>`.
    bearer: Option<String>,
}

impl Session {
    /// An empty session (unauthenticated requests only).
    pub fn new() -> Self {
        Self::default()
    }

    /// A session carrying only a bearer token.
    pub fn with_bearer(token: impl Into<String>) -> Self {
        Self {
            cookies: BTreeMap::new(),
            bearer: Some(token.into()),
        }
    }

    /// Adds or replaces a cookie. Sent as `Cookie: name=value`.
    pub fn insert_cookie(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> &mut Self {
        self.cookies.insert(name.into(), value.into());
        self
    }

    /// The value of a cookie. Treat as secret; never log it.
    pub fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.get(name).map(String::as_str)
    }

    /// The names of all cookies in the session (names are not secret).
    pub fn cookie_names(&self) -> impl Iterator<Item = &str> {
        self.cookies.keys().map(String::as_str)
    }

    /// The bearer token. Treat as secret; never log it.
    pub fn bearer(&self) -> Option<&str> {
        self.bearer.as_deref()
    }

    /// True when the session carries no credentials at all.
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty() && self.bearer.is_none()
    }

    /// Builds the `Cookie` header value (`"a=1; b=2"`), if any cookies are held. Secret.
    pub(crate) fn cookie_header(&self) -> Option<String> {
        if self.cookies.is_empty() {
            return None;
        }
        let mut header = String::new();
        for (index, (name, value)) in self.cookies.iter().enumerate() {
            if index > 0 {
                header.push_str("; ");
            }
            header.push_str(name);
            header.push('=');
            header.push_str(value);
        }
        Some(header)
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Cookie names are safe to show (they are request structure); values and the bearer
        // token never appear anywhere.
        f.debug_struct("Session")
            .field("cookies", &self.cookies.keys().collect::<Vec<_>>())
            .field("bearer", &self.bearer.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for value in self.cookies.values_mut() {
            value.zeroize();
        }
        self.cookies.clear();
        if let Some(token) = self.bearer.as_mut() {
            token.zeroize();
        }
        self.bearer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_shows_cookie_names_but_no_values() {
        let mut session = Session::new();
        session.insert_cookie("session", "SENTINEL-COOKIE-VALUE");
        session.insert_cookie("theme", "dark");
        let rendered = format!("{session:?}");
        assert!(rendered.contains("session"));
        assert!(rendered.contains("theme"));
        assert!(!rendered.contains("SENTINEL-COOKIE-VALUE"));
    }

    #[test]
    fn debug_redacts_bearer_token() {
        let session = Session::with_bearer("SENTINEL-BEARER-TOKEN");
        let rendered = format!("{session:?}");
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains("SENTINEL-BEARER-TOKEN"));
    }

    #[test]
    fn cookie_header_is_deterministic_and_ordered() {
        let mut session = Session::new();
        session.insert_cookie("theme", "dark");
        session.insert_cookie("session", "abc");
        assert_eq!(
            session.cookie_header().as_deref(),
            Some("session=abc; theme=dark")
        );
    }

    #[test]
    fn empty_session_has_no_credentials() {
        let session = Session::new();
        assert!(session.is_empty());
        assert_eq!(session.cookie_header(), None);
        assert_eq!(session.bearer(), None);
        assert_eq!(
            format!("{session:?}"),
            "Session { cookies: [], bearer: None }"
        );
    }

    #[test]
    fn cookie_accessors_return_inserted_values() {
        let mut session = Session::new();
        session.insert_cookie("theme", "dark");
        session.insert_cookie("session", "abc");
        session.insert_cookie("theme", "light");
        assert!(!session.is_empty());
        assert_eq!(session.cookie("theme"), Some("light"));
        assert_eq!(session.cookie("session"), Some("abc"));
        assert_eq!(session.cookie("missing"), None);
        assert_eq!(
            session.cookie_names().collect::<Vec<_>>(),
            ["session", "theme"]
        );
    }

    #[test]
    fn bearer_only_session_is_not_empty() {
        let session = Session::with_bearer("token");
        assert!(!session.is_empty());
        assert_eq!(session.bearer(), Some("token"));
        assert_eq!(session.cookie_names().count(), 0);
    }

    #[test]
    fn sha256_hex_matches_the_standard_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn scrub_bytes_zeroes_the_buffer() {
        let mut buffer = *b"SENTINEL";
        scrub_bytes(&mut buffer);
        assert_eq!(buffer, [0; 8]);
    }

    #[test]
    fn owned_secret_debug_is_redacted() {
        let secret = SecretString::new("SENTINEL-REFRESH");
        assert_eq!(secret.expose_secret(), "SENTINEL-REFRESH");
        assert!(!format!("{secret:?}").contains("SENTINEL-REFRESH"));
    }
}
