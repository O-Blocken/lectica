#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use mitid_auth::{
    MitIdError,
    broker::BrokerParameters,
    crypto::{FlowValues, app_password, create_flow_value_proof, encrypt_response_signature},
    flow::{AppChallenge, CodeAppChallenge, MitIdClient, PollOutcome},
    srp::SrpClient,
    transport::{
        HttpMethod, HttpRequest, HttpResponse, HttpTransport, MitIdEndpoints, TransportError,
        TransportErrorKind,
    },
};
use num_bigint::BigUint;
use serde_json::{Value, json};
use url::Url;

#[derive(Clone, Default)]
struct MockTransport {
    responses: Arc<Mutex<VecDeque<HttpResponse>>>,
    requests: Arc<Mutex<Vec<HttpRequest>>>,
    errors: Arc<Mutex<VecDeque<TransportErrorKind>>>,
}

impl MockTransport {
    fn new(responses: impl IntoIterator<Item = HttpResponse>) -> Self {
        Self {
            responses: Arc::new(Mutex::new(responses.into_iter().collect())),
            requests: Arc::new(Mutex::new(Vec::new())),
            errors: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    fn with_errors(mut self, errors: impl IntoIterator<Item = TransportErrorKind>) -> Self {
        self.errors = Arc::new(Mutex::new(errors.into_iter().collect()));
        self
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
        if request.step == "polling app authentication"
            && let Some(kind) = self.errors.lock().unwrap().pop_front()
        {
            return std::future::ready(Err(TransportError::new(request.step, kind)));
        }
        let response = self.responses.lock().unwrap().pop_front().ok_or_else(|| {
            TransportError::new("mock response queue exhausted", TransportErrorKind::Other)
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

fn session_response() -> HttpResponse {
    json_response(
        200,
        json!({
            "brokerSecurityContext": "broker-context",
            "serviceProviderName": "Example service",
            "referenceTextHeader": "Log in to",
            "referenceTextBody": "Example service"
        }),
    )
}

fn next_app_response() -> HttpResponse {
    json_response(
        200,
        json!({
            "errors": null,
            "nextAuthenticator": {
                "authenticatorType": "APP",
                "authenticatorSessionFlowKey": "flow-key",
                "eafeHash": "eafe-hash",
                "authenticatorSessionId": "authenticator-session"
            },
            "combinations": [{"id": "S3", "combinationItems": [{"name": "MitID app"}]}]
        }),
    )
}

fn init_auth_response() -> HttpResponse {
    json_response(
        200,
        json!({"pollUrl": "https://mitid.example.test/poll", "ticket": "ticket-secret"}),
    )
}

fn parameters() -> BrokerParameters {
    BrokerParameters::new("auth-session", "aabb").unwrap()
}

fn endpoints() -> MitIdEndpoints {
    MitIdEndpoints::new(Url::parse("https://mitid.example.test/").unwrap())
}

fn client_with(
    responses: impl IntoIterator<Item = HttpResponse>,
) -> (MitIdClient<MockTransport>, MockTransport) {
    let transport = MockTransport::new(responses);
    let client = MitIdClient::with_endpoints(transport.clone(), parameters(), endpoints());
    (client, transport)
}

async fn begin(client: &mut MitIdClient<MockTransport>) -> AppChallenge {
    client.begin("synthetic-user").await.unwrap()
}

#[tokio::test]
async fn begin_initializes_identifies_selects_app_and_starts_polling() {
    let (mut client, transport) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        json_response(
            200,
            json!({
                "errors": null,
                "nextAuthenticator": {
                    "authenticatorType": "TOKEN",
                    "authenticatorSessionFlowKey": "other-flow",
                    "eafeHash": "other-eafe",
                    "authenticatorSessionId": "other-authenticator"
                },
                "combinations": [
                    {"id": "S1", "combinationItems": [{"name": "Code token"}]},
                    {"id": "S3", "combinationItems": [{"name": "MitID app"}]}
                ]
            }),
        ),
        next_app_response(),
        init_auth_response(),
    ]);

    assert!(matches!(begin(&mut client).await, AppChallenge::OpenApp));
    assert_eq!(client.service_provider().unwrap().name(), "Example service");

    let requests = transport.requests();
    assert_eq!(requests.len(), 5);
    assert_eq!(requests[0].method, HttpMethod::Get);
    assert_eq!(
        requests[0].url.as_str(),
        "https://mitid.example.test/mitid-core-client-backend/v1/authentication-sessions/auth-session"
    );
    assert_eq!(requests[1].method, HttpMethod::Put);
    assert_eq!(
        requests[1].body,
        Some(json!({"identityClaim": "synthetic-user"}))
    );
    assert_eq!(requests[2].method, HttpMethod::Post);
    assert_eq!(requests[2].body, Some(json!({"combinationId": ""})));
    assert_eq!(requests[3].body, Some(json!({"combinationId": "S3"})));
    assert_eq!(
        requests[4].url.as_str(),
        "https://mitid.example.test/mitid-code-app-auth/v1/authenticator-sessions/web/authenticator-session/init-auth"
    );
    // Public clients send an empty object; empty risk-data entries got HTTP 400 live.
    assert_eq!(requests[4].body, Some(json!({})));
}

#[tokio::test]
async fn poll_drives_timeout_qr_verified_and_approved_transitions() {
    let (mut client, transport) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(200, json!({"status": "timeout"})),
        json_response(
            200,
            json!({
                "status": "channel_validation_tqr",
                "channelBindingValue": "0123456789abcdef",
                "updateCount": 1
            }),
        ),
        json_response(200, json!({"status": "channel_verified", "updateCount": 1})),
        json_response(
            200,
            json!({
                "status": "OK",
                "confirmation": true,
                "payload": {"response": "cmVzcG9uc2U=", "responseSignature": "c2lnbmF0dXJl"}
            }),
        ),
    ]);
    begin(&mut client).await;

    let pending = client.poll().await.unwrap();
    let PollOutcome::Pending(pending) = pending else {
        panic!("expected pending timeout")
    };
    assert!(matches!(pending.challenge, AppChallenge::OpenApp));
    assert_eq!(pending.repoll_after.as_millis(), 500);

    let PollOutcome::Pending(pending) = client.poll().await.unwrap() else {
        panic!("expected QR pending")
    };
    let AppChallenge::Qr(frames) = pending.challenge else {
        panic!("expected QR challenge")
    };
    assert_eq!(frames.update_count(), 1);
    assert_eq!(pending.repoll_after.as_millis(), 0);

    let PollOutcome::Pending(pending) = client.poll().await.unwrap() else {
        panic!("expected verified pending")
    };
    assert!(matches!(pending.challenge, AppChallenge::AwaitingApproval));
    assert!(matches!(
        client.poll().await.unwrap(),
        PollOutcome::Approved
    ));

    let requests = transport.requests();
    assert_eq!(
        requests[4].body,
        Some(json!({"ticket": "ticket-secret", "updateCount": 0}))
    );
    assert_eq!(
        requests[5].body,
        Some(json!({"ticket": "ticket-secret", "updateCount": 0}))
    );
    assert_eq!(
        requests[6].body,
        Some(json!({"ticket": "ticket-secret", "updateCount": 1}))
    );
    assert_eq!(
        requests[7].body,
        Some(json!({"ticket": "ticket-secret", "updateCount": 1}))
    );
}

#[test]
fn code_app_challenge_constructor_preserves_the_code_and_redacts_debug() {
    let challenge = CodeAppChallenge::new("4821 7396");
    assert_eq!(challenge.code(), "4821 7396");
    assert_eq!(format!("{challenge:?}"), "CodeAppChallenge([redacted])");
}

#[tokio::test]
async fn code_app_poll_returns_a_redacted_code_challenge() {
    let (mut client, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(
            200,
            json!({"status": "channel_validation_otp", "channelBindingValue": "123456"}),
        ),
    ]);
    begin(&mut client).await;
    let PollOutcome::Pending(pending) = client.poll().await.unwrap() else {
        panic!("expected code app pending")
    };
    let AppChallenge::CodeApp(code) = pending.challenge else {
        panic!("expected code app challenge")
    };
    assert_eq!(code.code(), "123456");
    assert!(!format!("{code:?}").contains("123456"));
}

#[tokio::test]
async fn finish_proves_srp_encrypts_signature_and_returns_redacted_auth_result() {
    let responses = vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(
            200,
            json!({
                "status": "OK",
                "confirmation": true,
                "payload": {"response": "cmVzcG9uc2U=", "responseSignature": "c2lnbmF0dXJl"}
            }),
        ),
        json_response(
            200,
            json!({"srpSalt": {"value": "aabbccdd"}, "randomB": {"value": "2"}, "pbkdf2Salt": "synthetic"}),
        ),
        json_response(200, json!({"m2": {"value": "placeholder"}})),
        empty_response(204),
        json_response(
            200,
            json!({"errors": null, "nextSessionId": "finalization-session"}),
        ),
        json_response(200, json!({"authorizationCode": "authorization-secret"})),
    ];
    let transport = MockTransport::new(responses);
    let mut calls = 0usize;
    let random = move |output: &mut [u8]| {
        calls += 1;
        if calls == 1 {
            output.fill(0);
            output[31] = 1;
        } else {
            output.fill(42);
        }
    };
    let mut client = MitIdClient::with_endpoints_and_random(
        transport.clone(),
        parameters(),
        endpoints(),
        random,
    );

