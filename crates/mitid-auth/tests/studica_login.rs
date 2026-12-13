#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use mitid_auth::{
    MitIdError, RiskData, StudicaLogin, StudicaLoginState,
    crypto::{FlowValues, app_password, create_flow_value_proof, encrypt_response_signature},
    flow::{AppChallenge, PollOutcome},
    srp::SrpClient,
    transport::{
        HttpMethod, HttpRequest, HttpResponse, HttpTransport, TransportError, TransportErrorKind,
    },
};
use num_bigint::BigUint;
use serde_json::{Value, json};
use url::Url;

const AUTHORIZE: &str = "https://identity.kmd.dk/adfs/oauth2/authorize/?client_id=synthetic-client&redirect_uri=https%3A%2F%2Fapp.studica.dk%2F&response_type=code&state=synthetic-oauth-state";
const REDIRECT_PREFIX: &str = "https://app.studica.dk/";

#[derive(Clone, Default)]
struct MockTransport {
    responses: Arc<Mutex<VecDeque<HttpResponse>>>,
    requests: Arc<Mutex<Vec<HttpRequest>>>,
}

impl MockTransport {
    fn new(responses: impl IntoIterator<Item = HttpResponse>) -> Self {
        Self {
            responses: Arc::new(Mutex::new(responses.into_iter().collect())),
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl HttpTransport for MockTransport {
    fn execute(
        &self,
        request: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, TransportError>> + Send {
        self.requests.lock().unwrap().push(request.clone());
        let response = self.responses.lock().unwrap().pop_front().ok_or_else(|| {
            TransportError::new(
                "synthetic response queue exhausted",
                TransportErrorKind::Other,
            )
        });
        std::future::ready(response)
    }
}

fn json_response(status: u16, value: Value) -> HttpResponse {
    HttpResponse::new(status, serde_json::to_vec(&value).unwrap())
}

fn empty_response(status: u16) -> HttpResponse {
    HttpResponse::new(status, Vec::new())
}

fn redirect(status: u16, location: &str) -> HttpResponse {
    empty_response(status).with_header("Location", location)
}

fn html(bytes: &'static [u8]) -> HttpResponse {
    HttpResponse::new(200, bytes.to_vec())
}

fn core() -> Value {
    serde_json::from_str(include_str!("fixtures/core_fixtures.json")).unwrap()
}

fn core_response(core: &Value, name: &str) -> HttpResponse {
    json_response(200, core[name].clone())
}

fn start_responses(_core: &Value) -> Vec<HttpResponse> {
    vec![
        redirect(
            302,
            "https://identity.kmd.dk/adfs/oauth2/authorize/?RedirectToIdentityProvider=unilogin-idp-prod&state=synthetic-oauth-state",
        ),
        redirect(
            302,
            "https://idpproxy.identity.kmd.dk/saml/v1.0/ServiceProviderInitiatedLogin/unilogin-idp-prod?SAMLRequest=synthetic-request&RelayState=synthetic-relay",
        ),
        redirect(
            302,
            "https://broker.unilogin.dk/auth/realms/broker/protocol/saml-stil?SAMLRequest=synthetic-request&RelayState=synthetic-relay",
        ),
        html(include_bytes!("fixtures/broker_select.html")),
        redirect(
            303,
            "https://broker.unilogin.dk/auth/realms/broker/broker/nemlogin3/login?session_code=synthetic-session",
        ),
        redirect(
            302,
            "https://login.nemlog-in.dk/idp/saml/3.0/?SAMLRequest=synthetic-request&RelayState=synthetic-relay",
        ),
        redirect(
            307,
            "https://nemlog-in.mitid.dk/idp/saml/3.0/?SAMLRequest=synthetic-request&RelayState=synthetic-relay",
        ),
        redirect(302, "/login/mitid"),
        html(include_bytes!("fixtures/nemlogin_bootstrap.html")),
        html(include_bytes!("fixtures/nemlogin_initialize.json")),
    ]
}

fn begin_responses(core: &Value) -> Vec<HttpResponse> {
    vec![
        core_response(core, "session"),
        empty_response(200),
        core_response(core, "nextApp"),
        core_response(core, "initAuth"),
    ]
}

fn finish_responses(core: &Value, expected_m2: &str) -> Vec<HttpResponse> {
    vec![
        core_response(core, "srpInit"),
        json_response(200, json!({"m2": {"value": expected_m2}})),
        empty_response(204),
        core_response(core, "nextFinal"),
        core_response(core, "finalization"),
    ]
}

fn return_responses(nemlogin_completion: HttpResponse) -> Vec<HttpResponse> {
    vec![
        nemlogin_completion,
        redirect(
            302,
            "https://broker.unilogin.dk/auth/realms/broker/login-actions/post-broker-login?client_id=synthetic-client&tab_id=synthetic-tab&client_data=synthetic-client-data",
        ),
        html(include_bytes!("fixtures/broker_post_login.html")),
        redirect(
            302,
            "https://broker.unilogin.dk/auth/realms/broker/broker/after-post-broker-login?session_code=synthetic-session",
        ),
        html(include_bytes!("fixtures/saml_after_broker.html")),
        html(include_bytes!("fixtures/saml_idpproxy.html")),
        redirect(
            302,
            "https://app.studica.dk:443/?code=synthetic-oauth-code&state=synthetic-oauth-state",
        ),
    ]
}

struct ExpectedProof {
    m2: String,
    flow_proof: String,
    encrypted: String,
}

fn expected_proof() -> ExpectedProof {
    let password = app_password("cmVzcG9uc2U=", "synthetic-flow-key").unwrap();
    let srp = SrpClient::from_private_key(BigUint::from(1u8))
        .unwrap()
        .derive_session(
            "aabbccdd",
            "2",
            &password,
            "synthetic-authenticator-session",
        )
        .unwrap();
    let values = FlowValues {
        authenticator_session_id: "synthetic-authenticator-session",
        authenticator_session_flow_key: "synthetic-flow-key",
        client_hash: "aabbcc",
        eafe_hash: "synthetic-eafe-hash",
        broker_security_context: "synthetic-broker-context",
        reference_text_header: "Log in to",
        reference_text_body: "Synthetic service",
        service_provider_name: "Synthetic service",
    };
    ExpectedProof {
        m2: srp.expected_server_proof_hex(),
        flow_proof: create_flow_value_proof(srp.session_key_bytes(), &values.proof_data()).unwrap(),
        encrypted: encrypt_response_signature(srp.session_key_bytes(), "c2lnbmF0dXJl", [42; 16])
            .unwrap(),
    }
}

fn deterministic_random() -> impl FnMut(&mut [u8]) + Send + 'static {
    let mut calls = 0usize;
    move |output: &mut [u8]| {
        calls += 1;
        if calls == 1 {
            output.fill(0);
            output[31] = 1;
        } else {
            output.fill(42);
        }
    }
}

async fn start_with(responses: Vec<HttpResponse>) -> (StudicaLogin<MockTransport>, MockTransport) {
    let transport = MockTransport::new(responses);
    let login = StudicaLogin::start_with_random_source(
        transport.clone(),
        Url::parse(AUTHORIZE).unwrap(),
        Url::parse(REDIRECT_PREFIX).unwrap(),
        deterministic_random(),
    )
    .await
    .unwrap();
    (login, transport)
}

fn field<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    request
        .form
        .as_ref()?
        .iter()
        .find_map(|(field, value)| (field == name).then_some(value.as_str()))
}

fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str())
}

