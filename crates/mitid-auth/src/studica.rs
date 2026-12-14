//! Caller-driven Studica OAuth2 → KMD SAML → Unilogin → NemLog-in → MitID chain.
//!
//! The caller supplies an already-built KMD authorize URL, drives app polling,
//! and receives the final OAuth `code`/`state` without any request to Studica's
//! redirect URI. No callbacks, browser, WebView, or password handling is used.

use std::fmt;

use base64::{Engine as _, engine::general_purpose};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::{
    api::{self, AppSwitchLink, RiskData},
    broker::BrokerParameters,
    error::{MitIdError, SchemaError},
    flow::{AppChallenge, MitIdClient, PollOutcome, RejectionKind, ServiceProvider},
    html::{HtmlForm, extract_js_string_assignment, parse_forms},
    transport::{HttpMethod, HttpRequest, HttpResponse, HttpTransport},
};

const ACCEPT_HTML: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";
const STEP_AUTHORIZE: &str = "following the KMD authorize redirects";
const STEP_SELECT_IDP: &str = "selecting NemLog-in at the Unilogin broker";
const STEP_BOOTSTRAP: &str = "initializing the NemLog-in MitID client";
const STEP_POLL: &str = "polling the Studica MitID app login";
const STEP_NEMLOGIN_RETURN: &str = "returning the MitID code to NemLog-in";
const STEP_BROKER_RETURN: &str = "returning the SAML response through Unilogin";
const STEP_IDPPROXY_RETURN: &str = "returning the SAML response through KMD idpproxy";
const STEP_OAUTH_RETURN: &str = "reading the KMD OAuth authorization response";
const MAX_HOPS: usize = 16;

/// OAuth values for the other lane to validate and exchange at KMD's token
/// endpoint. Both values are redacted from `Debug` output.
#[derive(Clone)]
pub struct AuthorizationResponse {
    code: String,
    state: String,
}

impl AuthorizationResponse {
    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    pub fn into_parts(self) -> (String, String) {
        (self.code, self.state)
    }
}

impl fmt::Debug for AuthorizationResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthorizationResponse")
            .field("code", &"[redacted]")
            .field("state", &"[redacted]")
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudicaLoginState {
    NeedsUsername,
    AwaitingApp,
    Finished,
    Failed,
}

#[derive(Clone)]
struct NemLoginContext {
    page_url: Url,
    post_url: Url,
    verification_token: String,
    session_uuid: String,
    challenge: String,
    parameters: BrokerParameters,
}

impl fmt::Debug for NemLoginContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NemLoginContext")
            .finish_non_exhaustive()
    }
}

type RandomSource = Box<dyn FnMut(&mut [u8]) + Send>;

/// One cookie-keeping Studica login session. `start` stops at `NeedsUsername`;
/// `submit_username` starts app polling, and `finish` completes the SAML posts
/// after an approved poll. No app.studica.dk request is ever made.
pub struct StudicaLogin<T: HttpTransport> {
    transport: Option<T>,
    client: Option<MitIdClient<T>>,
    context: Option<NemLoginContext>,
    redirect_prefix: Url,
    random_source: Option<RandomSource>,
    risk_data: RiskData,
    state: StudicaLoginState,
}

