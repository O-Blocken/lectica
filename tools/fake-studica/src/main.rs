//! CLI entry point for the local fake Studica + MitID server.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use fake_studica::{
    control::set_app_stage,
    spawn_http_with_state, spawn_https_with_state,
    state::{AppStage, FakeConfig, SharedState},
};
use tokio::io::{AsyncBufReadExt, BufReader};

struct CliOptions {
    host: IpAddr,
    port: u16,
    tls: bool,
    tls_port: Option<u16>,
    cert_out: Option<PathBuf>,
    auto_approve_secs: Option<u64>,
    shift_dates_to_today: bool,
    bot_check: bool,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8080,
            tls: false,
            tls_port: None,
            cert_out: None,
            auto_approve_secs: Some(2),
            shift_dates_to_today: false,
            bot_check: false,
        }
    }
}

fn print_usage() {
    eprintln!(
        "Usage: fake-studica [OPTIONS]\n\
         \n\
         Options:\n\
           --port <PORT>            Loopback port to listen on (default: 8080)\n\
           --tls                    Serve self-signed HTTPS instead of plain HTTP\n\
           --tls-port <PORT>        Also serve self-signed HTTPS on a second port sharing state\n\
           --cert-out <PATH>        Write the generated self-signed PEM certificate to PATH\n\
           --approve-after <SECS>   Auto-approve MitID after SECS seconds (default: 2)\n\
           --manual                 Wait for keypress or POST /_fake/approve instead of auto-approving\n\
           --current-week           Shift fixture schedule dates so the first lesson falls today\n\
           --bot-check              Start with STIL security-check redirect armed\n\
           -h, --help               Show this help message"
    );
}

fn parse_args() -> Result<Option<CliOptions>, String> {
    let mut opts = CliOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return Ok(None);
            }
            "--port" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--port requires a value".to_owned())?;
                opts.port = val
                    .parse()
                    .map_err(|_| format!("invalid port number: {val}"))?;
            }
            "--tls" => {
                opts.tls = true;
            }
            "--tls-port" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--tls-port requires a value".to_owned())?;
                opts.tls_port = Some(
                    val.parse()
                        .map_err(|_| format!("invalid TLS port number: {val}"))?,
                );
            }
            "--cert-out" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--cert-out requires a path".to_owned())?;
                opts.cert_out = Some(PathBuf::from(val));
            }
            "--approve-after" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--approve-after requires seconds".to_owned())?;
                let secs: u64 = val
                    .parse()
                    .map_err(|_| format!("invalid --approve-after value: {val}"))?;
                opts.auto_approve_secs = Some(secs);
            }
            "--manual" => {
                opts.auto_approve_secs = None;
            }
            "--current-week" => {
                opts.shift_dates_to_today = true;
            }
            "--bot-check" => {
                opts.bot_check = true;
            }
            other => {
                return Err(format!("unknown option: {other}"));
            }
        }
    }
    Ok(Some(opts))
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let opts = match parse_args() {
        Ok(Some(opts)) => opts,
        Ok(None) => return ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            print_usage();
            return ExitCode::FAILURE;
        }
    };

    let config = FakeConfig {
        auto_approve_after: opts.auto_approve_secs.map(Duration::from_secs),
        shift_dates_to_today: opts.shift_dates_to_today,
        bot_check_armed: opts.bot_check,
        ..FakeConfig::default()
    };

    let state = match SharedState::new(config) {
        Ok(state) => state.with_initial_bot_check(),
        Err(err) => {
            eprintln!("failed to load anonymised fixtures: {err}");
            return ExitCode::FAILURE;
        }
    };

    let primary_addr = SocketAddr::new(opts.host, opts.port);
    let primary = if opts.tls {
        match spawn_https_with_state(primary_addr, state.clone()).await {
            Ok(server) => server,
            Err(err) => {
                eprintln!("failed to start HTTPS server: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        match spawn_http_with_state(primary_addr, state.clone()).await {
            Ok(server) => server,
            Err(err) => {
                eprintln!("failed to start HTTP server: {err}");
                return ExitCode::FAILURE;
            }
        }
    };

    let secondary = if let Some(tls_port) = opts.tls_port {
        let tls_addr = SocketAddr::new(opts.host, tls_port);
        match spawn_https_with_state(tls_addr, state.clone()).await {
            Ok(server) => Some(server),
            Err(err) => {
                eprintln!("failed to start secondary HTTPS server: {err}");
                primary.shutdown().await;
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };

    let cert_pem = primary
        .cert_pem
        .as_deref()
        .or_else(|| secondary.as_ref().and_then(|s| s.cert_pem.as_deref()));
    if let (Some(path), Some(pem)) = (&opts.cert_out, cert_pem) {
        if let Err(err) = std::fs::write(path, pem) {
            eprintln!("failed to write certificate to {}: {err}", path.display());
            if let Some(sec) = secondary {
                sec.shutdown().await;
            }
            primary.shutdown().await;
            return ExitCode::FAILURE;
        }
        eprintln!("Wrote self-signed certificate to {}", path.display());
    }

    let scheme = if opts.tls { "https" } else { "http" };
    eprintln!("fake-studica listening on {scheme}://{}", primary.addr);
    if let Some(sec) = &secondary {
        eprintln!("fake-studica HTTPS also listening on https://{}", sec.addr);
    }
    eprintln!(
        "Controls (type key + Enter, or POST /_fake/...):\n\
         \x20 a = approve MitID   r = reject MitID   b = toggle STIL bot-check\n\
         \x20 c = cancel lesson   m = change room    t = shift time   + = add lesson\n\
         \x20 x = expire refresh tokens              q = quit"
    );

    let mut stdin_lines = BufReader::new(tokio::io::stdin()).lines();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                eprintln!("shutting down...");
                break;
            }
            line = stdin_lines.next_line() => {
                match line {
                    Ok(Some(cmd)) => {
                        if handle_command(&state, cmd.trim()) {
                            break;
                        }
                    }
                    Ok(None) => {
                        // Non-interactive stdin (EOF); keep running until Ctrl+C.
                        let _ = tokio::signal::ctrl_c().await;
                        break;
                    }
                    Err(_) => break,
                }
            }
        }
    }

    if let Some(sec) = secondary {
        sec.shutdown().await;
    }
    primary.shutdown().await;
    ExitCode::SUCCESS
}

