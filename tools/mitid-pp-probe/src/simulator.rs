//! MitID pre-production Code App Simulator auto-approver.
//!
//! Uses only the unauthenticated simulator endpoints under
//! `/mitid-test-api/v4/identities/{uuid}/authenticators/code-app/...`
//! (no OAuth client secrets are embedded or required). The caller supplies the
//! fictitious test identity UUID and simulator authenticator ID via env vars.

use std::{
    fmt,
    time::{Duration, Instant},
};

use mitid_auth::transport::{HttpMethod, HttpRequest, HttpTransport};
use serde::Deserialize;
use serde_json::json;
use url::Url;

use crate::{
    error::ProbeError,
    guard::{GuardedTransport, validate_url},
};

/// Standard PIN used by MitID's pre-production Code App Simulator.
pub const DEFAULT_SIMULATOR_PIN: &str = "112233";

/// Configuration for auto-approving a pending transaction via the simulator.
/// Identifiers and PIN are redacted from [`Debug`].
#[derive(Clone)]
pub struct SimulatorConfig {
    pub base_origin: Url,
    pub identity_id: String,
    pub authenticator_id: String,
    pub pin: String,
    pub poll_interval: Duration,
    pub timeout: Duration,
}

impl fmt::Debug for SimulatorConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimulatorConfig")
            .field("base_host", &self.base_origin.host_str())
            .field("poll_interval", &self.poll_interval)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulatorOutcome {
    pub attempts: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthKeyResponse {
    auth_key: String,
    timestamp: String,
}

#[derive(Deserialize)]
struct PullMessage {
    #[serde(default)]
    datagram: Option<String>,
    #[serde(default)]
    msg: Option<String>,
}

#[derive(Deserialize)]
struct PullResponse {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    ticket: Option<String>,
    #[serde(default)]
    msg: Option<PullMessage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PerformAuthResponse {
    response: String,
    signed_response: String,
}

/// Polls the pre-production Code App Simulator until a pending transaction
/// appears, then signs and confirms it.
pub async fn auto_approve<T: HttpTransport + Sync>(
    transport: &GuardedTransport<T>,
    config: &SimulatorConfig,
) -> Result<SimulatorOutcome, ProbeError> {
    let policy = transport.policy();
    validate_url(&config.base_origin, policy)?;

    let deadline = Instant::now() + config.timeout;
    let mut attempts = 0u32;

    loop {
        attempts = attempts.saturating_add(1);
        let auth_key = fetch_auth_key(transport, config).await?;
        let pull_url = simulator_url(
            &config.base_origin,
            &config.identity_id,
            &[&config.authenticator_id, "simulator-notifier", "pull"],
        )?;
        validate_url(&pull_url, policy)?;

        let pull_req = HttpRequest::new(
            "polling simulator for pending transaction",
            HttpMethod::Post,
            pull_url,
        )
        .with_json(json!({
            "authkey": auth_key.auth_key,
            "timestamp": auth_key.timestamp,
        }));
        let pull_resp = transport.execute(pull_req).await?;
        if !(200..300).contains(&pull_resp.status) {
            return Err(ProbeError::SimulatorHttp {
                step: "polling simulator",
                status: pull_resp.status,
            });
        }
        let pull: PullResponse =
            serde_json::from_slice(&pull_resp.body).map_err(|_| ProbeError::SimulatorSchema {
                step: "polling simulator",
                field: "pull response",
            })?;

        let not_found = pull.status.as_deref() == Some("NOTFOUND");
        let Some(ticket) = pull.ticket.filter(|t| !t.is_empty()).filter(|_| !not_found) else {
            if Instant::now() >= deadline {
                return Err(ProbeError::SimulatorTimeout);
            }
            tokio::time::sleep(config.poll_interval).await;
            continue;
        };

        let confirm_url = simulator_url(
            &config.base_origin,
            &config.identity_id,
            &[&config.authenticator_id, "simulator-notifier", "confirm"],
        )?;
        validate_url(&confirm_url, policy)?;

        let (confirm_payload, confirm_key) =
            match pull.msg.and_then(|m| Some((m.datagram?, m.msg?))) {
                Some((datagram, msg)) => {
                    let perform_url = simulator_url(
                        &config.base_origin,
                        &config.identity_id,
                        &[
                            &config.authenticator_id,
                            "simulator-notifier",
                            "perform-auth",
                        ],
                    )?;
                    validate_url(&perform_url, policy)?;

                    let perform_req = HttpRequest::new(
                        "signing transaction in simulator",
                        HttpMethod::Post,
                        perform_url,
                    )
                    .with_json(json!({
                        "pIN": config.pin,
                        "datagram": datagram,
                        "msg": msg,
                        "ticket": ticket,
                    }));
                    let perform_resp = transport.execute(perform_req).await?;
                    if !(200..300).contains(&perform_resp.status) {
                        return Err(ProbeError::SimulatorHttp {
                            step: "signing transaction in simulator",
                            status: perform_resp.status,
                        });
                    }
                    let signed: PerformAuthResponse = serde_json::from_slice(&perform_resp.body)
                        .map_err(|_| ProbeError::SimulatorSchema {
                            step: "signing transaction in simulator",
                            field: "response/signedResponse",
                        })?;

                    let fresh_key = fetch_auth_key(transport, config).await?;
                    (
                        json!({
                            "response": signed.response,
                            "responseSignature": signed.signed_response,
                        }),
                        fresh_key,
                    )
                }
                None => (json!({}), auth_key),
            };

        let confirm_req = HttpRequest::new(
            "confirming transaction in simulator",
            HttpMethod::Post,
            confirm_url,
        )
        .with_json(json!({
            "ticket": ticket,
            "confirmed": true,
            "payload": confirm_payload,
            "authKey": confirm_key.auth_key,
            "timestamp": confirm_key.timestamp,
        }));
        let confirm_resp = transport.execute(confirm_req).await?;
        if !(200..300).contains(&confirm_resp.status) {
            return Err(ProbeError::SimulatorHttp {
                step: "confirming transaction in simulator",
                status: confirm_resp.status,
            });
        }

        return Ok(SimulatorOutcome { attempts });
    }
}

async fn fetch_auth_key<T: HttpTransport + Sync>(
    transport: &GuardedTransport<T>,
    config: &SimulatorConfig,
) -> Result<AuthKeyResponse, ProbeError> {
    let url = simulator_url(
        &config.base_origin,
        &config.identity_id,
        &["simulator", &config.authenticator_id, "auth-key"],
    )?;
    validate_url(&url, transport.policy())?;

    let req = HttpRequest::new("fetching simulator auth key", HttpMethod::Get, url);
    let resp = transport.execute(req).await?;
    if !(200..300).contains(&resp.status) {
        return Err(ProbeError::SimulatorHttp {
            step: "fetching simulator auth key",
            status: resp.status,
        });
    }
    serde_json::from_slice(&resp.body).map_err(|_| ProbeError::SimulatorSchema {
        step: "fetching simulator auth key",
        field: "authKey/timestamp",
    })
}

fn simulator_url(base_origin: &Url, identity_id: &str, tail: &[&str]) -> Result<Url, ProbeError> {
    let mut url = base_origin
        .join("/mitid-test-api/v4/identities/")
        .map_err(|_| ProbeError::Config("invalid simulator base origin"))?;
    let mut segments = url
        .path_segments_mut()
        .map_err(|_| ProbeError::Config("invalid simulator base origin"))?;
    segments.pop_if_empty();
    segments.push(identity_id);
    segments.push("authenticators");
    segments.push("code-app");
    for seg in tail {
        segments.push(seg);
    }
    drop(segments);
    Ok(url)
}
