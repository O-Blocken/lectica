//! Caller-driven MitID app login state machine.

use std::{
    fmt,
    time::{Duration, Instant},
};

use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::{
    api::{self, AppSwitchLink, NextAuthenticator, NextResponse, RiskData},
    broker::{AuthorizationCode, BrokerParameters},
    crypto::{FlowValues, app_password, create_flow_value_proof, encrypt_response_signature},
    error::{MitIdError, SchemaError},
    qr::QrFrames,
    srp::SrpClient,
    transport::{HttpMethod, HttpRequest, HttpResponse, HttpTransport, MitIdEndpoints},
};

const REPOLL_UNCHANGED: Duration = Duration::from_millis(500);
/// First delay after a transient poll failure; it doubles per consecutive failure up to
/// [`POLL_RETRY_MAX_DELAY`].
const POLL_RETRY_DELAY: Duration = Duration::from_millis(250);
const POLL_RETRY_MAX_DELAY: Duration = Duration::from_secs(2);
/// Consecutive transient poll failures tolerated, about three minutes at the capped delay. A
/// phone cuts the network of an app in the background, which is where Lectica is while the user
/// approves in the MitID app; MitID keeps the approval until the next successful poll, so the
/// poll must outlast that gap rather than fail the sign-in.
const MAX_POLL_RETRIES: u8 = 90;
const APP_COMBINATION_PREFERENCE: [&str; 3] = ["S3", "S4", "L2"];

/// Service text retrieved from MitID. The same text is shown by the app so the
/// user can verify which relying party requested the login.
#[derive(Clone, Debug)]
pub struct ServiceProvider {
    name: String,
    reference_text_header: String,
    reference_text_body: String,
}

impl ServiceProvider {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn reference_text_header(&self) -> &str {
        &self.reference_text_header
    }

    pub fn reference_text_body(&self) -> &str {
        &self.reference_text_body
    }
}

/// A code shown by the desktop and entered in the MitID app instead of scanning QR.
pub struct CodeAppChallenge {
    code: String,
}

impl CodeAppChallenge {
    /// Construct a code-app challenge from the exact code supplied by MitID.
    ///
    /// This is public so callers can drive their UI with captured or scripted challenges. The
    /// code remains redacted in [`Debug`](fmt::Debug) output.
    pub fn new(code: impl Into<String>) -> Self {
        Self { code: code.into() }
    }

    pub fn code(&self) -> &str {
        &self.code
    }
}

impl Clone for CodeAppChallenge {
    fn clone(&self) -> Self {
        Self {
            code: self.code.clone(),
        }
    }
}

impl fmt::Debug for CodeAppChallenge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CodeAppChallenge([redacted])")
    }
}

/// What the caller should display while waiting for the app.
#[derive(Clone)]
pub enum AppChallenge {
    OpenApp,
    CodeApp(CodeAppChallenge),
    Qr(QrFrames),
    AwaitingApproval,
}

impl fmt::Debug for AppChallenge {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenApp => formatter.write_str("OpenApp"),
            Self::CodeApp(challenge) => formatter.debug_tuple("CodeApp").field(challenge).finish(),
            Self::Qr(frames) => formatter.debug_tuple("Qr").field(frames).finish(),
            Self::AwaitingApproval => formatter.write_str("AwaitingApproval"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub challenge: AppChallenge,
    pub update_count: u64,
    pub repoll_after: Duration,
    /// Opens the MitID app on this device for this request, skipping its QR scan. `None` when
    /// MitID sent no app-switch ticket.
    pub app_switch: Option<AppSwitchLink>,
}

#[derive(Debug)]
pub enum PollOutcome {
    Pending(Pending),
    Approved,
    Rejected,
    Expired,
}

/// Final MitID output for the broker. Its Debug implementation is redacted.
pub struct AuthResult {
    authorization_code: AuthorizationCode,
}

impl AuthResult {
    pub fn authorization_code(&self) -> &str {
        self.authorization_code.as_str()
    }