impl<T: HttpTransport> fmt::Debug for StudicaLogin<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StudicaLogin")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl<T: HttpTransport> StudicaLogin<T> {
    pub async fn start(
        transport: T,
        authorize_url: Url,
        redirect_prefix: Url,
    ) -> Result<Self, MitIdError> {
        Self::start_with_random_source(transport, authorize_url, redirect_prefix, |output| {
            rand::fill(output);
        })
        .await
    }

    /// Deterministic-random variant for offline protocol tests. Production
    /// callers should normally use [`Self::start`].
    pub async fn start_with_random_source<F>(
        transport: T,
        authorize_url: Url,
        redirect_prefix: Url,
        random_source: F,
    ) -> Result<Self, MitIdError>
    where
        F: FnMut(&mut [u8]) + Send + 'static,
    {
        validate_inputs(&authorize_url, &redirect_prefix)?;
        let mut login = Self {
            transport: Some(transport),
            client: None,
            context: None,
            redirect_prefix,
            random_source: Some(Box::new(random_source)),
            risk_data: RiskData::default(),
            state: StudicaLoginState::NeedsUsername,
        };
        login.bootstrap(authorize_url).await?;
        Ok(login)
    }

    /// Supplies client risk data before `submit_username`. The default keeps
    /// the captured array shape with empty values rather than inventing a
    /// browser fingerprint. Values are redacted from `Debug` output.
    pub fn with_risk_data(mut self, risk_data: RiskData) -> Self {
        self.risk_data = risk_data;
        self
    }

    pub fn state(&self) -> StudicaLoginState {
        self.state
    }

    pub fn service_provider(&self) -> Option<&ServiceProvider> {
        self.client.as_ref().and_then(MitIdClient::service_provider)
    }

    /// The app-switch link for the app request in progress, if MitID sent a ticket for it.
    pub fn app_switch(&self) -> Option<&AppSwitchLink> {
        self.client.as_ref().and_then(MitIdClient::app_switch)
    }

    pub async fn submit_username(&mut self, username: &str) -> Result<AppChallenge, MitIdError> {
        if self.state != StudicaLoginState::NeedsUsername {
            return Err(MitIdError::InvalidState(
                "submit_username requires a freshly started Studica login",
            ));
        }
        let context = match &self.context {
            Some(context) => context,
            None => {
                return Err(MitIdError::InvalidState(
                    "NemLog-in bootstrap has not completed",
                ));
            }
        };
        let transport = match self.transport.take() {
            Some(transport) => transport,
            None => {
                return Err(MitIdError::InvalidState(
                    "the Studica transport is already owned by MitID",
                ));
            }
        };
        let random_source = match self.random_source.take() {
            Some(random_source) => random_source,
            None => {
                return Err(MitIdError::InvalidState(
                    "the Studica random source was already consumed",
                ));
            }
        };
        let client =
            MitIdClient::with_random_source(transport, context.parameters.clone(), random_source)
                .with_risk_data(self.risk_data.clone());
        self.client = Some(client);
        self.state = StudicaLoginState::AwaitingApp;
        let result = match self.client.as_mut() {
            Some(client) => client.begin(username).await,
            None => {
                return Err(MitIdError::InvalidState(
                    "the MitID client could not be created",
                ));
            }
        };
        if result.is_err() {
            self.state = StudicaLoginState::Failed;
        }
        result
    }

    /// Performs one app poll. Rejection, cancellation and expiry become typed
    /// errors at this outer layer; the reusable low-level client retains its
    /// original `PollOutcome` API for existing callers.
    pub async fn poll(&mut self) -> Result<PollOutcome, MitIdError> {
        if self.state != StudicaLoginState::AwaitingApp {
            return Err(MitIdError::InvalidState(
                "poll requires a submitted Studica username",
            ));
        }
        let client = match self.client.as_mut() {
            Some(client) => client,
            None => {
                return Err(MitIdError::InvalidState(
                    "poll requires an active MitID client",
                ));
            }
        };
        let outcome = client.poll().await;
        match outcome {
            Ok(PollOutcome::Pending(_)) | Ok(PollOutcome::Approved) => outcome,
            Ok(PollOutcome::Rejected) => {
                let kind = client.rejection_kind();
                self.state = StudicaLoginState::Failed;
                Err(if kind == Some(RejectionKind::Cancelled) {
                    MitIdError::UserCancelled { step: STEP_POLL }
                } else {
                    MitIdError::AuthenticationRejected { step: STEP_POLL }
                })
            }
            Ok(PollOutcome::Expired) => {
                self.state = StudicaLoginState::Failed;
                Err(MitIdError::AuthenticationExpired { step: STEP_POLL })
            }
            Err(error) => {
                self.state = StudicaLoginState::Failed;
                Err(error)
            }
        }
    }

    pub async fn finish(&mut self) -> Result<AuthorizationResponse, MitIdError> {
        if self.state != StudicaLoginState::AwaitingApp {
            return Err(MitIdError::InvalidState(
                "finish requires an approved Studica app poll",
            ));
        }
        let result = match self.client.as_mut() {
            Some(client) => client.finish().await,
            None => {
                return Err(MitIdError::InvalidState(
                    "finish requires an active MitID client",
                ));
            }
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                self.state = StudicaLoginState::Failed;
                return Err(error);
            }
        };
        let authorization_code = result.authorization_code().to_owned();
        let client = match self.client.take() {
            Some(client) => client,
            None => {
                return Err(MitIdError::InvalidState(
                    "the MitID client disappeared before completion",
                ));
            }
        };
        self.transport = Some(client.into_transport());
        let context = match &self.context {
            Some(context) => context.clone(),
            None => {
                self.state = StudicaLoginState::Failed;
                return Err(MitIdError::InvalidState(
                    "NemLog-in context is missing after approval",
                ));
            }
        };
        let result = self.complete(&context, &authorization_code).await;
        self.state = if result.is_ok() {
            StudicaLoginState::Finished
        } else {
            StudicaLoginState::Failed
        };
        result
    }

    async fn bootstrap(&mut self, authorize_url: Url) -> Result<(), MitIdError> {
        let request = html_request(STEP_AUTHORIZE, HttpMethod::Get, authorize_url);
        let selection = match self.send_and_follow(request).await? {
            Navigation::Page(page) => page,
            Navigation::Authorization(_) => {
                return Err(MitIdError::UnexpectedPage {
                    step: STEP_SELECT_IDP,
                });
            }
        };
        if selection.url.host_str() != Some("broker.unilogin.dk")
            || selection.url.path() != "/auth/realms/broker/protocol/saml-stil"
        {
            return Err(MitIdError::UnexpectedPage {
                step: STEP_SELECT_IDP,
            });
        }
        let html = String::from_utf8_lossy(&selection.response.body);
        let forms = parse_forms(&html);
        let form = forms
            .iter()
            .find(|form| form.button_value("selectedIdp", "nemlogin3"))
            .ok_or(MitIdError::UnexpectedPage {
                step: STEP_SELECT_IDP,
            })?;
        let action = form_action(form, &selection.url, STEP_SELECT_IDP)?;
        let mut fields = form.hidden_inputs.clone();
        fields.push(("selectedIdp".to_owned(), "nemlogin3".to_owned()));
        let request = html_request(STEP_SELECT_IDP, HttpMethod::Post, action).with_form(fields);
        let nemlogin = match self.send_and_follow(request).await? {
            Navigation::Page(page) => page,
            Navigation::Authorization(_) => {
                return Err(MitIdError::UnexpectedPage {
                    step: STEP_BOOTSTRAP,
                });
            }
        };
        if nemlogin.url.host_str() != Some("nemlog-in.mitid.dk")
            || nemlogin.url.path() != "/login/mitid"
        {
            return Err(MitIdError::UnexpectedPage {
                step: STEP_BOOTSTRAP,
            });
        }

        let html = String::from_utf8_lossy(&nemlogin.response.body);
        let forms = parse_forms(&html);
        detect_nemlogin_error(&forms, STEP_BOOTSTRAP)?;
        let form = forms
            .iter()
            .find(|form| form.hidden_value("__RequestVerificationToken").is_some())
            .ok_or(MitIdError::UnexpectedPage {
                step: STEP_BOOTSTRAP,
            })?;
        let verification_token = form
            .hidden_value("__RequestVerificationToken")
            .filter(|value| !value.is_empty())
            .ok_or(MitIdError::MissingField {
                step: STEP_BOOTSTRAP,
                field: "__RequestVerificationToken",
            })?
            .to_owned();
        let post_url = form_action(form, &nemlogin.url, STEP_BOOTSTRAP)?;
        // The confirmation form later carries the MitID authorization code. Only the
        // NemLog-in origin that served the form may receive it.
        if post_url.origin() != nemlogin.url.origin() {
            return Err(MitIdError::UnexpectedPage {
                step: STEP_BOOTSTRAP,
            });
        }
        let session_uuid = extract_js_string_assignment(&html, "uuid")
            .filter(|value| !value.is_empty())
            .ok_or(MitIdError::MissingField {
                step: STEP_BOOTSTRAP,
                field: "uuid",
            })?;
        let challenge = extract_js_string_assignment(&html, "challenge")
            .filter(|value| !value.is_empty())
            .ok_or(MitIdError::MissingField {
                step: STEP_BOOTSTRAP,
                field: "challenge",
            })?;
        let initialize_url = post_url.join("/login/mitid/initialize")?;
        let initialize_fields = vec![
            (
                "__RequestVerificationToken".to_owned(),
                verification_token.clone(),
            ),
            (
                "SessionStorageActiveSessionUuid".to_owned(),
                session_uuid.clone(),
            ),
            (
                "SessionStorageActiveChallenge".to_owned(),
                challenge.clone(),
            ),
        ];
        let origin = post_url.origin().ascii_serialization();
        let initialize = HttpRequest::new(STEP_BOOTSTRAP, HttpMethod::Post, initialize_url)
            .with_form(initialize_fields)
            .with_header("Accept", "application/json")
            .with_header("Origin", origin)
            .with_header("Referer", nemlogin.url.as_str())
            .with_header("X-Requested-With", "XMLHttpRequest");
        let response = self.execute(initialize).await?;
        if response.status != 200 {
            return Err(MitIdError::UnexpectedPage {
                step: STEP_BOOTSTRAP,
            });
        }
        let parameters = parse_initialize(&response.body)?.with_request_origin(post_url.clone());
        self.context = Some(NemLoginContext {
            page_url: nemlogin.url,
            post_url,
            verification_token,
            session_uuid,
            challenge,
            parameters,
        });
        Ok(())
    }

    async fn complete(
        &self,
        context: &NemLoginContext,
        authorization_code: &str,
    ) -> Result<AuthorizationResponse, MitIdError> {
        let fields = vec![
            (
                "__RequestVerificationToken".to_owned(),
                context.verification_token.clone(),
            ),
            ("NewCulture".to_owned(), String::new()),
            ("MitIDUseConfirmed".to_owned(), "True".to_owned()),
            ("MitIDAuthCode".to_owned(), authorization_code.to_owned()),
            ("MitIDAuthenticationCancelled".to_owned(), String::new()),
            ("MitIDCoreClientError".to_owned(), String::new()),
            (
                "SessionStorageActiveSessionUuid".to_owned(),
                context.session_uuid.clone(),
            ),
            (
                "SessionStorageActiveChallenge".to_owned(),
                context.challenge.clone(),
            ),
        ];
        let origin = context.post_url.origin().ascii_serialization();
        let request = html_request(
            STEP_NEMLOGIN_RETURN,
            HttpMethod::Post,
            context.post_url.clone(),
        )
        .with_form(fields)
        .with_header("Origin", origin)
        .with_header("Referer", context.page_url.as_str());
        let mut navigation = self.send_and_follow(request).await?;
        for _ in 0..MAX_HOPS {
            match navigation {
                Navigation::Authorization(response) => return Ok(response),
                Navigation::Page(page) => {
                    let step = return_step(&page.url);
                    let html = String::from_utf8_lossy(&page.response.body);
                    let forms = parse_forms(&html);
                    if page.url.host_str() == Some("nemlog-in.mitid.dk") {
                        detect_nemlogin_error(&forms, STEP_NEMLOGIN_RETURN)?;
                    }
                    let saml_form = forms
                        .iter()
                        .find(|form| form.hidden_value("SAMLResponse").is_some());
                    let form = if let Some(form) = saml_form {
                        form
                    } else if page.url.host_str() == Some("broker.unilogin.dk")
                        && page.url.path() == "/auth/realms/broker/login-actions/post-broker-login"
                    {
                        forms.first().ok_or(MitIdError::UnexpectedPage { step })?
                    } else if page.url.host_str() == Some("nemlog-in.mitid.dk") {
                        return Err(MitIdError::NemLoginFailed {
                            step: STEP_NEMLOGIN_RETURN,
                        });
                    } else {
                        return Err(MitIdError::UnexpectedPage { step });
                    };
                    let action = form_action(form, &page.url, step)?;
                    let fields = form.hidden_inputs.clone();
                    let request = html_request(step, HttpMethod::Post, action).with_form(fields);
                    navigation = self.send_and_follow(request).await?;
                }
            }
        }
        Err(MitIdError::HopLimit {
            step: STEP_OAUTH_RETURN,
        })
    }

    async fn send_and_follow(&self, request: HttpRequest) -> Result<Navigation, MitIdError> {
        let step = request.step;
        let mut method = request.method;
        let mut current_url = request.url.clone();
        let mut response = self.execute(request).await?;
        for _ in 0..MAX_HOPS {
            if !is_redirect(response.status) {
                return Ok(Navigation::Page(Page {
                    url: current_url,
                    response,
                }));
            }
            let target = redirect_target(&response, &current_url, step)?;
            if url_matches_prefix(&target, &self.redirect_prefix) {
                return Ok(Navigation::Authorization(parse_authorization_response(
                    &target,
                )?));
            }
            validate_navigation_url(&target, step)?;
            method = match response.status {
                301..=303 => HttpMethod::Get,
                307 | 308 if method == HttpMethod::Get => HttpMethod::Get,
                _ => return Err(MitIdError::UnexpectedPage { step }),
            };
            response = self
                .execute(html_request(step, method, target.clone()))
                .await?;
            current_url = target;
        }
        Err(MitIdError::HopLimit { step })
    }

    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, MitIdError> {
        let step = request.step;
        let transport = match &self.transport {
            Some(transport) => transport,
            None => {
                return Err(MitIdError::InvalidState(
                    "the login transport is unavailable",
                ));
            }
        };
        let request_url = request.url.clone();
        let response = transport.execute(request).await?;
        if response
            .final_url
            .as_ref()
            .is_some_and(api::is_bot_challenge)
            || api::redirect_is_bot_challenge(&response, &request_url)
        {
            return Err(MitIdError::BotChallenge);
        }
        if !(200..400).contains(&response.status) {
            return Err(MitIdError::HttpStatus {
                step,
                status: response.status,
                error_code: api::error_code(&response.body),
            });
        }
        Ok(response)
    }
}