    let password = app_password("cmVzcG9uc2U=", "flow-key").unwrap();
    let srp = SrpClient::from_private_key(BigUint::from(1u8))
        .unwrap()
        .derive_session("aabbccdd", "2", &password, "authenticator-session")
        .unwrap();
    let values = FlowValues {
        authenticator_session_id: "authenticator-session",
        authenticator_session_flow_key: "flow-key",
        client_hash: "aabb",
        eafe_hash: "eafe-hash",
        broker_security_context: "broker-context",
        reference_text_header: "Log in to",
        reference_text_body: "Example service",
        service_provider_name: "Example service",
    };
    let expected_flow_proof =
        create_flow_value_proof(srp.session_key_bytes(), &values.proof_data()).unwrap();
    let expected_encrypted =
        encrypt_response_signature(srp.session_key_bytes(), "c2lnbmF0dXJl", [42; 16]).unwrap();
    let expected_m2 = srp.expected_server_proof_hex();

    // Replace the placeholder with the independently computed expected proof for this session.
    if let Some(response) = transport
        .responses
        .lock()
        .unwrap()
        .iter_mut()
        .find(|response| {
            response
                .body
                .windows(11)
                .any(|window| window == b"placeholder")
        })
    {
        response.body = serde_json::to_vec(&json!({"m2": {"value": expected_m2}})).unwrap();
    }