#[tokio::test]
async fn synthetic_chain_returns_code_without_calling_studica() {
    let core = core();
    let proof = expected_proof();
    let mut responses = start_responses(&core);
    responses.extend(begin_responses(&core));
    responses.extend([
        core_response(&core, "pollTqr"),
        core_response(&core, "pollVerified"),
        core_response(&core, "pollApproved"),
    ]);
    responses.extend(finish_responses(&core, &proof.m2));
    responses.extend(return_responses(html(include_bytes!(
        "fixtures/saml_nemlogin.html"
    ))));
    let (login, transport) = start_with(responses).await;
    let mut login = login
        .with_risk_data(RiskData::default().with_platform_version("synthetic-platform-version"));
    assert_eq!(login.state(), StudicaLoginState::NeedsUsername);

    assert!(matches!(
        login.submit_username("synthetic-user").await.unwrap(),
        AppChallenge::OpenApp
    ));
    let PollOutcome::Pending(first) = login.poll().await.unwrap() else {
        panic!("expected a TQR challenge")
    };
    assert!(matches!(first.challenge, AppChallenge::Qr(_)));
    let PollOutcome::Pending(second) = login.poll().await.unwrap() else {
        panic!("expected channel verification")
    };
    assert!(matches!(second.challenge, AppChallenge::AwaitingApproval));
    assert!(matches!(login.poll().await.unwrap(), PollOutcome::Approved));

    let response = login.finish().await.unwrap();
    assert_eq!(response.code(), "synthetic-oauth-code");
    assert_eq!(response.state(), "synthetic-oauth-state");
    assert!(!format!("{response:?}").contains("synthetic-oauth-code"));
    assert!(!format!("{response:?}").contains("synthetic-oauth-state"));
    assert_eq!(login.state(), StudicaLoginState::Finished);

    let requests = transport.requests();
    assert_eq!(requests.len(), 29);
    assert_eq!(requests[0].method, HttpMethod::Get);
    assert_eq!(requests[0].url.as_str(), AUTHORIZE);
    assert!(
        requests[4]
            .url
            .path()
            .ends_with("/login-actions/authenticate")
    );
    assert!(
        requests[4]
            .url
            .query()
            .unwrap()
            .contains("execution=synthetic-execution")
    );
    assert_eq!(field(&requests[4], "selectedIdp"), Some("nemlogin3"));
    assert_eq!(requests[9].url.path(), "/login/mitid/initialize");
    assert_eq!(
        field(&requests[9], "__RequestVerificationToken"),
        Some("synthetic-verification-token")
    );
    assert_eq!(
        field(&requests[9], "SessionStorageActiveSessionUuid"),
        Some("00000000-0000-4000-8000-000000000001")
    );
    assert_eq!(
        field(&requests[9], "SessionStorageActiveChallenge"),
        Some("synthetic-challenge")
    );
    assert_eq!(
        header(&requests[9], "X-Requested-With"),
        Some("XMLHttpRequest")
    );

    assert_eq!(
        requests[10].url.as_str(),
        "https://www.mitid.dk/mitid-core-client-backend/v1/authentication-sessions/synthetic-authentication-session"
    );
    assert_eq!(
        header(&requests[10], "Origin"),
        Some("https://nemlog-in.mitid.dk")
    );
    assert_eq!(
        header(&requests[10], "X-Correlation-ID"),
        Some("synthetic-correlation-id")
    );
    assert_eq!(
        requests[11].body,
        Some(json!({"identityClaim": "synthetic-user"}))
    );
    assert_eq!(requests[13].body, Some(json!({})));
    assert_eq!(
        header(&requests[13], "MITID-CH-UA-Platform-Version"),
        Some("synthetic-platform-version")
    );
    assert_eq!(requests[14].body.as_ref().unwrap()["updateCount"], 0);
    assert_eq!(requests[15].body.as_ref().unwrap()["updateCount"], 1);
    assert_eq!(requests[16].body.as_ref().unwrap()["updateCount"], 2);
    assert_eq!(requests[17].body.as_ref().unwrap()["randomA"]["value"], "2");
    assert!(
        requests[17]
            .body
            .as_ref()
            .unwrap()
            .get("riskdata")
            .is_none()
    );
    assert_eq!(
        requests[18].body.as_ref().unwrap()["flowValueProof"],
        json!({"value": proof.flow_proof})
    );
    assert_eq!(
        requests[19].body.as_ref().unwrap()["encAuth"],
        json!(proof.encrypted)
    );
    assert_eq!(requests[20].body, Some(json!({"combinationId": ""})));
    assert_eq!(requests[21].body, Some(json!({})));
    assert_eq!(
        field(&requests[22], "MitIDAuthCode"),
        Some("synthetic-mitid-authorization-code")
    );
    assert_eq!(field(&requests[22], "MitIDUseConfirmed"), Some("True"));
    assert_eq!(
        field(&requests[23], "SAMLResponse"),
        Some("synthetic-nemlogin-saml-response")
    );
    assert_eq!(requests[25].form, Some(Vec::new()));
    assert_eq!(
        field(&requests[27], "SAMLResponse"),
        Some("synthetic-broker-saml-response")
    );
    assert_eq!(
        field(&requests[28], "SAMLResponse"),
        Some("synthetic-kmd-saml-response")
    );
    assert!(requests.iter().all(|request| {
        request.url.host_str() != Some("app.studica.dk")
            && request.url.host_str() != Some("security-check.stil.dk")
    }));
}

