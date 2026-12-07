//! Offline real-login/source integration tests. Fixtures and loopback servers only.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::settings::Settings;
use jiff::civil::datetime;
use mitid_auth::crypto::app_password;
use mitid_auth::flow::AppChallenge;
use mitid_auth::srp::SrpClient;
use mitid_auth::transport::TransportErrorKind;
use num_bigint::BigUint;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;
use studica_core::poller::{PollOutcome as CorePollOutcome, Poller};
use studica_core::{Cache, ScheduleSource};
use tokio::sync::Notify;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const AUTHORIZE: &str = "https://identity.kmd.dk/adfs/oauth2/authorize/";
const STUDENT_ID: &str = "c0ce5064-47a7-a35f-f06f-75908594a533";
const SCHOOL_CODE: &str = "<school-code>";
const CORE: &str = include_str!("../../../mitid-auth/tests/fixtures/core_fixtures.json");
const BROKER_SELECT: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/broker_select.html");
const NEMLOGIN_BOOTSTRAP: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/nemlogin_bootstrap.html");
const NEMLOGIN_INITIALIZE: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/nemlogin_initialize.json");
const SAML_NEMLOGIN: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/saml_nemlogin.html");
const BROKER_POST_LOGIN: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/broker_post_login.html");
const SAML_AFTER_BROKER: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/saml_after_broker.html");
const SAML_IDPPROXY: &[u8] =
    include_bytes!("../../../mitid-auth/tests/fixtures/saml_idpproxy.html");
const AVAILABLE_SCHOOLS: &str = include_str!("../../../../fixtures/available-schools.json");
const CLAIMS: &str = include_str!("../../../../fixtures/authorization-claims.json");
const PROFILE: &str = include_str!("../../../../fixtures/student-profile.json");
const SESSION_PLAN: &str = include_str!("../../../../fixtures/session-plan.json");
const EMPLOYEE_NAMES: &str = include_str!("../../../../fixtures/employee-names.json");
const ROOM_DESIGNATIONS: &str = include_str!("../../../../fixtures/room-designations.json");
const SCHOOL_HOURS: &str = include_str!("../../../../fixtures/school-hour-entry-times.json");

#[derive(Clone, Default)]
struct ReplayTransport {
    responses: Arc<Mutex<VecDeque<HttpResponse>>>,
    oauth_state: Arc<Mutex<Option<String>>>,
    rewrite_state: bool,
    poll_gate: Option<(Arc<Notify>, Arc<Notify>)>,
}

impl ReplayTransport {
    fn new(responses: Vec<HttpResponse>, rewrite_state: bool) -> Self {
        Self {
            responses: Arc::new(Mutex::new(responses.into_iter().collect())),
            oauth_state: Arc::new(Mutex::new(None)),
            rewrite_state,
            poll_gate: None,
        }
    }

    fn gated(mut self) -> (Self, Arc<Notify>, Arc<Notify>) {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        self.poll_gate = Some((started.clone(), release.clone()));
        (self, started, release)
    }
}