struct Page {
    url: Url,
    response: HttpResponse,
}

enum Navigation {
    Page(Page),
    Authorization(AuthorizationResponse),
}

#[derive(Deserialize)]
struct InitializeResponse {
    #[serde(rename = "Aux")]
    aux: String,
}

pub(crate) fn parse_initialize(body: &[u8]) -> Result<BrokerParameters, MitIdError> {
    let mut value: Value = serde_json::from_slice(body).map_err(|source| MitIdError::Schema {
        step: STEP_BOOTSTRAP,
        source: SchemaError::from_json(&source),
    })?;
    for _ in 0..2 {
        let Value::String(encoded) = value else {
            break;
        };
        value = serde_json::from_str(&encoded).map_err(|source| MitIdError::Schema {
            step: STEP_BOOTSTRAP,
            source: SchemaError::from_json(&source),
        })?;
    }
    let initialize: InitializeResponse =
        serde_json::from_value(value).map_err(|source| MitIdError::Schema {
            step: STEP_BOOTSTRAP,
            source: SchemaError::from_json(&source),
        })?;
    let aux = general_purpose::STANDARD
        .decode(&initialize.aux)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(&initialize.aux))
        .map_err(|_| MitIdError::InvalidBootstrap {
            step: STEP_BOOTSTRAP,
        })?;
    let aux = serde_json::from_slice(&aux).map_err(|source| MitIdError::Schema {
        step: STEP_BOOTSTRAP,
        source: SchemaError::from_json(&source),
    })?;
    Ok(BrokerParameters::from_aux(aux)?)
}