    pub fn into_authorization_code(self) -> AuthorizationCode {
        self.authorization_code
    }
}

impl fmt::Debug for AuthResult {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AuthResult").finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct SessionContext {
    broker_security_context: String,
    service_provider: ServiceProvider,
}

#[derive(Clone)]
struct AuthenticatorState {
    kind: String,
    flow_key: String,
    eafe_hash: String,
    session_id: String,
    app_switch_host: Option<Box<Url>>,
}

impl From<NextAuthenticator> for AuthenticatorState {
    fn from(value: NextAuthenticator) -> Self {
        Self {
            kind: value.authenticator_type,
            flow_key: value.authenticator_session_flow_key,
            eafe_hash: value.eafe_hash,
            session_id: value.authenticator_session_id,
            app_switch_host: AppSwitchLink::host(
                value.additional_parameters.android_web_host_url.as_deref(),
            )
            .map(Box::new),
        }
    }
}

#[derive(Clone)]
struct AwaitingState {
    context: SessionContext,
    authenticator: AuthenticatorState,
    poll_url: Url,
    ticket: String,
    update_count: u64,
    challenge: AppChallenge,
    poll_retries: u8,
    app_switch: Option<AppSwitchLink>,
}

#[derive(Clone)]
struct ApprovedState {
    context: SessionContext,
    authenticator: AuthenticatorState,
    response: String,
    response_signature: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RejectionKind {
    Rejected,
    Cancelled,
}

enum State {
    New,
    Awaiting(AwaitingState),
    Approved(ApprovedState),
    Finished,
    Failed,
}

type RandomSource = Box<dyn FnMut(&mut [u8]) + Send>;

/// One app login. Call `begin`, drive `poll`, then call `finish` once approved.
/// No background tasks or timers are created; UI scheduling stays with the caller.
pub struct MitIdClient<T: HttpTransport> {
    transport: T,
    parameters: BrokerParameters,
    endpoints: MitIdEndpoints,
    random_source: RandomSource,
    risk_data: RiskData,
    rejection_kind: Option<RejectionKind>,
    /// The last poll status logged, so each change is logged once rather than every poll.
    logged_status: Option<(&'static str, bool)>,
    state: State,
    service_provider: Option<ServiceProvider>,
}

impl<T: HttpTransport> MitIdClient<T> {
    /// The app-switch link for the app request in progress, if MitID sent a ticket for it.
    pub fn app_switch(&self) -> Option<&AppSwitchLink> {
        match &self.state {
            State::Awaiting(awaiting) => awaiting.app_switch.as_ref(),
            _ => None,
        }
    }

    /// Uses production MitID, or the API origin supplied in generic broker `aux` data.
    pub fn new(transport: T, parameters: BrokerParameters) -> Self {
        let endpoints = parameters
            .api_base_url()
            .cloned()
            .map(MitIdEndpoints::from_broker)
            .unwrap_or_else(MitIdEndpoints::production);
        Self::with_endpoints(transport, parameters, endpoints)
    }

    pub fn with_endpoints(
        transport: T,
        parameters: BrokerParameters,
        endpoints: MitIdEndpoints,
    ) -> Self {
        Self::with_endpoints_and_random(transport, parameters, endpoints, |output| {
            rand::fill(output);
        })
    }

    /// Injects random bytes for deterministic tests. Production callers should
    /// normally use [`Self::new`] or [`Self::with_endpoints`].
    pub fn with_endpoints_and_random<F>(
        transport: T,
        parameters: BrokerParameters,
        endpoints: MitIdEndpoints,
        random_source: F,
    ) -> Self
    where
        F: FnMut(&mut [u8]) + Send + 'static,
    {
        Self {
            transport,
            parameters,
            endpoints,
            random_source: Box::new(random_source),
            risk_data: RiskData::default(),
            rejection_kind: None,
            logged_status: None,
            state: State::New,
            service_provider: None,
        }
    }

    /// Uses the API origin supplied by the broker and injects deterministic
    /// random bytes for offline protocol tests.
    pub fn with_random_source<F>(
        transport: T,
        parameters: BrokerParameters,
        random_source: F,
    ) -> Self
    where
        F: FnMut(&mut [u8]) + Send + 'static,
    {
        let endpoints = parameters
            .api_base_url()
            .cloned()
            .map(MitIdEndpoints::from_broker)
            .unwrap_or_else(MitIdEndpoints::production);
        Self::with_endpoints_and_random(transport, parameters, endpoints, random_source)
    }