impl HttpTransport for ReplayTransport {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        if request.url.host_str() == Some("identity.kmd.dk")
            && request.url.path() == "/adfs/oauth2/authorize/"
            && request
                .url
                .query_pairs()
                .any(|(name, _)| name == "code_challenge")
            && let Some(state) = request
                .url
                .query_pairs()
                .find_map(|(name, value)| (name == "state").then_some(value.into_owned()))
        {
            *self.oauth_state.lock().unwrap() = Some(state);
        }
        if request.url.path().ends_with("/poll")
            && let Some((started, release)) = &self.poll_gate
        {
            started.notify_one();
            release.notified().await;
        }
        let mut response = self.responses.lock().unwrap().pop_front().ok_or_else(|| {
            TransportError::new("test response queue exhausted", TransportErrorKind::Other)
        })?;
        if self.rewrite_state
            && let Some(location) = response.header("Location").map(str::to_owned)
            && let Ok(mut target) = Url::parse(&location)
            && target.host_str() == Some("app.studica.dk")
        {
            let state = self.oauth_state.lock().unwrap().clone().unwrap();
            let code = target
                .query_pairs()
                .find_map(|(name, value)| (name == "code").then_some(value.into_owned()))
                .unwrap();
            target.query_pairs_mut().clear();
            target
                .query_pairs_mut()
                .append_pair("code", &code)
                .append_pair("state", &state);
            let replacement = target.to_string();
            for header in &mut response.headers {
                if header.name.eq_ignore_ascii_case("Location") {
                    header.value = replacement.clone();
                }
            }
        }
        Ok(response)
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
    serde_json::from_str(CORE).unwrap()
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
        html(BROKER_SELECT),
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
        html(NEMLOGIN_BOOTSTRAP),
        html(NEMLOGIN_INITIALIZE),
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

fn finish_responses(core: &Value) -> Vec<HttpResponse> {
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
    vec![
        core_response(core, "srpInit"),
        json_response(
            200,
            json!({"m2": {"value": srp.expected_server_proof_hex()}}),
        ),
        empty_response(204),
        core_response(core, "nextFinal"),
        core_response(core, "finalization"),
    ]
}

fn happy_responses() -> Vec<HttpResponse> {
    let core = core();
    let mut responses = start_responses(&core);
    responses.extend(begin_responses(&core));
    responses.extend([
        core_response(&core, "pollTqr"),
        core_response(&core, "pollVerified"),
        core_response(&core, "pollApproved"),
    ]);
    responses.extend(finish_responses(&core));
    responses.extend([
        html(SAML_NEMLOGIN),
        redirect(302, "https://broker.unilogin.dk/auth/realms/broker/login-actions/post-broker-login?client_id=synthetic-client&tab_id=synthetic-tab&client_data=synthetic-client-data"),
        html(BROKER_POST_LOGIN),
        redirect(302, "https://broker.unilogin.dk/auth/realms/broker/broker/after-post-broker-login?session_code=synthetic-session"),
        html(SAML_AFTER_BROKER),
        html(SAML_IDPPROXY),
        redirect(302, "https://app.studica.dk:443/?code=synthetic-oauth-code&state=synthetic-oauth-state"),
    ]);
    responses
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

fn endpoints(server: &MockServer) -> RealEndpoints {
    RealEndpoints::for_test(
        Url::parse(AUTHORIZE).unwrap(),
        Url::parse(&format!("{}/token", server.uri())).unwrap(),
        Url::parse(&format!("{}/", server.uri())).unwrap(),
    )
}

fn control_for(
    server: &MockServer,
    settings: Settings,
    store: TokenStore,
) -> (RealControl, SharedSettings) {
    control_for_with_paths(server, settings, store, None, None)
}

fn control_for_with_paths(
    server: &MockServer,
    settings: Settings,
    store: TokenStore,
    lookup_cache_path: Option<PathBuf>,
    sign_out_marker: Option<PathBuf>,
) -> (RealControl, SharedSettings) {
    let settings = settings::shared(settings);
    let (control, _) = RealControl::new(
        endpoints(server),
        settings.clone(),
        None,
        store,
        lookup_cache_path,
        sign_out_marker,
    )
    .unwrap();
    (control, settings)
}

fn token_response(access: &str, refresh: &str, expires_in: u64) -> Value {
    json!({
        "access_token": access,
        "expires_in": expires_in,
        "refresh_token": refresh,
        "refresh_token_expires_in": "7200",
        "token_type": "Bearer"
    })
}

async fn mount_token(server: &MockServer, response: Value) {
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .mount(server)
        .await;
}

async fn exchange_tokens(
    server: &MockServer,
    control: &RealControl,
    access: &str,
    refresh: &str,
    expires_in: u64,
) {
    mount_token(server, token_response(access, refresh, expires_in)).await;
    let oauth = OAuthClient::new(control.endpoints.oauth.clone()).unwrap();
    let verifier = PkceVerifier::generate();
    let tokens = oauth
        .exchange_code("synthetic-oauth-code", &verifier)
        .await
        .unwrap();
    control.install_tokens(tokens).await.unwrap();
    server.reset().await;
}

async fn mount_bootstrap(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(AVAILABLE_SCHOOLS, "application/json"),
        )
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AuthorizationClaims"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(CLAIMS, "application/json"))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-students/StudentProfileForStudent"))
        .and(query_param("studentId", STUDENT_ID))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PROFILE, "application/json"))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_lookups(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api-school-administration/EmployeeNames"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(EMPLOYEE_NAMES, "application/json"))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-school-administration/RoomDesignations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(ROOM_DESIGNATIONS, "application/json"),
        )
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(
            "/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SCHOOL_HOURS, "application/json"))
        .expect(1)
        .mount(server)
        .await;
}