fn handle_command(state: &SharedState, cmd: &str) -> bool {
    match cmd {
        "a" | "approve" => match set_app_stage(state, None, AppStage::Approved) {
            Ok(()) => eprintln!("[fake] approved pending MitID session"),
            Err(msg) => eprintln!("[fake] approve: {msg}"),
        },
        "r" | "reject" => match set_app_stage(state, None, AppStage::Rejected) {
            Ok(()) => eprintln!("[fake] rejected pending MitID session"),
            Err(msg) => eprintln!("[fake] reject: {msg}"),
        },
        "c" | "cancel" => apply_mutation(state, "cancel"),
        "m" | "room" => apply_mutation(state, "room"),
        "t" | "time" => apply_mutation(state, "time"),
        "+" | "add" => apply_mutation(state, "add"),
        "b" | "bot-check" => {
            if let Ok(mut guard) = state.inner.lock() {
                guard.bot_check_armed = !guard.bot_check_armed;
                eprintln!("[fake] STIL bot-check armed = {}", guard.bot_check_armed);
            }
        }
        "x" | "expire" => {
            if let Ok(mut guard) = state.inner.lock() {
                guard.access_tokens.clear();
                for record in guard.refresh_tokens.values_mut() {
                    record.valid = false;
                }
                eprintln!("[fake] expired all access and refresh tokens");
            }
        }
        "q" | "quit" => return true,
        "" => {}
        other => eprintln!("[fake] unknown command: {other}"),
    }
    false
}

fn apply_mutation(state: &SharedState, kind: &str) {
    if let Ok(mut guard) = state.inner.lock() {
        match guard.studica.mutate(kind) {
            Ok(report) => eprintln!("[fake] schedule mutated: {report}"),
            Err(msg) => eprintln!("[fake] mutate({kind}): {msg}"),
        }
    }
}