    /// Replaces the risk-data arrays before `begin`. Values are never logged.
    pub fn with_risk_data(mut self, risk_data: RiskData) -> Self {
        self.risk_data = risk_data;
        self
    }

    pub(crate) fn into_transport(self) -> T {
        self.transport
    }

    pub(crate) fn rejection_kind(&self) -> Option<RejectionKind> {
        self.rejection_kind
    }

    pub fn service_provider(&self) -> Option<&ServiceProvider> {
        self.service_provider.as_ref()
    }

    /// Loads the session, identifies the user, selects APP, and starts app polling.
    /// The username is sent only in the identity request and is not retained.
    pub async fn begin(&mut self, username: &str) -> Result<AppChallenge, MitIdError> {
        if !matches!(self.state, State::New) {
            return Err(MitIdError::InvalidState("begin requires a new client"));
        }

        let session_url =
            self.endpoints
                .core_session(1, self.parameters.authentication_session_id(), &[])?;
        let response = self
            .send(
                "reading the authentication session",
                HttpMethod::Get,
                session_url,
                None,
            )
            .await?;
        let session: api::AuthSessionResponse =
            parse_response("reading the authentication session", &response)?;
        let context = SessionContext {
            broker_security_context: session.broker_security_context,
            service_provider: ServiceProvider {
                name: session.service_provider_name,
                reference_text_header: session.reference_text_header,
                reference_text_body: session.reference_text_body,
            },
        };
        self.service_provider = Some(context.service_provider.clone());

        let identify_url =
            self.endpoints
                .core_session(1, self.parameters.authentication_session_id(), &[])?;
        let identify_body = request_body("identifying the user", api::identity_request(username))?;
        self.send(
            "identifying the user",
            HttpMethod::Put,
            identify_url,
            Some(identify_body),
        )
        .await?;

        let next = self.next_step("").await?;
        let mut authenticator = authenticator_from_next(&next)?;
        if authenticator.kind != "APP" {
            let combination =
                app_combination(&next).ok_or(MitIdError::AppAuthenticatorUnavailable)?;
            let selected = self.next_step(&combination).await?;
            authenticator = authenticator_from_next(&selected)?;
            if authenticator.kind != "APP" {
                return Err(MitIdError::AppAuthenticatorUnavailable);
            }
        }

        let init_url = self
            .endpoints
            .app_authenticator(&authenticator.session_id, "init-auth")?;
        let body = request_body(
            "starting app authentication",
            api::init_auth_request(&self.risk_data),
        )?;
        let response = self
            .send(
                "starting app authentication",
                HttpMethod::Post,
                init_url,
                Some(body),
            )
            .await?;
        let init: api::AppInitResponse = parse_response("starting app authentication", &response)?;
        if let Some(code) = init.error_code {
            if code == "auth.codeapp.authentication.parallel_sessions_detected" {
                return Err(MitIdError::ParallelSessions);
            }
            return Err(MitIdError::Protocol {
                step: "starting app authentication",
                error_code: Some(code),
            });
        }
        let poll_url = init.poll_url.ok_or(MitIdError::MissingField {
            step: "starting app authentication",
            field: "pollUrl",
        })?;
        let poll_url = self.endpoints.validate_poll_url(&poll_url)?;
        let ticket = init.ticket.ok_or(MitIdError::MissingField {
            step: "starting app authentication",
            field: "ticket",
        })?;

        let challenge = AppChallenge::OpenApp;
        let app_switch = init
            .channel_binding_value_app_switch
            .as_deref()
            .and_then(|ticket| {
                AppSwitchLink::new(authenticator.app_switch_host.as_deref(), ticket)
            });
        self.state = State::Awaiting(AwaitingState {
            context,
            authenticator,
            poll_url,
            ticket,
            update_count: 0,
            challenge: challenge.clone(),
            poll_retries: 0,
            app_switch,
        });
        Ok(challenge)
    }