#[tokio::test]
async fn bot_challenge_is_detected_without_following_it() {
    let transport = MockTransport::new([redirect(302, "https://security-check.stil.dk/challenge")]);
    let result = StudicaLogin::start(
        transport.clone(),
        Url::parse(AUTHORIZE).unwrap(),
        Url::parse(REDIRECT_PREFIX).unwrap(),
    )
    .await;
    assert!(matches!(result, Err(MitIdError::BotChallenge)));
    assert_eq!(transport.requests().len(), 1);
}

#[tokio::test]
async fn unexpected_page_has_a_hop_and_never_echoes_its_body() {
    let core = core();
    let transport = MockTransport::new({
        let mut responses = start_responses(&core);
        responses[3] = html(include_bytes!("fixtures/unexpected.html"));
        responses
    });
    let error = StudicaLogin::start(
        transport,
        Url::parse(AUTHORIZE).unwrap(),
        Url::parse(REDIRECT_PREFIX).unwrap(),
    )
    .await
    .unwrap_err();
    let rendered = format!("{error:?} {error}");
    assert!(matches!(
        error,
        MitIdError::UnexpectedPage {
            step: "selecting NemLog-in at the Unilogin broker"
        }
    ));
    assert!(!rendered.contains("synthetic-sensitive-body-that-must-not-leak"));
}