    begin(&mut client).await;
    assert!(matches!(
        client.poll().await.unwrap(),
        PollOutcome::Approved
    ));
    let result = client.finish().await.unwrap();
    assert_eq!(result.authorization_code(), "authorization-secret");
    assert!(!format!("{result:?}").contains("authorization-secret"));

    let requests = transport.requests();
    let init = &requests[5];
    assert_eq!(init.body, Some(json!({"randomA": {"value": "2"}})));
    let prove = &requests[6];
    assert_eq!(
        prove.body,
        Some(json!({
            "m1": {"value": srp.client_proof_hex()},
            "flowValueProof": {"value": expected_flow_proof}
        }))
    );
    let verify = &requests[7];
    let verify_body = verify.body.as_ref().unwrap();
    assert_eq!(verify_body["encAuth"], json!(expected_encrypted));
    assert!(verify_body["frontEndProcessingTime"].is_u64());
    assert!(verify_body.get("riskdata").is_none());
    assert_eq!(requests[9].body, Some(json!({})));
    assert_eq!(
        requests[9].url.as_str(),
        "https://mitid.example.test/mitid-core-client-backend/v1/authentication-sessions/finalization-session/finalization"
    );
}

#[tokio::test]
async fn rejection_expiry_and_bot_challenge_are_distinct() {
    let (mut rejected, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(200, json!({"status": "OK", "confirmation": false})),
    ]);
    begin(&mut rejected).await;
    assert!(matches!(
        rejected.poll().await.unwrap(),
        PollOutcome::Rejected
    ));

    let (mut expired, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(200, json!({"status": "expired"})),
    ]);
    begin(&mut expired).await;
    assert!(matches!(
        expired.poll().await.unwrap(),
        PollOutcome::Expired
    ));

    let bot_response = json_response(200, json!({}))
        .with_final_url(Url::parse("https://security-check.stil.dk/check").unwrap());
    let (mut bot, _) = client_with(vec![bot_response]);
    assert!(matches!(
        bot.begin("synthetic-user").await,
        Err(MitIdError::BotChallenge)
    ));
}

