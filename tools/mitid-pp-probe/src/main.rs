//! CLI entry point for `mitid-pp-probe`.
//!
//! Strictly opt-in: requires `MITID_PP_USER_ID` from the environment and is
//! hard-pinned to `https://pp.mitid.dk` (`HostPolicy::PreprodOnly`).

use std::{env, process::ExitCode, time::Duration};

use mitid_auth::ReqwestTransport;
use mitid_pp_probe::{
    bootstrap::BootstrapMode,
    error::ProbeError,
    guard::{HostPolicy, PREPROD_ORIGIN, StepTrace, validate_url},
    probe::{ProbeConfig, run_probe},
    simulator::{DEFAULT_SIMULATOR_PIN, SimulatorConfig},
};
use serde::Serialize;
use url::Url;

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const DEFAULT_MAX_POLLS: u32 = 300;
const SIMULATOR_POLL_INTERVAL: Duration = Duration::from_secs(2);

struct CliOptions {
    show_help: bool,
    no_approve: bool,
    json: bool,
    timeout_secs: u64,
}

#[derive(Serialize)]
struct FailureJson {
    ok: bool,
    error: String,
    observed_challenges: Vec<String>,
    steps: Vec<StepTrace>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let options = match parse_args(env::args().skip(1)) {
        Ok(opts) => opts,
        Err(msg) => {
            eprintln!("error: {msg}\n");
            print_usage();
            return ExitCode::from(2);
        }
    };