fn html_request(step: &'static str, method: HttpMethod, url: Url) -> HttpRequest {
    HttpRequest::new(step, method, url)
        .with_header("Accept", ACCEPT_HTML)
        .with_html_response()
}

fn form_action(form: &HtmlForm, base: &Url, step: &'static str) -> Result<Url, MitIdError> {
    if form.method != "post" {
        return Err(MitIdError::UnexpectedPage { step });
    }
    let action = if form.action.is_empty() {
        base.clone()
    } else {
        base.join(&form.action)?
    };
    validate_navigation_url(&action, step)?;
    Ok(action)
}

fn detect_nemlogin_error(forms: &[HtmlForm], step: &'static str) -> Result<(), MitIdError> {
    for form in forms {
        if form
            .hidden_value("MitIDAuthenticationCancelled")
            .is_some_and(|value| !value.is_empty() && !value.eq_ignore_ascii_case("false"))
        {
            return Err(MitIdError::UserCancelled { step });
        }
        if form
            .hidden_value("MitIDCoreClientError")
            .is_some_and(|value| !value.is_empty())
        {
            return Err(MitIdError::NemLoginFailed { step });
        }
    }
    Ok(())
}

fn return_step(url: &Url) -> &'static str {
    match url.host_str() {
        Some("nemlog-in.mitid.dk") => STEP_NEMLOGIN_RETURN,
        Some("broker.unilogin.dk") => STEP_BROKER_RETURN,
        Some("idpproxy.identity.kmd.dk") => STEP_IDPPROXY_RETURN,
        _ => STEP_OAUTH_RETURN,
    }
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn redirect_target(
    response: &HttpResponse,
    current: &Url,
    step: &'static str,
) -> Result<Url, MitIdError> {
    let location = response
        .header("Location")
        .filter(|value| !value.is_empty())
        .ok_or(MitIdError::UnexpectedPage { step })?;
    let target = current.join(location)?;
    if api::is_bot_challenge(&target) {
        return Err(MitIdError::BotChallenge);
    }
    Ok(target)
}