#[tokio::test]
async fn cancelled_rejected_and_expired_polls_are_typed_errors() {
    let cases = [
        ("cancelled", "cancelled"),
        ("rejected", "rejected"),
        ("expired", "expired"),
    ];
    for (status, expected) in cases {
        let core = core();
        let mut responses = start_responses(&core);
        responses.extend(begin_responses(&core));
        responses.push(json_response(200, json!({"status": status})));
        let (mut login, _) = start_with(responses).await;
        login.submit_username("synthetic-user").await.unwrap();
        let error = login.poll().await.unwrap_err();
        match expected {
            "cancelled" => assert!(matches!(error, MitIdError::UserCancelled { .. })),
            "rejected" => assert!(matches!(error, MitIdError::AuthenticationRejected { .. })),
            "expired" => assert!(matches!(error, MitIdError::AuthenticationExpired { .. })),
            _ => unreachable!(),
        }
        assert!(!format!("{error:?} {error}").contains("synthetic-ticket"));
        assert_eq!(login.state(), StudicaLoginState::Failed);
    }
}

#[tokio::test]
async fn nemlogin_error_is_typed_and_does_not_echo_error_or_code_values() {
    let core = core();
    let proof = expected_proof();
    let mut responses = start_responses(&core);
    responses.extend(begin_responses(&core));
    responses.push(core_response(&core, "pollApproved"));
    responses.extend(finish_responses(&core, &proof.m2));
    responses.extend(return_responses(html(include_bytes!(
        "fixtures/nemlogin_error.html"
    ))));
    let (mut login, _) = start_with(responses).await;
    login.submit_username("synthetic-user").await.unwrap();
    assert!(matches!(login.poll().await.unwrap(), PollOutcome::Approved));
    let error = login.finish().await.unwrap_err();
    assert!(matches!(
        error,
        MitIdError::NemLoginFailed {
            step: "returning the MitID code to NemLog-in"
        }
    ));
    let rendered = format!("{error:?} {error}");
    assert!(!rendered.contains("synthetic-core-error"));
    assert!(!rendered.contains("synthetic-mitid-authorization-code"));
}

async fn start_error(responses: Vec<HttpResponse>) -> MitIdError {
    StudicaLogin::start_with_random_source(
        MockTransport::new(responses),
        Url::parse(AUTHORIZE).unwrap(),
        Url::parse(REDIRECT_PREFIX).unwrap(),
        deterministic_random(),
    )
    .await
    .unwrap_err()
}