    if options.show_help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let config = match build_config(&options) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("error: {err}\n");
            print_usage();
            return ExitCode::from(2);
        }
    };

    let transport = match ReqwestTransport::new() {
        Ok(transport) => transport,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    match run_probe(transport, config).await {
        Ok(report) => {
            if options.json {
                match serde_json::to_string_pretty(&report) {
                    Ok(text) => println!("{text}"),
                    Err(_) => {
                        eprintln!("error: failed to serialize report");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                println!("PASS: MitID pre-production core-client flow completed");
                println!("  target: {}", report.target_host);
                if let Some(sp) = &report.service_provider_name {
                    println!("  service_provider: {sp}");
                }
                println!("  challenges: {}", report.observed_challenges.join(" -> "));
                println!("  poll_iterations: {}", report.poll_iterations);
                println!("  simulator_approved: {}", report.simulator_approved);
                println!(
                    "  authorization_code_received: {}",
                    report.authorization_code_received
                );
                print_steps(&report.steps);
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            if options.json {
                let payload = FailureJson {
                    ok: false,
                    error: failure.error.to_string(),
                    observed_challenges: failure.observed_challenges,
                    steps: failure.steps,
                };
                if let Ok(text) = serde_json::to_string_pretty(&payload) {
                    println!("{text}");
                }
            } else {
                eprintln!("FAIL: {}", failure.error);
                if !failure.observed_challenges.is_empty() {
                    eprintln!("  challenges: {}", failure.observed_challenges.join(" -> "));
                }
                print_steps(&failure.steps);
            }
            ExitCode::FAILURE
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<CliOptions, String> {
    let mut opts = CliOptions {
        show_help: false,
        no_approve: false,
        json: false,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => opts.show_help = true,
            "--no-approve" => opts.no_approve = true,
            "--json" => opts.json = true,
            "--timeout" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "--timeout requires a value in seconds".to_owned())?;
                let secs = raw
                    .parse::<u64>()
                    .map_err(|_| "--timeout must be a positive integer".to_owned())?;
                if secs == 0 {
                    return Err("--timeout must be greater than zero".to_owned());
                }
                opts.timeout_secs = secs;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    Ok(opts)
}

fn build_config(options: &CliOptions) -> Result<ProbeConfig, ProbeError> {
    let base_origin = Url::parse(PREPROD_ORIGIN)
        .map_err(|_| ProbeError::Config("invalid pre-production origin"))?;
    let policy = HostPolicy::PreprodOnly;

    let user_id = non_empty_env("MITID_PP_USER_ID")
        .ok_or(ProbeError::Config("MITID_PP_USER_ID must be set"))?;

    let bootstrap = if let Some(aux_b64) = non_empty_env("MITID_PP_AUX_B64") {
        BootstrapMode::AuxBase64(aux_b64)
    } else if let (Some(session_id), Some(client_hash_hex)) = (
        non_empty_env("MITID_PP_SESSION_ID"),
        non_empty_env("MITID_PP_CLIENT_HASH"),
    ) {
        BootstrapMode::SessionAndHash {
            session_id,
            client_hash_hex,
        }
    } else if non_empty_env("MITID_PP_SESSION_ID").is_some()
        || non_empty_env("MITID_PP_CLIENT_HASH").is_some()
    {
        return Err(ProbeError::Config(
            "both MITID_PP_SESSION_ID and MITID_PP_CLIENT_HASH must be set together",
        ));
    } else {
        let start_url = match non_empty_env("MITID_PP_START_URL") {
            Some(raw) => {
                let parsed = Url::parse(&raw)
                    .map_err(|_| ProbeError::Config("MITID_PP_START_URL is not a valid URL"))?;
                validate_url(&parsed, policy)?;
                Some(parsed)
            }
            None => None,
        };
        BootstrapMode::DirectAdministrativeIdp { start_url }
    };

    let poll_timeout = Duration::from_secs(options.timeout_secs);

    let simulator = if options.no_approve {
        None
    } else {
        match (
            non_empty_env("MITID_PP_IDENTITY_ID"),
            non_empty_env("MITID_PP_AUTHENTICATOR_ID"),
        ) {
            (Some(identity_id), Some(authenticator_id)) => {
                let pin = non_empty_env("MITID_PP_SIMULATOR_PIN")
                    .unwrap_or_else(|| DEFAULT_SIMULATOR_PIN.to_owned());
                Some(SimulatorConfig {
                    base_origin: base_origin.clone(),
                    identity_id,
                    authenticator_id,
                    pin,
                    poll_interval: SIMULATOR_POLL_INTERVAL,
                    timeout: poll_timeout,
                })
            }
            (None, None) => None,
            _ => {
                return Err(ProbeError::Config(
                    "both MITID_PP_IDENTITY_ID and MITID_PP_AUTHENTICATOR_ID must be set for simulator auto-approval",
                ));
            }
        }
    };

    Ok(ProbeConfig {
        base_origin,
        policy,
        user_id,
        bootstrap,
        simulator,
        poll_timeout,
        max_polls: DEFAULT_MAX_POLLS,
    })
}

fn non_empty_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn print_steps(steps: &[StepTrace]) {
    if steps.is_empty() {
        return;
    }
    println!("  steps:");
    for (idx, step) in steps.iter().enumerate() {
        println!(
            "    {:>2}. {:>4} {:<68} -> {} ({} ms) [{}]",
            idx + 1,
            step.method,
            step.path_template,
            step.status,
            step.elapsed_ms,
            step.step
        );
    }
}

fn print_usage() {
    eprintln!(
        "\
mitid-pp-probe — Opt-in MitID pre-production protocol drift probe

Hard-pinned to https://pp.mitid.dk. Never contacts production MitID.
Use only fictitious test identities created at:
  https://pp.mitid.dk/test-tool/frontend/#/create-identity

USAGE:
  cargo run -p mitid-pp-probe -- [OPTIONS]

OPTIONS:
  --no-approve        Wait for manual approval in the MitID Test Tool simulator UI
  --json              Emit redacted JSON report to stdout
  --timeout <SECS>    Overall poll timeout in seconds (default: {DEFAULT_TIMEOUT_SECS})
  -h, --help          Show this help text

ENVIRONMENT VARIABLES:
  MITID_PP_USER_ID            (required) Fictitious test identity userId / Identity Claim
  MITID_PP_IDENTITY_ID        (optional) Test identity UUID for simulator auto-approval
  MITID_PP_AUTHENTICATOR_ID   (optional) Code App simulator authenticator ID
  MITID_PP_SIMULATOR_PIN      (optional) Simulator PIN (default: {DEFAULT_SIMULATOR_PIN})
  MITID_PP_AUX_B64            (optional) Pre-bootstrapped base64 aux JSON from a pp.mitid.dk broker
  MITID_PP_SESSION_ID         (optional) Pre-bootstrapped authenticationSessionId (with CLIENT_HASH)
  MITID_PP_CLIENT_HASH        (optional) Pre-bootstrapped hex client_hash (with SESSION_ID)
  MITID_PP_START_URL          (optional) pp.mitid.dk URL to GET before /mitid-administrative-idp/v1/initialize"
    );
}

#[cfg(test)]
mod tests {
    use super::parse_args;

    fn args(values: &[&str]) -> impl Iterator<Item = String> {
        values
            .iter()
            .map(|value| (*value).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn timeout_must_be_a_positive_number_of_seconds() {
        let options = parse_args(args(&["--timeout", "5", "--json"])).unwrap();
        assert_eq!(options.timeout_secs, 5);
        assert!(options.json);
        assert!(parse_args(args(&["--timeout", "0"])).is_err());
        assert!(parse_args(args(&["--timeout", "soon"])).is_err());
        assert!(parse_args(args(&["--timeout"])).is_err());
    }
}