fn validate_inputs(authorize_url: &Url, redirect_prefix: &Url) -> Result<(), MitIdError> {
    if authorize_url.scheme() != "https"
        || authorize_url.host_str() != Some("identity.kmd.dk")
        || authorize_url.port_or_known_default() != Some(443)
        || authorize_url.path() != "/adfs/oauth2/authorize/"
        || !authorize_url.username().is_empty()
        || authorize_url.password().is_some()
        || authorize_url.fragment().is_some()
    {
        return Err(MitIdError::InvalidAuthorizeUrl);
    }
    if redirect_prefix.scheme() != "https"
        || redirect_prefix.host_str() != Some("app.studica.dk")
        || redirect_prefix.port_or_known_default() != Some(443)
        || !redirect_prefix.path().ends_with('/')
        || redirect_prefix.query().is_some()
        || redirect_prefix.fragment().is_some()
        || !redirect_prefix.username().is_empty()
        || redirect_prefix.password().is_some()
    {
        return Err(MitIdError::InvalidRedirectPrefix);
    }
    Ok(())
}

fn validate_navigation_url(url: &Url, step: &'static str) -> Result<(), MitIdError> {
    const HOSTS: [&str; 5] = [
        "identity.kmd.dk",
        "idpproxy.identity.kmd.dk",
        "broker.unilogin.dk",
        "login.nemlog-in.dk",
        "nemlog-in.mitid.dk",
    ];
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || !HOSTS.contains(&url.host_str().unwrap_or_default())
    {
        return Err(MitIdError::UnexpectedPage { step });
    }
    Ok(())
}