#[tokio::test]
async fn invalid_state_and_schema_errors_do_not_leak_response_bodies() {
    let (mut client, _) = client_with(Vec::new());
    assert!(client.poll().await.is_err());
    assert!(client.finish().await.is_err());

    let (mut malformed, _) = client_with(vec![HttpResponse::new(
        200,
        b"not-json-sensitive-body".to_vec(),
    )]);
    let error = malformed.begin("synthetic-user").await.unwrap_err();
    let rendered = format!("{error:?} {error}");
    assert!(!rendered.contains("not-json-sensitive-body"));

    // A JSON type mismatch quotes the offending value in serde's message; that must not leak
    // either, through Display, Debug or the source() chain.
    let (mut mismatch, _) = client_with(vec![HttpResponse::new(
        200,
        b"\"LEAKED_MITID_SECRET_TOKEN\"".to_vec(),
    )]);
    let error = mismatch.begin("synthetic-user").await.unwrap_err();
    let mut rendered = format!("{error:?} {error}");
    let mut source = std::error::Error::source(&error);
    while let Some(inner) = source {
        rendered.push_str(&format!(" {inner:?} {inner}"));
        source = inner.source();
    }
    assert!(!rendered.contains("LEAKED_MITID_SECRET_TOKEN"));
}

#[tokio::test]
async fn a_redirect_to_the_bot_check_is_a_bot_challenge_not_an_http_status() {
    // With manual redirects a 302 keeps `final_url` on the original request; only the
    // `Location` header shows where the server tried to send the client.
    let (mut client, _) = client_with(vec![
        HttpResponse::new(302, Vec::new())
            .with_header("Location", "https://security-check.stil.dk/check"),
    ]);
    assert!(matches!(
        client.begin("synthetic-user").await,
        Err(MitIdError::BotChallenge)
    ));
}

#[tokio::test]
async fn explicit_null_combinations_and_confirmation_are_tolerated() {
    let (mut client, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        json_response(
            200,
            json!({
                "errors": null,
                "nextAuthenticator": {
                    "authenticatorType": "APP",
                    "authenticatorSessionFlowKey": "flow-key",
                    "eafeHash": "eafe-hash",
                    "authenticatorSessionId": "authenticator-session"
                },
                "combinations": null
            }),
        ),
        init_auth_response(),
        json_response(200, json!({"status": "OK", "confirmation": null})),
    ]);
    begin(&mut client).await;
    // `confirmation: null` reads like `confirmation: false` instead of failing the schema.
    assert!(matches!(
        client.poll().await.unwrap(),
        PollOutcome::Rejected
    ));
}

