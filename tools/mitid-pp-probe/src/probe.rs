//! Drives `mitid-auth`'s public `MitIdClient` API through the complete MitID
//! core-client protocol against pre-production (or a loopback mock in tests).

use std::{
    fmt,
    time::{Duration, Instant},
};

use mitid_auth::{
    AppChallenge, MitIdClient, PollOutcome,
    transport::{HttpTransport, MitIdEndpoints},
};
use serde::Serialize;
use url::Url;

use crate::{
    bootstrap::{BootstrapMode, bootstrap},
    error::ProbeError,
    guard::{GuardedTransport, HostPolicy, StepTrace, validate_url},
    simulator::{SimulatorConfig, auto_approve},
};

/// End-to-end probe configuration. Sensitive values are omitted from [`Debug`].
#[derive(Clone)]
pub struct ProbeConfig {
    pub base_origin: Url,
    pub policy: HostPolicy,
    pub user_id: String,
    pub bootstrap: BootstrapMode,
    pub simulator: Option<SimulatorConfig>,
    pub poll_timeout: Duration,
    pub max_polls: u32,
}

impl fmt::Debug for ProbeConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProbeConfig")
            .field("base_host", &self.base_origin.host_str())
            .field("policy", &self.policy)
            .field("bootstrap", &self.bootstrap)
            .field("simulator", &self.simulator)
            .field("poll_timeout", &self.poll_timeout)
            .field("max_polls", &self.max_polls)
            .finish_non_exhaustive()
    }
}

/// Redacted, serialisable summary of a successful probe run.
#[derive(Clone, Debug, Serialize)]
pub struct ProbeReport {
    pub target_host: String,
    pub service_provider_name: Option<String>,
    pub observed_challenges: Vec<String>,
    pub poll_iterations: u32,
    pub simulator_approved: bool,
    pub authorization_code_received: bool,
    pub steps: Vec<StepTrace>,
}

/// Failure outcome carrying the redacted step trace collected up to the error.
#[derive(Debug)]
pub struct ProbeFailure {
    pub error: ProbeError,
    pub observed_challenges: Vec<String>,
    pub steps: Vec<StepTrace>,
}

/// Runs the full MitID core-client probe:
/// bootstrap -> session GET -> identity PUT -> `/next` (+ APP combination) ->
/// `init-auth` -> poll (with optional concurrent simulator auto-approval) ->
/// SRP `init`/`prove`/`verify` -> final `/next` -> `finalization`.
pub async fn run_probe<T>(transport: T, config: ProbeConfig) -> Result<ProbeReport, ProbeFailure>
where
    T: HttpTransport + Clone + Send + Sync + 'static,
{
    let guarded = GuardedTransport::new(transport, config.policy);
    let mut observed_challenges: Vec<String> = Vec::new();

    if let Err(error) = validate_url(&config.base_origin, config.policy) {
        return Err(ProbeFailure {
            error,
            observed_challenges,
            steps: guarded.traces(),
        });
    }

    let parameters = match bootstrap(&guarded, &config.base_origin, &config.bootstrap).await {
        Ok(params) => params,
        Err(error) => {
            return Err(ProbeFailure {
                error,
                observed_challenges,
                steps: guarded.traces(),
            });
        }
    };

    let api_origin = parameters
        .api_base_url()
        .cloned()
        .unwrap_or_else(|| config.base_origin.clone());
    if let Err(error) = validate_url(&api_origin, config.policy) {
        return Err(ProbeFailure {
            error,
            observed_challenges,
            steps: guarded.traces(),
        });
    }

    let endpoints = MitIdEndpoints::new(api_origin);
    let mut client = MitIdClient::with_endpoints(guarded.clone(), parameters, endpoints);

    let initial_challenge = match client.begin(&config.user_id).await {
        Ok(challenge) => challenge,
        Err(error) => {
            return Err(ProbeFailure {
                error: ProbeError::MitId(error),
                observed_challenges,
                steps: guarded.traces(),
            });
        }
    };
    record_challenge(&mut observed_challenges, &initial_challenge);

    let service_provider_name = client
        .service_provider()
        .map(|sp| sp.name().to_owned())
        .filter(|name| !name.is_empty());

    let simulator_handle = config.simulator.clone().map(|sim_cfg| {
        let sim_transport = guarded.clone();
        tokio::spawn(async move { auto_approve(&sim_transport, &sim_cfg).await })
    });

    let deadline = Instant::now() + config.poll_timeout;
    let mut poll_iterations = 0u32;

    loop {
        if poll_iterations >= config.max_polls || Instant::now() >= deadline {
            if let Some(handle) = simulator_handle {
                handle.abort();
            }
            return Err(ProbeFailure {
                error: ProbeError::PollTimeout,
                observed_challenges,
                steps: guarded.traces(),
            });
        }

        poll_iterations = poll_iterations.saturating_add(1);
        match client.poll().await {
            Ok(PollOutcome::Pending(pending)) => {
                record_challenge(&mut observed_challenges, &pending.challenge);
                if !pending.repoll_after.is_zero() {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        if let Some(handle) = simulator_handle {
                            handle.abort();
                        }
                        return Err(ProbeFailure {
                            error: ProbeError::PollTimeout,
                            observed_challenges,
                            steps: guarded.traces(),
                        });
                    }
                    tokio::time::sleep(pending.repoll_after.min(remaining)).await;
                }
            }
            Ok(PollOutcome::Approved) => break,
            Ok(PollOutcome::Rejected) => {
                if let Some(handle) = simulator_handle {
                    handle.abort();
                }
                return Err(ProbeFailure {
                    error: ProbeError::Rejected,
                    observed_challenges,
                    steps: guarded.traces(),
                });
            }
            Ok(PollOutcome::Expired) => {
                if let Some(handle) = simulator_handle {
                    handle.abort();
                }
                return Err(ProbeFailure {
                    error: ProbeError::Expired,
                    observed_challenges,
                    steps: guarded.traces(),
                });
            }
            Err(error) => {
                if let Some(handle) = simulator_handle {
                    handle.abort();
                }
                return Err(ProbeFailure {
                    error: ProbeError::MitId(error),
                    observed_challenges,
                    steps: guarded.traces(),
                });
            }
        }
    }

    let simulator_approved = if let Some(handle) = simulator_handle {
        match handle.await {
            Ok(Ok(_)) => true,
            Ok(Err(_)) | Err(_) => false,
        }
    } else {
        false
    };

    let auth_result = match client.finish().await {
        Ok(result) => result,
        Err(error) => {
            return Err(ProbeFailure {
                error: ProbeError::MitId(error),
                observed_challenges,
                steps: guarded.traces(),
            });
        }
    };

    if auth_result.authorization_code().is_empty() {
        return Err(ProbeFailure {
            error: ProbeError::EmptyAuthorizationCode,
            observed_challenges,
            steps: guarded.traces(),
        });
    }

    let target_host = config
        .base_origin
        .host_str()
        .unwrap_or("unknown")
        .to_owned();

    Ok(ProbeReport {
        target_host,
        service_provider_name,
        observed_challenges,
        poll_iterations,
        simulator_approved,
        authorization_code_received: true,
        steps: guarded.traces(),
    })
}

fn record_challenge(log: &mut Vec<String>, challenge: &AppChallenge) {
    let label = match challenge {
        AppChallenge::OpenApp => "open_app",
        AppChallenge::CodeApp(_) => "code_app",
        AppChallenge::Qr(_) => "qr",
        AppChallenge::AwaitingApproval => "awaiting_approval",
    };
    if log.last().map(String::as_str) != Some(label) {
        log.push(label.to_owned());
    }
}
