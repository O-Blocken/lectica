//! Obtains `BrokerParameters` for MitID's pre-production core client.
//!
//! Supports two paths:
//! 1. Direct bootstrap against `pp.mitid.dk`'s administrative IdP
//!    (`/mitid-administrative-idp/v1/initialize`, optionally after following
//!    redirects from a `pp.mitid.dk` start URL to seed session cookies).
//! 2. Pre-bootstrapped `aux` (base64 JSON) or explicit `session_id` +
//!    `client_hash` obtained from any pre-production test broker.

use std::fmt;

use base64::{Engine as _, engine::general_purpose};
use mitid_auth::{
    broker::BrokerParameters,
    transport::{HttpMethod, HttpRequest, HttpTransport},
};
use serde::Deserialize;
use url::Url;

use crate::{
    error::ProbeError,
    guard::{GuardedTransport, validate_url},
};

const MAX_REDIRECTS: usize = 10;

/// How the probe obtains the initial MitID core-client session.
#[derive(Clone)]
pub enum BootstrapMode {
    /// Calls `POST {base_origin}/mitid-administrative-idp/v1/initialize`,
    /// optionally after following redirects from `start_url` on the same origin.
    DirectAdministrativeIdp { start_url: Option<Url> },
    /// Uses a caller-supplied base64-encoded `aux` JSON blob from a test broker.
    AuxBase64(String),
    /// Uses caller-supplied `authenticationSessionId` and hex `client_hash`.
    SessionAndHash {
        session_id: String,
        client_hash_hex: String,
    },
}

impl fmt::Debug for BootstrapMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirectAdministrativeIdp { start_url } => f
                .debug_struct("DirectAdministrativeIdp")
                .field("has_start_url", &start_url.is_some())
                .finish(),
            Self::AuxBase64(_) => f.write_str("AuxBase64([redacted])"),
            Self::SessionAndHash { .. } => f.write_str("SessionAndHash([redacted])"),
        }
    }
}

#[derive(Deserialize)]
struct InitializeResponse {
    aux: String,
}

/// Bootstraps [`BrokerParameters`] and verifies any returned `api_url` against
/// the transport's [`HostPolicy`](crate::guard::HostPolicy).
pub async fn bootstrap<T: HttpTransport + Sync>(
    transport: &GuardedTransport<T>,
    base_origin: &Url,
    mode: &BootstrapMode,
) -> Result<BrokerParameters, ProbeError> {
    let policy = transport.policy();
    validate_url(base_origin, policy)?;

    let params = match mode {
        BootstrapMode::DirectAdministrativeIdp { start_url } => {
            if let Some(url) = start_url {
                follow_guarded_redirects(transport, url).await?;
            }
            let init_url = base_origin
                .join("/mitid-administrative-idp/v1/initialize")
                .map_err(|_| ProbeError::Config("invalid base origin"))?;
            validate_url(&init_url, policy)?;

            let request = HttpRequest::new(
                "bootstrapping MitID pre-production session",
                HttpMethod::Post,
                init_url,
            );
            let response = transport.execute(request).await?;
            if !(200..300).contains(&response.status) {
                return Err(ProbeError::BootstrapHttp {
                    step: "initializing pre-production session",
                    status: response.status,
                });
            }
            let init: InitializeResponse =
                serde_json::from_slice(&response.body).map_err(|_| {
                    ProbeError::BootstrapSchema {
                        step: "initializing pre-production session",
                        field: "aux",
                    }
                })?;
            decode_aux_base64(&init.aux)?
        }
        BootstrapMode::AuxBase64(aux_b64) => decode_aux_base64(aux_b64)?,
        BootstrapMode::SessionAndHash {
            session_id,
            client_hash_hex,
        } => BrokerParameters::new(session_id.clone(), client_hash_hex.clone())?
            .with_api_base_url(base_origin.clone()),
    };

    if let Some(api_url) = params.api_base_url() {
        validate_url(api_url, policy)?;
    }

    let params = if params.api_base_url().is_none() {
        params.with_api_base_url(base_origin.clone())
    } else {
        params
    };

    Ok(params.with_request_origin(base_origin.clone()))
}

fn decode_aux_base64(aux_b64: &str) -> Result<BrokerParameters, ProbeError> {
    let trimmed = aux_b64.trim();
    let decoded = general_purpose::STANDARD
        .decode(trimmed)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(trimmed))
        .map_err(|_| ProbeError::BootstrapSchema {
            step: "decoding broker aux",
            field: "base64",
        })?;
    let value: serde_json::Value =
        serde_json::from_slice(&decoded).map_err(|_| ProbeError::BootstrapSchema {
            step: "decoding broker aux",
            field: "json",
        })?;
    Ok(BrokerParameters::from_aux(value)?)
}

async fn follow_guarded_redirects<T: HttpTransport + Sync>(
    transport: &GuardedTransport<T>,
    start_url: &Url,
) -> Result<(), ProbeError> {
    let policy = transport.policy();
    let mut current = start_url.clone();

    for _ in 0..MAX_REDIRECTS {
        validate_url(&current, policy)?;
        let request = HttpRequest::new(
            "loading pre-production start URL",
            HttpMethod::Get,
            current.clone(),
        )
        .with_header("Accept", "text/html,application/xhtml+xml,application/json");
        let response = transport.execute(request).await?;
        if (300..400).contains(&response.status) {
            let location = response
                .header("location")
                .ok_or(ProbeError::BootstrapSchema {
                    step: "following pre-production redirect",
                    field: "Location",
                })?;
            current = current
                .join(location)
                .map_err(|_| ProbeError::BootstrapSchema {
                    step: "following pre-production redirect",
                    field: "Location",
                })?;
            continue;
        }
        if (200..300).contains(&response.status) {
            return Ok(());
        }
        return Err(ProbeError::BootstrapHttp {
            step: "loading pre-production start URL",
            status: response.status,
        });
    }

    Err(ProbeError::BootstrapRedirectLimit)
}