#[tokio::test]
async fn broker_supplied_api_urls_require_the_production_https_host() {
    for url in [
        "http://www.mitid.dk/",
        "https://mitid.example.test/",
        "https://www.mitid.dk.evil.test/",
        "https://evilmitid.dk/",
        "https://www.mitid.dk:444/",
    ] {
        let transport = MockTransport::new(Vec::new());
        let parameters = parameters().with_api_base_url(Url::parse(url).unwrap());
        let mut client = MitIdClient::new(transport.clone(), parameters);
        assert!(matches!(
            client.begin("synthetic-user").await,
            Err(MitIdError::InvalidEndpoint)
        ));
        assert!(transport.requests().is_empty(), "rejected URL: {url}");
    }
}

#[tokio::test]
async fn production_accepts_other_hosts_within_the_mitid_domain() {
    let transport = MockTransport::new(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        json_response(
            200,
            json!({"pollUrl": "https://poll.mitid.dk/poll", "ticket": "ticket-secret"}),
        ),
        json_response(200, json!({"status": "timeout"})),
    ]);
    let parameters = parameters().with_api_base_url(Url::parse("https://pp.mitid.dk/").unwrap());
    let mut client = MitIdClient::new(transport.clone(), parameters);
    assert!(matches!(
        client.begin("synthetic-user").await,
        Ok(AppChallenge::OpenApp)
    ));
    assert!(matches!(client.poll().await, Ok(PollOutcome::Pending(_))));
    let requests = transport.requests();
    assert_eq!(requests[3].url.host_str(), Some("pp.mitid.dk"));
    assert_eq!(requests[4].url.host_str(), Some("poll.mitid.dk"));
}

#[tokio::test]
async fn transient_poll_failure_retries_with_the_same_ticket_and_update_count() {
    let transport = MockTransport::new(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(200, json!({"status": "timeout"})),
    ])
    .with_errors([TransportErrorKind::Timeout]);
    let mut client = MitIdClient::with_endpoints(transport.clone(), parameters(), endpoints());
    begin(&mut client).await;

    let PollOutcome::Pending(retry) = client.poll().await.unwrap() else {
        panic!("expected a retry, not a terminal error");
    };
    assert_eq!(retry.update_count, 0);
    assert_eq!(retry.repoll_after, Duration::from_millis(250));
    let PollOutcome::Pending(pending) = client.poll().await.unwrap() else {
        panic!("expected the retried poll to remain pending");
    };
    assert_eq!(pending.update_count, 0);
    let requests = transport.requests();
    assert_eq!(requests.len(), 6);
    assert_eq!(requests[4].body, requests[5].body);
}

#[tokio::test]
async fn poll_client_errors_are_not_retried() {
    let (mut client, transport) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(400, json!({"errorCode": "synthetic-client-error"})),
    ]);
    begin(&mut client).await;
    assert!(matches!(
        client.poll().await,
        Err(MitIdError::HttpStatus { status: 400, .. })
    ));
    assert_eq!(transport.requests().len(), 5);
}

#[tokio::test]
async fn init_auth_error_codes_distinguish_parallel_sessions() {
    let (mut parallel, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        json_response(
            200,
            json!({"errorCode": "auth.codeapp.authentication.parallel_sessions_detected"}),
        ),
    ]);
    assert!(matches!(
        parallel.begin("synthetic-user").await,
        Err(MitIdError::ParallelSessions)
    ));

    let (mut other, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        json_response(200, json!({"errorCode": "synthetic-other-error"})),
    ]);
    let Err(MitIdError::Protocol { error_code, .. }) = other.begin("synthetic-user").await else {
        panic!("expected a protocol error");
    };
    assert_eq!(error_code.as_deref(), Some("synthetic-other-error"));
}

#[tokio::test]
async fn known_http_error_codes_become_typed_errors() {
    let (mut unknown_user, _) = client_with(vec![
        session_response(),
        json_response(400, json!({"errorCode": "control.identity_not_found"})),
    ]);
    assert!(matches!(
        unknown_user.begin("synthetic-user").await,
        Err(MitIdError::IdentityNotFound)
    ));

    let (mut missing_session, _) = client_with(vec![json_response(
        404,
        json!({"errorCode": "control.authentication_session_not_found"}),
    )]);
    assert!(matches!(
        missing_session.begin("synthetic-user").await,
        Err(MitIdError::AuthenticationSessionNotFound)
    ));

    let (mut parallel, _) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        json_response(
            409,
            json!({"errorCode": "auth.codeapp.authentication.parallel_sessions_detected"}),
        ),
    ]);
    assert!(matches!(
        parallel.begin("synthetic-user").await,
        Err(MitIdError::ParallelSessions)
    ));
}