fn url_matches_prefix(url: &Url, prefix: &Url) -> bool {
    url.scheme() == prefix.scheme()
        && url.host_str() == prefix.host_str()
        && url.port_or_known_default() == prefix.port_or_known_default()
        && url.path().starts_with(prefix.path())
}

fn parse_authorization_response(url: &Url) -> Result<AuthorizationResponse, MitIdError> {
    let mut code = url.query_pairs().filter(|(name, _)| name == "code");
    let mut state = url.query_pairs().filter(|(name, _)| name == "state");
    let code = match (code.next(), code.next()) {
        (Some((_, value)), None) if !value.is_empty() => value.into_owned(),
        (None, _) => {
            return Err(MitIdError::MissingField {
                step: STEP_OAUTH_RETURN,
                field: "code",
            });
        }
        _ => {
            return Err(MitIdError::UnexpectedPage {
                step: STEP_OAUTH_RETURN,
            });
        }
    };
    let state = match (state.next(), state.next()) {
        (Some((_, value)), None) if !value.is_empty() => value.into_owned(),
        (None, _) => {
            return Err(MitIdError::MissingField {
                step: STEP_OAUTH_RETURN,
                field: "state",
            });
        }
        _ => {
            return Err(MitIdError::UnexpectedPage {
                step: STEP_OAUTH_RETURN,
            });
        }
    };
    Ok(AuthorizationResponse { code, state })
}