/// Every successful schedule fetch also reads the school calendar and the published exams.
async fn mount_calendar_and_exams(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api-school-administration/CalendarEventsPlan"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("[]", "application/json"))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-xprs-basis/PublishedExamsForStudent"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("[]", "application/json"))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_plan(server: &MockServer, access: &str, status: u16) {
    Mock::given(method("GET"))
        .and(path("/api-programmes/SessionPlan"))
        .and(header("authorization", format!("Bearer {access}")))
        .respond_with(if status == 200 {
            ResponseTemplate::new(200).set_body_raw(SESSION_PLAN, "application/json")
        } else {
            ResponseTemplate::new(status)
        })
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_schedule(server: &MockServer, access: &str) {
    mount_plan(server, access, 200).await;
    mount_lookups(server).await;
    mount_calendar_and_exams(server).await;
}

fn cached_settings() -> Settings {
    Settings {
        school_code: Some(SCHOOL_CODE.to_owned()),
        student_entity_id: Some(STUDENT_ID.to_owned()),
        ..Settings::default()
    }
}

#[tokio::test]
async fn synthetic_login_to_tokens_and_real_poller_snapshot() {
    let server = MockServer::start().await;
    mount_token(&server, token_response("test-access", "test-refresh", 3600)).await;
    mount_bootstrap(&server).await;
    mount_schedule(&server, "test-access").await;
    let store = TokenStore::in_memory();
    let (control, settings) = control_for(&server, Settings::default(), store.clone());
    let (events, mut event_receiver) = mpsc::channel(32);
    let (_cancel_sender, mut cancel_receiver) = mpsc::channel(1);

    let prepared = drive_login(
        control.clone(),
        ReplayTransport::new(happy_responses(), true),
        deterministic_random(),
        1,
        "synthetic-user",
        &mut cancel_receiver,
        LoginSink {
            events,
            wake: Arc::new(|| {}),
        },
    )
    .await
    .unwrap();
    assert_eq!(prepared, Prepare::Ready);
    let stored = store.load().unwrap().unwrap();
    assert_eq!(stored.expose_secret(), "test-refresh");
    assert!(stored.refresh_expires_at().is_some());
    let settings = settings::lock(&settings).clone();
    assert_eq!(settings.school_code.as_deref(), Some(SCHOOL_CODE));
    assert_eq!(settings.student_entity_id.as_deref(), Some(STUDENT_ID));

    let mut saw_qr = false;
    let mut saw_approval = false;
    while let Ok(event) = event_receiver.try_recv() {
        match event {
            BackendEvent::LoginPending { attempt, pending } => {
                assert_eq!(attempt, 1);
                saw_qr |= matches!(pending.challenge, AppChallenge::Qr(_));
            }
            BackendEvent::LoginApproved { attempt } => {
                assert_eq!(attempt, 1);
                saw_approval = true;
            }
            _ => {}
        }
    }
    assert!(saw_qr && saw_approval);

    let cache = Cache::open_in_memory().unwrap();
    let (messages, _message_receiver) = mpsc::channel(8);
    let mut poller = Poller::new(RealSource::with_microsoft(control, None), cache, messages);
    let outcome = poller
        .sync(datetime(2026, 11, 9, 12, 0, 0, 0), &mut rand::rng())
        .await
        .unwrap();
    assert!(matches!(outcome, CorePollOutcome::Baseline { .. }));
    let snapshot = poller
        .cache()
        .load_snapshot("2026-11-09".parse().unwrap(), "2026-11-22".parse().unwrap())
        .unwrap();
    assert_eq!(snapshot.lessons.len(), 3);
    server.verify().await;
}

#[tokio::test]
async fn callback_state_mismatch_is_rejected_before_token_exchange() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, Settings::default(), store.clone());
    let (events, _event_receiver) = mpsc::channel(32);
    let (_cancel_sender, mut cancel_receiver) = mpsc::channel(1);
    let error = drive_login(
        control,
        ReplayTransport::new(happy_responses(), false),
        deterministic_random(),
        7,
        "synthetic-user",
        &mut cancel_receiver,
        LoginSink {
            events,
            wake: Arc::new(|| {}),
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(error, LoginDriveError::StateMismatch));
    assert!(store.load().unwrap().is_none());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn cancellation_aborts_a_pending_poll_without_storing_tokens() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, Settings::default(), store.clone());
    let (transport, started, _release) = ReplayTransport::new(happy_responses(), true).gated();
    let (events, _event_receiver) = mpsc::channel(32);
    let (cancel_sender, mut cancel_receiver) = mpsc::channel(1);
    let driver = drive_login(
        control,
        transport,
        deterministic_random(),
        11,
        "synthetic-user",
        &mut cancel_receiver,
        LoginSink {
            events,
            wake: Arc::new(|| {}),
        },
    );
    let cancel = async {
        tokio::time::timeout(Duration::from_secs(1), started.notified())
            .await
            .unwrap();
        cancel_sender.send(11).await.unwrap();
    };
    let (result, ()) = tokio::join!(driver, cancel);
    assert!(matches!(result, Err(LoginDriveError::Cancelled)));
    assert!(store.load().unwrap().is_none());
}

