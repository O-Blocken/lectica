//! The [`Endpoint`] request descriptor: HTTP method + path template + typed query.
//!
//! The descriptor *type* lives here; concrete endpoint descriptors (the actual Studica paths
//! and JSON field names) are defined only under [`models`](crate::models).

use std::borrow::Cow;
use std::fmt;

use reqwest::Method;
use serde::Serialize;

/// A request description: HTTP method, path template and typed query parameters.
///
/// `name` is the path template (`"/things/{id}"`); it is the stable identifier used in
/// [`ApiError`](crate::ApiError) messages so that many concrete URLs aggregate to one line.
/// `path` is the concrete, already-rendered path (see [`render_path`]). Query values are
/// treated as secret: [`Debug`](fmt::Debug) never shows them.
#[derive(Clone)]
pub struct Endpoint<'a, Q: Serialize = ()> {
    name: &'static str,
    method: Method,
    path: Cow<'a, str>,
    query: Option<Q>,
}

impl<'a> Endpoint<'a, ()> {
    /// Creates an endpoint without query parameters.
    pub fn new(name: &'static str, method: Method, path: impl Into<Cow<'a, str>>) -> Self {
        Self {
            name,
            method,
            path: path.into(),
            query: None,
        }
    }
}

impl<'a, Q: Serialize> Endpoint<'a, Q> {
    /// Attaches typed query parameters, serialized to the URL query with `serde`.
    pub fn with_query<Q2: Serialize>(self, query: Q2) -> Endpoint<'a, Q2> {
        Endpoint {
            name: self.name,
            method: self.method,
            path: self.path,
            query: Some(query),
        }
    }

    /// The path template; the stable identifier used in error messages.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The HTTP method.
    pub fn method(&self) -> &Method {
        &self.method
    }

    /// The concrete request path (already rendered from the template).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The typed query parameters, if any.
    pub fn query(&self) -> Option<&Q> {
        self.query.as_ref()
    }
}

impl<Q: Serialize> fmt::Debug for Endpoint<'_, Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("name", &self.name)
            .field("method", &self.method)
            .field("path", &self.path)
            .field("query", &self.query.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Renders a path template like `"/things/{id}"`, substituting `{name}` placeholders with
/// percent-encoded values from `params`.
///
/// Unknown placeholders are left untouched: models code is unit-tested, and a leftover
/// placeholder surfaces as an HTTP 404 rather than a panic. Never place secrets in path
/// parameters — concrete paths appear in error messages and logs.
pub fn render_path(template: &str, params: &[(&str, &str)]) -> String {
    let mut path = template.to_string();
    for (key, value) in params {
        path = path.replace(&format!("{{{key}}}"), &encode_path_value(value));
    }
    path
}

/// Percent-encodes everything outside the URL unreserved set, so a value can never change the
/// structure of the path.
fn encode_path_value(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_path_substitutes_and_encodes() {
        // Literal template text is kept verbatim; only parameter values are percent-encoded,
        // so a value can never change the structure of the path.
        let rendered = render_path("/things/{id}/by/{name}", &[("id", "42"), ("name", "a/b c")]);
        assert_eq!(rendered, "/things/42/by/a%2Fb%20c");
    }

    #[test]
    fn render_path_keeps_unknown_placeholders() {
        assert_eq!(
            render_path("/things/{id}/{other}", &[("id", "7")]),
            "/things/7/{other}"
        );
    }

    #[test]
    fn debug_hides_query_values() {
        let endpoint = Endpoint::new("/things/{id}", Method::GET, "/things/7")
            .with_query(("code", "SENTINEL-QUERY-SECRET"));
        let rendered = format!("{endpoint:?}");
        assert!(rendered.contains("<redacted>"));
        assert!(!rendered.contains("SENTINEL-QUERY-SECRET"));
    }
}
