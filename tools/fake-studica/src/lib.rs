//! Local fake of the Studica login chain (KMD OAuth2, KMD SAML idpproxy, Unilogin broker,
//! NemLog-in, MitID core + code-app with real SRP-6a / flow-value proof / AES-GCM verify)
//! and Studica schedule API, backed by the anonymised JSON in `fixtures/`.

pub mod chain;
pub mod control;
pub mod mitid;
pub mod srp;
pub mod state;
pub mod studica;
pub mod teams;
pub mod tls;

use std::net::SocketAddr;

use axum::{
    Router,
    extract::Request,
    routing::{get, post, put},
};
use hyper::body::Incoming;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::conn::auto::Builder as AutoBuilder,
};
use thiserror::Error;
use tokio::{net::TcpListener, sync::watch, task::JoinHandle};
use tower::Service;

use crate::{
    state::{FakeConfig, SharedState},
    tls::{SelfSignedTls, TlsError},
};

#[derive(Debug, Error)]
pub enum ServerError {
    #[error("failed to load anonymised fixtures: {0}")]
    Fixtures(#[from] serde_json::Error),
    #[error("failed to bind TCP listener: {0}")]
    Bind(#[from] std::io::Error),
    #[error(transparent)]
    Tls(#[from] TlsError),
}

/// Builds the Axum router serving the full login chain, Studica API, and `/_fake/*` controls.
pub fn build_router(state: SharedState) -> Router {
    Router::new()
        // KMD OAuth2 & SAML
        .route("/adfs/oauth2/authorize/", get(chain::kmd_authorize))
        .route("/adfs/oauth2/token/", post(chain::kmd_token))
        .route("/adfs/ls/", post(chain::kmd_adfs_ls))
        .route(
            "/saml/v1.0/ServiceProviderInitiatedLogin/unilogin-idp-prod",
            get(chain::kmd_idpproxy_sp_login),
        )
        .route(
            "/saml/v1.0/IdentityProviderLoginResponse/unilogin-idp-prod",
            post(chain::kmd_idpproxy_response),
        )
        // Unilogin broker
        .route(
            "/auth/realms/broker/protocol/saml-stil",
            get(chain::unilogin_select_idp),
        )
        .route(
            "/auth/realms/broker/login-actions/authenticate",
            post(chain::unilogin_authenticate),
        )
        .route(
            "/auth/realms/broker/broker/nemlogin3/login",
            get(chain::unilogin_broker_login),
        )
        .route(
            "/auth/realms/broker/broker/nemlogin3/endpoint",
            post(chain::unilogin_broker_endpoint),
        )
        .route(
            "/auth/realms/broker/login-actions/post-broker-login",
            get(chain::unilogin_post_broker_get).post(chain::unilogin_post_broker_post),
        )
        .route(
            "/auth/realms/broker/broker/after-post-broker-login",
            get(chain::unilogin_after_post_broker),
        )
        // NemLog-in
        .route("/idp/saml/3.0/", get(chain::nemlogin_saml))
        .route(
            "/login/mitid",
            get(chain::nemlogin_page).post(chain::nemlogin_complete),
        )
        .route("/login/mitid/initialize", post(chain::nemlogin_initialize))
        // MitID core + code-app + state notifier
        .route(
            "/mitid-core-client-backend/v1/authentication-sessions/{auth_session_id}",
            get(mitid::get_session).put(mitid::identify_user),
        )
        .route(
            "/mitid-core-client-backend/v2/authentication-sessions/{auth_session_id}/next",
            post(mitid::next_step),
        )
        .route(
            "/mitid-core-client-backend/v1/authentication-sessions/{finalization_id}/finalization",
            put(mitid::finalization),
        )
        .route(
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/init-auth",
            post(mitid::init_auth),
        )
        .route(
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/init",
            post(mitid::srp_init),
        )
        .route(
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/prove",
            post(mitid::srp_prove),
        )
        .route(
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticator_session_id}/verify",
            post(mitid::srp_verify),
        )
        .route("/mitid-code-app-state-notifier/poll", post(mitid::poll))
        // Studica API
        .route(
            "/api-permission-management/AvailableSchools",
            get(studica::available_schools),
        )
        .route(
            "/api-permission-management/AuthorizationClaims",
            get(studica::authorization_claims),
        )
        .route(
            "/api-students/StudentProfileForStudent",
            get(studica::student_profile),
        )
        .route("/api-programmes/SessionPlan", get(studica::session_plan))
        .route(
            "/api-school-administration/EmployeeNames",
            post(studica::employee_names),
        )
        .route(
            "/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes",
            post(studica::school_hour_entry_times),
        )
        .route(
            "/api-school-administration/RoomDesignations",
            get(studica::room_designations),
        )
        .route(
            "/api-school-administration/CalendarEventsPlan",
            get(studica::calendar_events_plan),
        )
        .route(
            "/api-xprs-basis/PublishedExamsForStudent",
            get(studica::published_exams_for_student),
        )
        // Microsoft Entra device-code flow and the Teams web app/API
        .route(
            "/{tenant}/oauth2/v2.0/devicecode",
            post(teams::device_code),
        )
        .route("/{tenant}/oauth2/v2.0/token", post(teams::token))
        .route("/index.html", get(teams::app_index))
        .route("/main.fake123.bundle.js", get(teams::app_bundle))
        .route("/api/{function_name}", post(teams::api))
        // Local control endpoints
        .route("/_fake/approve", post(control::approve))
        .route("/_fake/reject", post(control::reject))
        .route("/_fake/mutate", post(control::mutate))
        .route("/_fake/bot-check", post(control::bot_check))
        .route("/_fake/expire-tokens", post(control::expire_tokens))
        .route("/_fake/microsoft/{action}", post(teams::control))
        .with_state(state)
}

/// Handle to a running loopback server (plain HTTP or self-signed HTTPS).
pub struct RunningServer {
    pub addr: SocketAddr,
    pub state: SharedState,
    pub cert_pem: Option<String>,
    shutdown_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl RunningServer {
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.task.await;
    }
}

/// Spawns a plain-HTTP listener on `bind_addr` using a newly created `SharedState`.
pub async fn spawn_http(
    bind_addr: SocketAddr,
    config: FakeConfig,
) -> Result<RunningServer, ServerError> {
    let state = SharedState::new(config)?.with_initial_bot_check();
    spawn_http_with_state(bind_addr, state).await
}

/// Spawns a plain-HTTP listener on `bind_addr` sharing an existing `SharedState`.
pub async fn spawn_http_with_state(
    bind_addr: SocketAddr,
    state: SharedState,
) -> Result<RunningServer, ServerError> {
    let listener = TcpListener::bind(bind_addr).await?;
    let addr = listener.local_addr()?;
    let router = build_router(state.clone());
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.changed().await;
            })
            .await;
    });

    Ok(RunningServer {
        addr,
        state,
        cert_pem: None,
        shutdown_tx,
        task,
    })
}