#[tokio::test]
async fn poll_server_errors_are_retried() {
    let (mut client, transport) = client_with(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(503, json!({})),
        json_response(200, json!({"status": "timeout"})),
    ]);
    begin(&mut client).await;
    let PollOutcome::Pending(retry) = client.poll().await.unwrap() else {
        panic!("expected a retry after a 503");
    };
    assert_eq!(retry.repoll_after, Duration::from_millis(250));
    assert!(matches!(client.poll().await, Ok(PollOutcome::Pending(_))));
    assert_eq!(transport.requests().len(), 6);
}

/// Consecutive transient poll failures `MitIdClient` tolerates (`MAX_POLL_RETRIES`): about three
/// minutes with the backoff capped at two seconds, long enough for a phone to cut and restore
/// the network of a backgrounded Lectica while the user approves in the MitID app.
const POLL_RETRIES: usize = 90;

#[tokio::test]
async fn transient_poll_retries_back_off_and_are_bounded() {
    let transport = MockTransport::new(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
    ])
    .with_errors(std::iter::repeat_n(
        TransportErrorKind::Connect,
        POLL_RETRIES + 1,
    ));
    let mut client = MitIdClient::with_endpoints(transport.clone(), parameters(), endpoints());
    begin(&mut client).await;
    let mut delays = Vec::new();
    for _ in 0..POLL_RETRIES {
        let Ok(PollOutcome::Pending(retry)) = client.poll().await else {
            panic!("a transient failure within the budget must stay pending");
        };
        delays.push(retry.repoll_after.as_millis());
    }
    assert_eq!(delays[..5], [250, 500, 1000, 2000, 2000]);
    assert!(delays.iter().all(|delay| *delay <= 2000));
    assert!(matches!(
        client.poll().await,
        Err(MitIdError::Transport(error)) if error.kind() == TransportErrorKind::Connect
    ));
}

#[tokio::test]
async fn polling_resumes_after_transient_failures() {
    let transport = MockTransport::new(vec![
        session_response(),
        json_response(200, json!({})),
        next_app_response(),
        init_auth_response(),
        json_response(200, json!({"status": "timeout", "updateCount": 0})),
    ])
    .with_errors(std::iter::repeat_n(TransportErrorKind::Connect, 3));
    let mut client = MitIdClient::with_endpoints(transport.clone(), parameters(), endpoints());
    begin(&mut client).await;
    let mut last = Duration::ZERO;
    for _ in 0..3 {
        let Ok(PollOutcome::Pending(retry)) = client.poll().await else {
            panic!("expected a retry");
        };
        last = retry.repoll_after;
    }
    assert_eq!(last, Duration::from_millis(1000));
    assert!(matches!(client.poll().await, Ok(PollOutcome::Pending(_))));
}

#[tokio::test]
async fn poll_urls_must_share_the_configured_origin() {
    for poll_url in [
        "http://mitid.example.test/poll",
        "https://poll.example.test/poll",
        "https://user@mitid.example.test/poll",
    ] {
        let (mut client, transport) = client_with(vec![
            session_response(),
            json_response(200, json!({})),
            next_app_response(),
            json_response(200, json!({"pollUrl": poll_url, "ticket": "ticket-secret"})),
        ]);
        assert!(matches!(
            client.begin("synthetic-user").await,
            Err(MitIdError::InvalidPollUrl)
        ));
        assert_eq!(
            transport.requests().len(),
            4,
            "rejected poll URL: {poll_url}"
        );
    }
}