    /// Performs one (possibly long-held) app poll and updates the displayed challenge.
    pub async fn poll(&mut self) -> Result<PollOutcome, MitIdError> {
        let (poll_url, ticket, previous_count) = match &self.state {
            State::Awaiting(awaiting) => (
                awaiting.poll_url.clone(),
                awaiting.ticket.clone(),
                awaiting.update_count,
            ),
            _ => {
                return Err(MitIdError::InvalidState(
                    "poll requires an active app challenge",
                ));
            }
        };
        let body = request_body(
            "polling app authentication",
            api::poll_request(&ticket, previous_count),
        )?;
        let response = match self
            .send(
                "polling app authentication",
                HttpMethod::Post,
                poll_url,
                Some(body),
            )
            .await
        {
            Ok(response) => response,
            Err(error) if retryable_poll_error(&error) => return self.retry_poll(error),
            Err(error) => return Err(error),
        };
        let poll: api::PollResponse = parse_response("polling app authentication", &response)?;
        if let (State::Awaiting(awaiting), Some(ticket)) = (
            &mut self.state,
            poll.channel_binding_value_app_switch.as_deref(),
        ) && let Some(link) =
            AppSwitchLink::new(awaiting.authenticator.app_switch_host.as_deref(), ticket)
        {
            awaiting.app_switch = Some(link);
        }
        let update_count = poll.update_count.unwrap_or(previous_count);
        // Value-free: a fixed status name, the confirmation flag and the update count; never the
        // ticket, binding values or payload. The failure statuses have not been seen in a real
        // trace yet, so this is how a wrong mapping shows up.
        let seen = (status_label(&poll.status), poll.confirmation);
        if self.logged_status != Some(seen) {
            self.logged_status = Some(seen);
            tracing::info!(
                status = seen.0,
                confirmation = seen.1,
                update_count,
                "MitID app poll status"
            );
        }
        let repoll_after = if update_count == previous_count {
            REPOLL_UNCHANGED
        } else {
            Duration::ZERO
        };

        match poll.status.as_str() {
            "timeout" => self.update_pending(update_count, repoll_after, None),
            "channel_validation_otp" => {
                let code = poll.channel_binding_value.ok_or(MitIdError::MissingField {
                    step: "polling app authentication",
                    field: "channelBindingValue",
                })?;
                self.update_pending(
                    update_count,
                    repoll_after,
                    Some(AppChallenge::CodeApp(CodeAppChallenge { code })),
                )
            }
            "channel_validation_tqr" => {
                let binding = poll.channel_binding_value.ok_or(MitIdError::MissingField {
                    step: "polling app authentication",
                    field: "channelBindingValue",
                })?;
                let frames = QrFrames::new(&binding, update_count)?;
                // MitID's web client moves the app-switch link to the QR binding value here,
                // so the app opened from this device receives what the QR code would carry.
                if let State::Awaiting(awaiting) = &mut self.state
                    && let Some(link) = AppSwitchLink::new(
                        awaiting.authenticator.app_switch_host.as_deref(),
                        &binding,
                    )
                {
                    awaiting.app_switch = Some(link);
                }
                self.update_pending(update_count, repoll_after, Some(AppChallenge::Qr(frames)))
            }
            "channel_verified" => self.update_pending(
                update_count,
                repoll_after,
                Some(AppChallenge::AwaitingApproval),
            ),
            "OK" if poll.confirmation => {
                let payload = poll.payload.ok_or(MitIdError::MissingField {
                    step: "polling app authentication",
                    field: "payload",
                })?;
                let awaiting = match &self.state {
                    State::Awaiting(awaiting) => awaiting.clone(),
                    _ => return Err(MitIdError::InvalidState("app state changed while polling")),
                };
                self.state = State::Approved(ApprovedState {
                    context: awaiting.context,
                    authenticator: awaiting.authenticator,
                    response: payload.response,
                    response_signature: payload.response_signature,
                });
                Ok(PollOutcome::Approved)
            }
            "OK" | "rejected" | "denied" => {
                self.rejection_kind = Some(RejectionKind::Rejected);
                self.state = State::Failed;
                Ok(PollOutcome::Rejected)
            }
            "cancelled" | "canceled" => {
                self.rejection_kind = Some(RejectionKind::Cancelled);
                self.state = State::Failed;
                Ok(PollOutcome::Rejected)
            }
            "expired" => {
                self.state = State::Failed;
                Ok(PollOutcome::Expired)
            }
            _ => {
                self.state = State::Failed;
                Err(MitIdError::Protocol {
                    step: "polling app authentication",
                    error_code: None,
                })
            }
        }
    }