/// Spawns a self-signed HTTPS listener on `bind_addr` using a newly created `SharedState`.
pub async fn spawn_https(
    bind_addr: SocketAddr,
    config: FakeConfig,
) -> Result<RunningServer, ServerError> {
    let state = SharedState::new(config)?.with_initial_bot_check();
    spawn_https_with_state(bind_addr, state).await
}

/// Spawns a self-signed HTTPS listener on `bind_addr` sharing an existing `SharedState`.
pub async fn spawn_https_with_state(
    bind_addr: SocketAddr,
    state: SharedState,
) -> Result<RunningServer, ServerError> {
    let tls = SelfSignedTls::generate()?;
    let cert_pem = tls.cert_pem;
    let acceptor = tls.acceptor;
    let listener = TcpListener::bind(bind_addr).await?;
    let addr = listener.local_addr()?;
    let router = build_router(state.clone());
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    let task = tokio::spawn(async move {
        loop {
            let accept_res = tokio::select! {
                _ = shutdown_rx.changed() => break,
                res = listener.accept() => res,
            };
            let Ok((tcp_stream, _peer)) = accept_res else {
                continue;
            };
            let acceptor = acceptor.clone();
            let router = router.clone();
            tokio::spawn(async move {
                let Ok(tls_stream) = acceptor.accept(tcp_stream).await else {
                    return;
                };
                let io = TokioIo::new(tls_stream);
                let service = hyper::service::service_fn(move |req: Request<Incoming>| {
                    let mut router = router.clone();
                    let req = req.map(axum::body::Body::new);
                    async move { router.call(req).await }
                });
                let _ = AutoBuilder::new(TokioExecutor::new())
                    .serve_connection(io, service)
                    .await;
            });
        }
    });

    Ok(RunningServer {
        addr,
        state,
        cert_pem: Some(cert_pem),
        shutdown_tx,
        task,
    })
}