#[tokio::test]
async fn idp_selection_page_must_be_the_broker_saml_endpoint() {
    let mut responses = start_responses(&core());
    responses[2] = redirect(
        302,
        "https://broker.unilogin.dk/auth/realms/broker/protocol/other?SAMLRequest=synthetic-request",
    );
    assert!(matches!(
        start_error(responses).await,
        MitIdError::UnexpectedPage {
            step: "selecting NemLog-in at the Unilogin broker"
        }
    ));
}

#[tokio::test]
async fn nemlogin_bootstrap_page_must_be_the_mitid_login_path() {
    let mut responses = start_responses(&core());
    responses[7] = redirect(302, "/login/other");
    assert!(matches!(
        start_error(responses).await,
        MitIdError::UnexpectedPage {
            step: "initializing the NemLog-in MitID client"
        }
    ));
}

#[tokio::test]
async fn temporary_redirect_after_a_form_post_is_not_downgraded_to_get() {
    let mut responses = start_responses(&core());
    responses[4] = redirect(
        307,
        "https://broker.unilogin.dk/auth/realms/broker/broker/nemlogin3/login?session_code=synthetic-session",
    );
    assert!(matches!(
        start_error(responses).await,
        MitIdError::UnexpectedPage {
            step: "selecting NemLog-in at the Unilogin broker"
        }
    ));
}

#[tokio::test]
async fn bot_challenge_final_url_is_detected() {
    let responses = vec![
        html(include_bytes!("fixtures/broker_select.html"))
            .with_final_url(Url::parse("https://security-check.stil.dk/challenge").unwrap()),
    ];
    assert!(matches!(
        start_error(responses).await,
        MitIdError::BotChallenge
    ));
}

#[tokio::test]
async fn service_provider_is_available_after_submitting_the_username() {
    let core = core();
    let mut responses = start_responses(&core);
    responses.extend(begin_responses(&core));
    let (mut login, _) = start_with(responses).await;
    assert!(login.service_provider().is_none());
    login.submit_username("synthetic-user").await.unwrap();
    assert_eq!(
        login.service_provider().map(|provider| provider.name()),
        Some("Synthetic service")
    );
}

async fn finish_error(return_chain: Vec<HttpResponse>) -> MitIdError {
    let core = core();
    let proof = expected_proof();
    let mut responses = start_responses(&core);
    responses.extend(begin_responses(&core));
    responses.push(core_response(&core, "pollApproved"));
    responses.extend(finish_responses(&core, &proof.m2));
    responses.extend(return_chain);
    let (mut login, _) = start_with(responses).await;
    login.submit_username("synthetic-user").await.unwrap();
    assert!(matches!(login.poll().await.unwrap(), PollOutcome::Approved));
    let error = login.finish().await.unwrap_err();
    assert_eq!(login.state(), StudicaLoginState::Failed);
    error
}

#[tokio::test]
async fn nemlogin_cancellation_on_return_is_a_user_cancellation() {
    let error = finish_error(vec![html(
        br#"<form action="/login/mitid" method="post">
            <input name="MitIDAuthenticationCancelled" type="hidden" value="true">
        </form>"#,
    )])
    .await;
    assert!(matches!(
        error,
        MitIdError::UserCancelled {
            step: "returning the MitID code to NemLog-in"
        }
    ));
}

#[tokio::test]
async fn nemlogin_return_page_without_saml_response_fails_typed() {
    let error = finish_error(vec![html(b"<p>no form</p>")]).await;
    assert!(matches!(
        error,
        MitIdError::NemLoginFailed {
            step: "returning the MitID code to NemLog-in"
        }
    ));
}

#[tokio::test]
async fn broker_form_without_saml_is_only_posted_from_post_broker_login() {
    let mut chain = return_responses(html(include_bytes!("fixtures/saml_nemlogin.html")));
    chain[4] = html(include_bytes!("fixtures/broker_post_login.html"));
    let error = finish_error(chain).await;
    assert!(matches!(
        error,
        MitIdError::UnexpectedPage {
            step: "returning the SAML response through Unilogin"
        }
    ));
}