    /// Proves the approved app response with SRP and obtains the broker authorization code.
    /// A failed finish is terminal; create a new login rather than replaying protocol steps.
    pub async fn finish(&mut self) -> Result<AuthResult, MitIdError> {
        if !matches!(self.state, State::Approved(_)) {
            return Err(MitIdError::InvalidState(
                "finish requires an approved app poll",
            ));
        }
        let result = self.finish_inner().await;
        if result.is_err() {
            self.state = State::Failed;
        }
        result
    }

    async fn finish_inner(&mut self) -> Result<AuthResult, MitIdError> {
        let approved = match &self.state {
            State::Approved(approved) => approved.clone(),
            _ => {
                return Err(MitIdError::InvalidState(
                    "finish requires an approved app poll",
                ));
            }
        };
        let mut processing_time = Duration::ZERO;

        let compute_started = Instant::now();
        let mut private_a = [0u8; 32];
        (self.random_source)(&mut private_a);
        let srp_client = SrpClient::from_random_bytes(private_a)?;
        let public_a = srp_client.public_key_hex();
        processing_time += compute_started.elapsed();

        let init_url = self
            .endpoints
            .app_authenticator(&approved.authenticator.session_id, "init")?;
        let body = request_body(
            "starting the app SRP proof",
            api::random_a_request(&public_a, &self.risk_data),
        )?;
        let response = self
            .send(
                "starting the app SRP proof",
                HttpMethod::Post,
                init_url,
                Some(body),
            )
            .await?;
        let init: api::SrpInitResponse = parse_response("starting the app SRP proof", &response)?;

        let compute_started = Instant::now();
        let password = app_password(&approved.response, &approved.authenticator.flow_key)?;
        let srp = srp_client.derive_session(
            &init.srp_salt,
            &init.random_b.value,
            &password,
            &approved.authenticator.session_id,
        )?;
        let values = FlowValues {
            authenticator_session_id: &approved.authenticator.session_id,
            authenticator_session_flow_key: &approved.authenticator.flow_key,
            client_hash: self.parameters.client_hash(),
            eafe_hash: &approved.authenticator.eafe_hash,
            broker_security_context: &approved.context.broker_security_context,
            reference_text_header: &approved.context.service_provider.reference_text_header,
            reference_text_body: &approved.context.service_provider.reference_text_body,
            service_provider_name: &approved.context.service_provider.name,
        };
        let flow_proof = create_flow_value_proof(srp.session_key_bytes(), &values.proof_data())?;
        let m1 = srp.client_proof_hex();
        processing_time += compute_started.elapsed();

        let prove_url = self
            .endpoints
            .app_authenticator(&approved.authenticator.session_id, "prove")?;
        let body = request_body(
            "proving the app response",
            api::prove_request(&m1, &flow_proof, &self.risk_data),
        )?;
        let response = self
            .send(
                "proving the app response",
                HttpMethod::Post,
                prove_url,
                Some(body),
            )
            .await?;
        let proof: api::ProveResponse = parse_response("proving the app response", &response)?;

        let compute_started = Instant::now();
        if !srp.verify_server_proof(&proof.m2.value) {
            return Err(MitIdError::ServerProofMismatch);
        }
        let mut iv = [0u8; 16];
        (self.random_source)(&mut iv);
        let encrypted =
            encrypt_response_signature(srp.session_key_bytes(), &approved.response_signature, iv)?;
        processing_time += compute_started.elapsed();

        let verify_url = self
            .endpoints
            .app_authenticator(&approved.authenticator.session_id, "verify")?;
        let elapsed_ms = u64::try_from(processing_time.as_millis()).unwrap_or(u64::MAX);
        let body = request_body(
            "verifying the app response signature",
            api::verify_request(&encrypted, elapsed_ms, &self.risk_data),
        )?;
        self.send(
            "verifying the app response signature",
            HttpMethod::Post,
            verify_url,
            Some(body),
        )
        .await?;

        let next = self.next_step("").await?;
        if !next.errors.is_empty() {
            return Err(MitIdError::Protocol {
                step: "advancing the approved app login",
                error_code: next
                    .errors
                    .first()
                    .and_then(|error| error.error_code.clone()),
            });
        }
        let finalization_id = next.next_session_id.ok_or(MitIdError::MissingField {
            step: "advancing the approved app login",
            field: "nextSessionId",
        })?;
        let finalization_url =
            self.endpoints
                .core_session(1, &finalization_id, &["finalization"])?;
        let response = self
            .send(
                "finalizing the MitID login",
                HttpMethod::Put,
                finalization_url,
                Some(api::empty_object()),
            )
            .await?;
        let finalization: api::FinalizationResponse =
            parse_response("finalizing the MitID login", &response)?;

        self.state = State::Finished;
        Ok(AuthResult {
            authorization_code: AuthorizationCode::new(finalization.authorization_code),
        })
    }

