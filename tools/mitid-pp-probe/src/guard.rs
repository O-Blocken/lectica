//! Host-allowlist guard and redacted step-tracing wrapper around `HttpTransport`.
//!
//! In live CLI runs, [`HostPolicy::PreprodOnly`] guarantees that neither the
//! bootstrapper, the MitID core client, nor the test simulator can ever send a
//! request to production MitID (`www.mitid.dk`, `mitid.dk`) or any other host.

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use mitid_auth::transport::{
    HttpMethod, HttpRequest, HttpResponse, HttpTransport, TransportError, TransportErrorKind,
};
use serde::Serialize;
use url::Url;

use crate::error::ProbeError;

/// Hostname of MitID's public pre-production test environment.
pub const PREPROD_HOST: &str = "pp.mitid.dk";

/// Canonical origin for MitID's public pre-production test environment.
pub const PREPROD_ORIGIN: &str = "https://pp.mitid.dk";

/// Controls which origins the transport is allowed to contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostPolicy {
    /// Only `https://pp.mitid.dk` (default port 443, no userinfo).
    PreprodOnly,
    /// Only loopback addresses (`127.0.0.1`, `localhost`, `[::1]`) for offline tests.
    LoopbackOnly,
}

impl HostPolicy {
    pub fn description(self) -> &'static str {
        match self {
            Self::PreprodOnly => "https://pp.mitid.dk",
            Self::LoopbackOnly => "loopback (127.0.0.1/localhost/::1)",
        }
    }
}

/// Validates that `url` complies with `policy` and has no embedded credentials.
pub fn validate_url(url: &Url, policy: HostPolicy) -> Result<(), ProbeError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProbeError::DisallowedOrigin {
            expected: policy.description(),
        });
    }

    match policy {
        HostPolicy::PreprodOnly => {
            let valid_scheme = url.scheme() == "https";
            let valid_port = url.port().is_none() || url.port() == Some(443);
            let valid_host = url
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case(PREPROD_HOST));
            if valid_scheme && valid_port && valid_host {
                Ok(())
            } else {
                Err(ProbeError::DisallowedOrigin {
                    expected: policy.description(),
                })
            }
        }
        HostPolicy::LoopbackOnly => {
            let valid_scheme = matches!(url.scheme(), "http" | "https");
            let valid_host = url.host_str().is_some_and(|host| {
                host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"
            });
            if valid_scheme && valid_host {
                Ok(())
            } else {
                Err(ProbeError::DisallowedOrigin {
                    expected: policy.description(),
                })
            }
        }
    }
}

/// Redacted record of a single HTTP request/response made during the probe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepTrace {
    pub step: String,
    pub method: String,
    pub path_template: String,
    pub status: u16,
    pub elapsed_ms: u64,
}

/// Replaces opaque session, identity, and authenticator path segments with `{id}`
/// so traces can be logged or shared in drift reports without leaking identifiers.
pub fn redact_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut prev: Option<&str> = None;

    for segment in path.split('/') {
        if !out.is_empty() || path.starts_with('/') {
            if !out.is_empty() {
                out.push('/');
            } else if segment.is_empty() {
                continue;
            } else {
                out.push('/');
            }
        }

        let should_redact = matches!(
            prev,
            Some("authentication-sessions" | "web" | "identities" | "simulator" | "code-app")
        ) && !matches!(
            segment,
            "" | "next"
                | "finalization"
                | "init-auth"
                | "init"
                | "prove"
                | "verify"
                | "authenticators"
                | "simulator"
                | "simulator-notifier"
                | "auth-key"
                | "pull"
                | "perform-auth"
                | "confirm"
        ) || looks_like_uuid(segment);

        if should_redact {
            out.push_str("{id}");
        } else {
            out.push_str(segment);
        }
        prev = Some(segment);
    }

    if out.is_empty() { "/".to_owned() } else { out }
}

fn looks_like_uuid(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}

fn method_label(method: HttpMethod) -> &'static str {
    match method {
        HttpMethod::Get => "GET",
        HttpMethod::Put => "PUT",
        HttpMethod::Post => "POST",
    }
}

/// Wraps any [`HttpTransport`] with a strict [`HostPolicy`] allowlist and
/// redacted step recording.
#[derive(Clone)]
pub struct GuardedTransport<T> {
    inner: T,
    policy: HostPolicy,
    traces: Arc<Mutex<Vec<StepTrace>>>,
}