#[tokio::test]
async fn startup_refresh_is_silent_and_persists_rotation() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    store.save(&SessionToken::new("old-refresh")).unwrap();
    let (control, settings) = control_for(&server, cached_settings(), store.clone());
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=old-refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_response(
            "new-access",
            "rotated-refresh",
            3600,
        )))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(control.prepare().await.unwrap(), Prepare::Ready);
    assert!(control.has_access_token().await);
    assert_eq!(
        store.load().unwrap().unwrap().expose_secret(),
        "rotated-refresh"
    );
    control.sign_out().await.unwrap();
    assert!(store.load().unwrap().is_none());
    assert_eq!(control.prepare().await.unwrap(), Prepare::SignedOut);
    {
        let settings = settings::lock(&settings);
        assert_eq!(settings.school_code, None);
        assert_eq!(settings.student_entity_id, None);
    }
    server.verify().await;
}

#[tokio::test]
async fn expired_refresh_token_is_cleared_and_requires_login() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    store.save(&SessionToken::new("expired-refresh")).unwrap();
    let (control, _) = control_for(&server, cached_settings(), store.clone());
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error":"invalid_grant"})))
        .expect(1)
        .mount(&server)
        .await;
    let error = control.prepare().await.unwrap_err();
    assert!(matches!(
        error,
        RealError::Auth(AuthError::RefreshTokenExpired)
    ));
    assert!(store.load().unwrap().is_none());
    server.verify().await;
}

#[tokio::test]
async fn near_expiry_access_token_refreshes_before_the_first_api_poll() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, cached_settings(), store.clone());
    exchange_tokens(&server, &control, "old-access", "old-refresh", 0).await;
    mount_token(&server, token_response("new-access", "new-refresh", 3600)).await;
    mount_schedule(&server, "new-access").await;
    let snapshot = RealSource::with_microsoft(control, None)
        .fetch("2026-11-16".parse().unwrap(), "2026-11-22".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(snapshot.lessons.len(), 3);
    assert_eq!(
        store.load().unwrap().unwrap().expose_secret(),
        "new-refresh"
    );
    server.verify().await;
}