    fn retry_poll(&mut self, error: MitIdError) -> Result<PollOutcome, MitIdError> {
        let awaiting = match &mut self.state {
            State::Awaiting(awaiting) => awaiting,
            _ => return Err(MitIdError::InvalidState("app state changed while polling")),
        };
        if awaiting.poll_retries >= MAX_POLL_RETRIES {
            return Err(error);
        }
        awaiting.poll_retries += 1;
        tracing::info!(
            attempt = awaiting.poll_retries,
            error = poll_error_kind(&error),
            "retrying transient MitID app poll"
        );
        let backoff = POLL_RETRY_DELAY.saturating_mul(1 << (awaiting.poll_retries - 1).min(3));
        Ok(PollOutcome::Pending(Pending {
            challenge: awaiting.challenge.clone(),
            update_count: awaiting.update_count,
            repoll_after: backoff.min(POLL_RETRY_MAX_DELAY),
            app_switch: awaiting.app_switch.clone(),
        }))
    }

    fn update_pending(
        &mut self,
        update_count: u64,
        repoll_after: Duration,
        challenge: Option<AppChallenge>,
    ) -> Result<PollOutcome, MitIdError> {
        let awaiting = match &mut self.state {
            State::Awaiting(awaiting) => awaiting,
            _ => return Err(MitIdError::InvalidState("app state changed while polling")),
        };
        awaiting.update_count = update_count;
        awaiting.poll_retries = 0;
        if let Some(challenge) = challenge {
            awaiting.challenge = challenge;
        }
        Ok(PollOutcome::Pending(Pending {
            challenge: awaiting.challenge.clone(),
            update_count,
            repoll_after,
            app_switch: awaiting.app_switch.clone(),
        }))
    }

    async fn next_step(&self, combination_id: &str) -> Result<NextResponse, MitIdError> {
        let url = self.endpoints.core_session(
            2,
            self.parameters.authentication_session_id(),
            &["next"],
        )?;
        let body = request_body(
            "advancing the authentication session",
            api::next_request(combination_id),
        )?;
        let response = self
            .send(
                "advancing the authentication session",
                HttpMethod::Post,
                url,
                Some(body),
            )
            .await?;
        parse_response("advancing the authentication session", &response)
    }