impl<T> GuardedTransport<T> {
    pub fn new(inner: T, policy: HostPolicy) -> Self {
        Self {
            inner,
            policy,
            traces: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn policy(&self) -> HostPolicy {
        self.policy
    }

    pub fn traces(&self) -> Vec<StepTrace> {
        self.traces
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl<T: HttpTransport + Sync> HttpTransport for GuardedTransport<T> {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        if validate_url(&request.url, self.policy).is_err() {
            return Err(TransportError::new(request.step, TransportErrorKind::Other));
        }

        let step = request.step.to_owned();
        let method = method_label(request.method).to_owned();
        let path_template = redact_path(request.url.path());
        let started = Instant::now();

        let response = self.inner.execute(request).await?;
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

        if let Ok(mut guard) = self.traces.lock() {
            guard.push(StepTrace {
                step,
                method,
                path_template,
                status: response.status,
                elapsed_ms,
            });
        }

        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprod_policy_allows_only_https_pp_mitid_dk() {
        assert!(
            validate_url(
                &Url::parse("https://pp.mitid.dk/mitid-core-client-backend/v1/").unwrap(),
                HostPolicy::PreprodOnly,
            )
            .is_ok()
        );
        assert!(
            validate_url(
                &Url::parse("https://PP.MITID.DK:443/path").unwrap(),
                HostPolicy::PreprodOnly,
            )
            .is_ok()
        );

        let rejected = [
            "https://www.mitid.dk/mitid-core-client-backend/v1/",
            "https://mitid.dk/",
            "http://pp.mitid.dk/",
            "https://pp.mitid.dk:8443/",
            "https://pp.mitid.dk.evil.example/",
            "https://nemlog-in.mitid.dk/login/mitid",
            "https://app.studica.dk/",
            "https://identity.kmd.dk/",
            "https://broker.unilogin.dk/",
            "http://127.0.0.1:8080/",
        ];
        for raw in rejected {
            let url = Url::parse(raw).unwrap();
            assert!(
                validate_url(&url, HostPolicy::PreprodOnly).is_err(),
                "expected PreprodOnly to reject {raw}"
            );
        }

        // Embedded credentials are refused even on the allowed host. The URL is assembled
        // from parts so no email-shaped literal lands in the source tree.
        let mut userinfo = Url::parse(PREPROD_ORIGIN).unwrap();
        userinfo.set_username("user").unwrap();
        userinfo.set_password(Some("secret")).unwrap();
        assert!(validate_url(&userinfo, HostPolicy::PreprodOnly).is_err());

        let mut username_only = Url::parse(PREPROD_ORIGIN).unwrap();
        username_only.set_username("user").unwrap();
        assert!(validate_url(&username_only, HostPolicy::PreprodOnly).is_err());
        let mut password_only = Url::parse(PREPROD_ORIGIN).unwrap();
        password_only.set_password(Some("secret")).unwrap();
        assert!(validate_url(&password_only, HostPolicy::PreprodOnly).is_err());
    }

    #[test]
    fn disallowed_origin_errors_name_the_allowed_origin() {
        let url = Url::parse("https://www.mitid.dk/").unwrap();
        let preprod = validate_url(&url, HostPolicy::PreprodOnly).unwrap_err();
        assert!(preprod.to_string().contains("https://pp.mitid.dk"));
        let loopback = validate_url(&url, HostPolicy::LoopbackOnly).unwrap_err();
        assert!(loopback.to_string().contains("loopback"));
    }

    #[test]
    fn loopback_policy_allows_only_local_hosts() {
        assert!(
            validate_url(
                &Url::parse("http://127.0.0.1:12345/test").unwrap(),
                HostPolicy::LoopbackOnly,
            )
            .is_ok()
        );
        assert!(
            validate_url(
                &Url::parse("http://localhost:8080/test").unwrap(),
                HostPolicy::LoopbackOnly,
            )
            .is_ok()
        );
        assert!(
            validate_url(
                &Url::parse("https://pp.mitid.dk/").unwrap(),
                HostPolicy::LoopbackOnly,
            )
            .is_err()
        );
    }

    #[test]
    fn redact_path_masks_session_and_identity_ids() {
        assert_eq!(
            redact_path(
                "/mitid-core-client-backend/v2/authentication-sessions/123e4567-e89b-12d3-a456-426614174000/next"
            ),
            "/mitid-core-client-backend/v2/authentication-sessions/{id}/next"
        );
        assert_eq!(
            redact_path("/mitid-code-app-auth/v1/authenticator-sessions/web/sess-secret-1/prove"),
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{id}/prove"
        );
        assert_eq!(
            redact_path(
                "/mitid-test-api/v4/identities/123e4567-e89b-12d3-a456-426614174000/authenticators/code-app/auth-99/simulator-notifier/pull"
            ),
            "/mitid-test-api/v4/identities/{id}/authenticators/code-app/{id}/simulator-notifier/pull"
        );
        assert_eq!(
            redact_path("/mitid-administrative-idp/v1/initialize"),
            "/mitid-administrative-idp/v1/initialize"
        );
    }

    #[test]
    fn redact_path_masks_uuids_anywhere_but_only_well_formed_ones() {
        assert_eq!(
            redact_path("/other/123e4567-e89b-12d3-a456-426614174000/tail"),
            "/other/{id}/tail"
        );
        for kept in [
            // Hex without the UUID shape.
            "/other/deadbeef/tail",
            // 36 characters with the dashes in the wrong places.
            "/other/123e4567e-89b-12d3-a456-426614174000/tail",
            // UUID shape with a non-hex character.
            "/other/123e4567-e89b-12d3-a456-42661417400g/tail",
        ] {
            assert_eq!(redact_path(kept), kept);
        }
    }
}