#[tokio::test]
async fn unauthorized_poll_forces_one_refresh_and_retries_with_the_new_session() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, cached_settings(), store.clone());
    exchange_tokens(&server, &control, "stale-access", "old-refresh", 3600).await;
    mount_token(
        &server,
        token_response("fresh-access", "rotated-refresh", 3600),
    )
    .await;
    mount_plan(&server, "stale-access", 401).await;
    mount_schedule(&server, "fresh-access").await;
    let snapshot = RealSource::with_microsoft(control, None)
        .fetch("2026-11-16".parse().unwrap(), "2026-11-22".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(snapshot.lessons.len(), 3);
    assert_eq!(
        store.load().unwrap().unwrap().expose_secret(),
        "rotated-refresh"
    );
    server.verify().await;
}

#[tokio::test]
async fn multiple_schools_require_a_choice_before_identity_verification() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, settings) = control_for(&server, Settings::default(), store);
    exchange_tokens(&server, &control, "access", "refresh", 3600).await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"schoolCode":"school-one","schoolName":"School One"},
            {"schoolCode":"school-two","schoolName":"School Two"}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let Prepare::Schools(choices) = control.prepare().await.unwrap() else {
        panic!("expected school choices");
    };
    assert_eq!(choices.len(), 2);
    control.select_school("school-two").await.unwrap();

    let mut claims: Value = serde_json::from_str(CLAIMS).unwrap();
    claims["schoolCode"] = json!("school-two");
    let mut profile: Value = serde_json::from_str(PROFILE).unwrap();
    profile["schoolCode"] = json!("school-two");
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AuthorizationClaims"))
        .respond_with(ResponseTemplate::new(200).set_body_json(claims))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-students/StudentProfileForStudent"))
        .respond_with(ResponseTemplate::new(200).set_body_json(profile))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(control.prepare().await.unwrap(), Prepare::Ready);
    let settings = settings::lock(&settings).clone();
    assert_eq!(settings.school_code.as_deref(), Some("school-two"));
    assert_eq!(settings.student_entity_id.as_deref(), Some(STUDENT_ID));
    server.verify().await;
}

#[tokio::test]
async fn prepare_forces_a_refresh_and_retries_an_unauthorized_bootstrap() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, Settings::default(), store.clone());
    exchange_tokens(&server, &control, "stale-access", "old-refresh", 3600).await;
    mount_token(
        &server,
        token_response("fresh-access", "rotated-refresh", 3600),
    )
    .await;
    // The access token looks fresh locally but the server rejects it (for example after the
    // laptop slept through its expiry): prepare must force one refresh instead of reporting
    // an expired session over a perfectly valid refresh token.
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .and(header("authorization", "Bearer stale-access"))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .and(header("authorization", "Bearer fresh-access"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(AVAILABLE_SCHOOLS, "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AuthorizationClaims"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(CLAIMS, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-students/StudentProfileForStudent"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PROFILE, "application/json"))
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(control.prepare().await.unwrap(), Prepare::Ready);
    assert_eq!(
        store.load().unwrap().unwrap().expose_secret(),
        "rotated-refresh"
    );
    server.verify().await;
}

#[tokio::test]
async fn an_unverified_school_choice_is_not_persisted_and_the_picker_reopens() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, settings) = control_for(&server, Settings::default(), store.clone());
    exchange_tokens(&server, &control, "access", "refresh", 3600).await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"schoolCode": "school-one", "schoolName": "School One"},
            {"schoolCode": "school-two", "schoolName": "School Two"}
        ])))
        .expect(2)
        .mount(&server)
        .await;
    let Prepare::Schools(choices) = control.prepare().await.unwrap() else {
        panic!("expected school choices");
    };
    assert_eq!(choices.len(), 2);
    control.select_school("school-two").await.unwrap();

    // The claims belong to a different school: no student profile can verify for school-two.
    let mut claims: Value = serde_json::from_str(CLAIMS).unwrap();
    claims["schoolCode"] = json!("school-one");
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AuthorizationClaims"))
        .respond_with(ResponseTemplate::new(200).set_body_json(claims))
        .expect(1)
        .mount(&server)
        .await;

    let error = control.prepare().await.unwrap_err();
    assert!(matches!(error, RealError::NoStudent));
    let current = settings::lock(&settings).clone();
    assert_eq!(
        current.school_code, None,
        "an unverified school choice must not pin settings.toml"
    );

    // The dead candidate is dropped, so the next prepare rediscovers the schools and reopens
    // the picker instead of retrying school-two forever.
    let Prepare::Schools(choices) = control.prepare().await.unwrap() else {
        panic!("expected the school picker again");
    };
    assert_eq!(choices.len(), 2);
    server.verify().await;
}