#[cfg(test)]
#[path = "../tests/support/wire_properties.rs"]
mod wire_properties;

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn url(value: &str) -> Url {
        Url::parse(value).expect("synthetic URL")
    }

    const AUTHORIZE: &str = "https://identity.kmd.dk/adfs/oauth2/authorize/?client_id=synthetic";
    const PREFIX: &str = "https://app.studica.dk/";

    #[test]
    fn validate_inputs_rejects_each_unexpected_authorize_url_part() {
        assert!(validate_inputs(&url(AUTHORIZE), &url(PREFIX)).is_ok());
        for authorize in [
            "http://identity.kmd.dk/adfs/oauth2/authorize/",
            "https://other.kmd.dk/adfs/oauth2/authorize/",
            "https://identity.kmd.dk:8443/adfs/oauth2/authorize/",
            "https://identity.kmd.dk/adfs/oauth2/other/",
            "https://user@identity.kmd.dk/adfs/oauth2/authorize/",
            "https://:secret@identity.kmd.dk/adfs/oauth2/authorize/",
            "https://identity.kmd.dk/adfs/oauth2/authorize/#fragment",
        ] {
            assert!(
                matches!(
                    validate_inputs(&url(authorize), &url(PREFIX)),
                    Err(MitIdError::InvalidAuthorizeUrl)
                ),
                "{authorize} must be rejected"
            );
        }
    }

    #[test]
    fn validate_inputs_rejects_each_unexpected_redirect_prefix_part() {
        for prefix in [
            "http://app.studica.dk/",
            "https://other.studica.dk/",
            "https://app.studica.dk:8443/",
            "https://app.studica.dk/callback",
            "https://app.studica.dk/?query=1",
            "https://app.studica.dk/#fragment",
            "https://user@app.studica.dk/",
            "https://:secret@app.studica.dk/",
        ] {
            assert!(
                matches!(
                    validate_inputs(&url(AUTHORIZE), &url(prefix)),
                    Err(MitIdError::InvalidRedirectPrefix)
                ),
                "{prefix} must be rejected"
            );
        }
    }

    #[test]
    fn navigation_is_limited_to_default_https_on_known_hosts() {
        for allowed in [
            "https://identity.kmd.dk/a",
            "https://idpproxy.identity.kmd.dk/a",
            "https://broker.unilogin.dk/a",
            "https://login.nemlog-in.dk/a",
            "https://nemlog-in.mitid.dk/a",
        ] {
            assert!(validate_navigation_url(&url(allowed), "step").is_ok());
        }
        for rejected in [
            "http://broker.unilogin.dk/a",
            "https://broker.unilogin.dk:8443/a",
            "https://user@broker.unilogin.dk/a",
            "https://:secret@broker.unilogin.dk/a",
            "https://example.invalid/a",
        ] {
            assert!(
                matches!(
                    validate_navigation_url(&url(rejected), "step"),
                    Err(MitIdError::UnexpectedPage { step: "step" })
                ),
                "{rejected} must be rejected"
            );
        }
    }

    #[test]
    fn return_step_names_the_host_being_returned_through() {
        assert_eq!(
            return_step(&url("https://nemlog-in.mitid.dk/x")),
            STEP_NEMLOGIN_RETURN
        );
        assert_eq!(
            return_step(&url("https://broker.unilogin.dk/x")),
            STEP_BROKER_RETURN
        );
        assert_eq!(
            return_step(&url("https://idpproxy.identity.kmd.dk/x")),
            STEP_IDPPROXY_RETURN
        );
        assert_eq!(
            return_step(&url("https://identity.kmd.dk/x")),
            STEP_OAUTH_RETURN
        );
    }

    fn nemlogin_forms(cancelled: &str, core_error: &str) -> Vec<HtmlForm> {
        parse_forms(&format!(
            r#"<form method="post">
                <input type="hidden" name="MitIDAuthenticationCancelled" value="{cancelled}">
                <input type="hidden" name="MitIDCoreClientError" value="{core_error}">
            </form>"#
        ))
    }

    #[test]
    fn nemlogin_hidden_error_fields_become_typed_errors() {
        assert!(detect_nemlogin_error(&nemlogin_forms("", ""), "step").is_ok());
        assert!(detect_nemlogin_error(&nemlogin_forms("False", ""), "step").is_ok());
        assert!(matches!(
            detect_nemlogin_error(&nemlogin_forms("true", ""), "step"),
            Err(MitIdError::UserCancelled { step: "step" })
        ));
        assert!(matches!(
            detect_nemlogin_error(&nemlogin_forms("", "synthetic-error"), "step"),
            Err(MitIdError::NemLoginFailed { step: "step" })
        ));
    }

    #[test]
    fn authorization_response_requires_non_empty_code_and_state() {
        let parsed = parse_authorization_response(&url("https://app.studica.dk/?code=c&state=s"))
            .expect("valid response");
        assert_eq!(parsed.into_parts(), ("c".to_owned(), "s".to_owned()));
        assert!(matches!(
            parse_authorization_response(&url("https://app.studica.dk/?code=&state=s")),
            Err(MitIdError::UnexpectedPage { .. })
        ));
        assert!(matches!(
            parse_authorization_response(&url("https://app.studica.dk/?code=c&state=")),
            Err(MitIdError::UnexpectedPage { .. })
        ));
        assert!(matches!(
            parse_authorization_response(&url("https://app.studica.dk/?code=c")),
            Err(MitIdError::MissingField { field: "state", .. })
        ));
    }
}