    async fn send(
        &self,
        step: &'static str,
        method: HttpMethod,
        url: Url,
        body: Option<Value>,
    ) -> Result<HttpResponse, MitIdError> {
        let mut request = HttpRequest::new(step, method, url);
        if step == "polling app authentication" {
            request = request.with_long_poll_timeout();
        }
        request.body = body;
        if let Some(origin) = self.parameters.request_origin() {
            request = request.with_header("Origin", origin.origin().ascii_serialization());
        }
        if let Some(correlation_id) = self.parameters.correlation_id() {
            request = request.with_header("X-Correlation-ID", correlation_id);
        }
        if request.url.path().starts_with("/mitid-code-app-")
            && let Some(platform_version) = self.risk_data.platform_version()
        {
            request = request.with_header("MITID-CH-UA-Platform-Version", platform_version);
        }
        let request_url = request.url.clone();
        let response = self.transport.execute(request).await?;
        if response
            .final_url
            .as_ref()
            .is_some_and(api::is_bot_challenge)
            || api::redirect_is_bot_challenge(&response, &request_url)
        {
            return Err(MitIdError::BotChallenge);
        }
        if !(200..300).contains(&response.status) {
            let error_code = api::error_code(&response.body);
            return Err(match error_code.as_deref() {
                Some("control.identity_not_found") => MitIdError::IdentityNotFound,
                Some("control.authentication_session_not_found") => {
                    MitIdError::AuthenticationSessionNotFound
                }
                Some("auth.codeapp.authentication.parallel_sessions_detected") => {
                    MitIdError::ParallelSessions
                }
                _ => MitIdError::HttpStatus {
                    step,
                    status: response.status,
                    error_code,
                },
            });
        }
        Ok(response)
    }
}

/// A poll status as a fixed name for logs: the statuses this client knows, `unrecognised` for
/// anything else, so a log line never carries text the server chose.
fn status_label(status: &str) -> &'static str {
    match status {
        "timeout" => "timeout",
        "channel_validation_otp" => "channel_validation_otp",
        "channel_validation_tqr" => "channel_validation_tqr",
        "channel_verified" => "channel_verified",
        "channel_appswitch_renewed" => "channel_appswitch_renewed",
        "OK" => "OK",
        "rejected" => "rejected",
        "denied" => "denied",
        "cancelled" => "cancelled",
        "canceled" => "canceled",
        "expired" => "expired",
        _ => "unrecognised",
    }
}

/// A retried poll failure as a value-free kind for logs.
fn poll_error_kind(error: &MitIdError) -> &'static str {
    match error {
        MitIdError::Transport(error) => match error.kind() {
            crate::transport::TransportErrorKind::Timeout => "timeout",
            crate::transport::TransportErrorKind::Connect => "connect",
            _ => "transport",
        },
        MitIdError::HttpStatus { .. } => "server-error",
        _ => "other",
    }
}

fn retryable_poll_error(error: &MitIdError) -> bool {
    match error {
        MitIdError::Transport(error) => matches!(
            error.kind(),
            crate::transport::TransportErrorKind::Timeout
                | crate::transport::TransportErrorKind::Connect
                | crate::transport::TransportErrorKind::Other
        ),
        MitIdError::HttpStatus { status, .. } => (500..=599).contains(status),
        _ => false,
    }
}

fn authenticator_from_next(next: &NextResponse) -> Result<AuthenticatorState, MitIdError> {
    if !next.errors.is_empty() {
        return Err(MitIdError::AuthenticatorCannotStart(
            next.errors
                .first()
                .and_then(|error| error.error_code.clone()),
        ));
    }
    next.next_authenticator
        .clone()
        .map(AuthenticatorState::from)
        .ok_or(MitIdError::MissingField {
            step: "advancing the authentication session",
            field: "nextAuthenticator",
        })
}

fn app_combination(next: &NextResponse) -> Option<String> {
    for preferred in APP_COMBINATION_PREFERENCE {
        if let Some(combination) = next.combinations.iter().find(|combo| combo.id == preferred) {
            return Some(combination.id.clone());
        }
    }
    None
}

fn parse_response<T: DeserializeOwned>(
    step: &'static str,
    response: &HttpResponse,
) -> Result<T, MitIdError> {
    serde_json::from_slice(&response.body).map_err(|source| MitIdError::Schema {
        step,
        source: SchemaError::from_json(&source),
    })
}

fn request_body(
    step: &'static str,
    body: Result<Value, serde_json::Error>,
) -> Result<Value, MitIdError> {
    body.map_err(|source| MitIdError::RequestSerialization {
        step,
        source: SchemaError::from_json(&source),
    })
}