#[tokio::test]
async fn cancellation_after_the_token_exchange_still_completes_the_login() {
    let server = MockServer::start().await;
    mount_token(&server, token_response("test-access", "test-refresh", 3600)).await;
    // The school bootstrap is deliberately slow so a cancel sent once the refresh token is
    // persisted lands while the post-exchange `prepare()` runs.
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AvailableSchools"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(AVAILABLE_SCHOOLS, "application/json")
                .set_delay(Duration::from_millis(300)),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-permission-management/AuthorizationClaims"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(CLAIMS, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api-students/StudentProfileForStudent"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PROFILE, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, Settings::default(), store.clone());
    let (events, _event_receiver) = mpsc::channel(32);
    let (cancel_sender, mut cancel_receiver) = mpsc::channel(1);
    let store_for_cancel = store.clone();
    let driver = drive_login(
        control,
        ReplayTransport::new(happy_responses(), true),
        deterministic_random(),
        11,
        "synthetic-user",
        &mut cancel_receiver,
        LoginSink {
            events,
            wake: Arc::new(|| {}),
        },
    );
    let cancel = async move {
        // The token store is written as the refresh token is persisted, so seeing it means the
        // exchange finished and the post-exchange bootstrap is under way.
        for _ in 0..400 {
            if store_for_cancel.load().unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancel_sender.send(11).await.unwrap();
    };
    let (result, ()) = tokio::join!(driver, cancel);
    // The login must complete: a cancel that lands after token installation can no longer
    // leave the user signed in on disk behind a signed-out login screen.
    assert_eq!(result.unwrap(), Prepare::Ready);
    assert_eq!(
        store.load().unwrap().unwrap().expose_secret(),
        "test-refresh"
    );
    server.verify().await;
}

#[test]
fn oauth_state_comparison_handles_equal_different_and_different_length_values() {
    assert!(constant_time_eq("same-state", "same-state"));
    assert!(!constant_time_eq("same-state", "other-state"));
    assert!(!constant_time_eq("short", "much-longer-state"));
    assert!(!constant_time_eq("", "nonempty"));
    assert!(constant_time_eq("", ""));
}

#[test]
fn protocol_and_callback_failures_have_distinct_login_categories() {
    let protocol = login_error(&LoginDriveError::from(MitIdError::HttpStatus {
        step: "starting app authentication",
        status: 400,
        error_code: Some("synthetic-error-code".to_owned()),
    }));
    match protocol {
        LoginError::Protocol {
            step,
            status,
            mitid_error_code,
        } => {
            assert_eq!(step, "starting app authentication");
            assert_eq!(status, Some(400));
            assert_eq!(mitid_error_code.as_deref(), Some("synthetic-error-code"));
        }
        other => panic!("expected protocol category, got {other:?}"),
    }
    let state = login_error(&LoginDriveError::StateMismatch);
    assert_eq!(state, LoginError::StateMismatch);
    assert_eq!(
        state.to_string(),
        "Sign-in could not be verified. Try again."
    );
    assert_eq!(login_error(&LoginDriveError::Timeout), LoginError::Timeout);

    let persistence = LoginDriveError::from(RealError::TokenStore(
        rune::credentials::CredentialError::Invalid.into(),
    ));
    assert_eq!(login_error(&persistence), LoginError::TokenPersistence);
    assert_eq!(
        persistence.diagnostic(),
        "step=token persistence; error=token-store/credential-invalid"
    );

    let schools = LoginDriveError::from(RealError::AvailableSchools(ApiError::Http {
        endpoint: "/api-permission-management/AvailableSchools",
        status: 503,
    }));
    assert_eq!(login_error(&schools), LoginError::AvailableSchools);
    assert_eq!(
        schools.diagnostic(),
        "step=available schools; error=http; status=503; endpoint=/api-permission-management/AvailableSchools"
    );
}

#[tokio::test(start_paused = true)]
async fn login_driver_has_an_overall_timeout() {
    let server = MockServer::start().await;
    let store = TokenStore::in_memory();
    let (control, _) = control_for(&server, Settings::default(), store);
    let core = core();
    let mut responses = start_responses(&core);
    responses.extend(begin_responses(&core));
    responses.extend((0..1_205).map(|_| json_response(200, json!({"status": "timeout"}))));
    let (events, _event_receiver) = mpsc::channel(2_048);
    let (_cancel_sender, mut cancel_receiver) = mpsc::channel(1);
    let error = drive_login(
        control,
        ReplayTransport::new(responses, true),
        deterministic_random(),
        12,
        "synthetic-user",
        &mut cancel_receiver,
        LoginSink {
            events,
            wake: Arc::new(|| {}),
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(error, LoginDriveError::Timeout));
}

#[tokio::test]
async fn failed_credential_deletion_leaves_a_marker_that_blocks_silent_refresh() {
    let server = MockServer::start().await;
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("signed-out");
    let store = TokenStore::in_memory();
    store.save(&SessionToken::new("surviving-refresh")).unwrap();
    store.fail_deletes();
    let (control, _) = control_for_with_paths(
        &server,
        cached_settings(),
        store.clone(),
        None,
        Some(marker.clone()),
    );
    let error = control.sign_out().await.unwrap_err();
    assert!(matches!(error, RealError::TokenStore(_)));
    assert!(marker.is_file());
    assert_eq!(
        store.load().unwrap().unwrap().expose_secret(),
        "surviving-refresh"
    );

    let (restarted, startup) = RealControl::new(
        endpoints(&server),
        settings::shared(cached_settings()),
        None,
        store,
        None,
        Some(marker),
    )
    .unwrap();
    assert_eq!(startup, AppSession::SignedOut);
    assert_eq!(restarted.prepare().await.unwrap(), Prepare::SignedOut);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn real_source_reuses_persisted_lookups_after_a_restart() {
    let server = MockServer::start().await;
    let directory = tempfile::tempdir().unwrap();
    let cache_path = directory.path().join("cache.db");
    let store = TokenStore::in_memory();
    let (control, _) = control_for_with_paths(
        &server,
        cached_settings(),
        store.clone(),
        Some(cache_path.clone()),
        None,
    );
    exchange_tokens(&server, &control, "first-access", "first-refresh", 3600).await;
    mount_schedule(&server, "first-access").await;
    let first = RealSource::with_microsoft(control.clone(), None)
        .fetch("2026-11-16".parse().unwrap(), "2026-11-22".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(first.lessons.len(), 3);
    server.verify().await;
    drop(control);
    server.reset().await;

    let (restarted, _) =
        control_for_with_paths(&server, cached_settings(), store, Some(cache_path), None);
    mount_token(
        &server,
        token_response("second-access", "second-refresh", 3600),
    )
    .await;
    mount_plan(&server, "second-access", 200).await;
    mount_calendar_and_exams(&server).await;
    let second = RealSource::with_microsoft(restarted, None)
        .fetch("2026-11-16".parse().unwrap(), "2026-11-22".parse().unwrap())
        .await
        .unwrap();
    assert_eq!(second.lessons, first.lessons);
    server.verify().await;
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|request| {
        !matches!(
            request.url.path(),
            "/api-school-administration/EmployeeNames"
                | "/api-school-administration/RoomDesignations"
                | "/api-school-administration/MultipleSchoolHourEntryStartAndEndTimes"
        )
    }));
}
