#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    str::FromStr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use aes_gcm::{
    AesGcm, Nonce,
    aead::{Aead, KeyInit},
    aes::{Aes256, cipher::consts::U16},
};
use base64::{Engine as _, engine::general_purpose};
use mitid_auth::{
    ReqwestTransport,
    crypto::{FlowValues, app_password, create_flow_value_proof},
    srp::MITID_MODULUS_DECIMAL,
};
use mitid_pp_probe::{
    bootstrap::BootstrapMode,
    error::ProbeError,
    guard::{HostPolicy, PREPROD_ORIGIN},
    probe::{ProbeConfig, run_probe},
    simulator::SimulatorConfig,
};
use num_bigint::BigUint;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use wiremock::{
    Mock, MockServer, Request, Respond, ResponseTemplate,
    matchers::{method, path},
};

const SYNTH_USER_ID: &str = "synthetic-test-user-42";
const SYNTH_IDENTITY_ID: &str = "11111111-2222-3333-4444-555555555555";
const SYNTH_AUTH_ID: &str = "auth-sim-999";
const SYNTH_SIM_PIN: &str = "112233";
const SYNTH_SESSION_ID: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
const SYNTH_NEXT_SESSION_ID: &str = "ffffffff-0000-1111-2222-333333333333";
const SYNTH_AUTHENTICATOR_SESSION_ID: &str = "app-session-777";
const SYNTH_FLOW_KEY: &str = "synthetic-flow-key";
const SYNTH_EAFE_HASH: &str = "synthetic-eafe-hash";
const SYNTH_BSC: &str = "synthetic-broker-security-context";
const SYNTH_SP_NAME: &str = "MitID Preprod Test Service";
const SYNTH_REF_HEADER: &str = "Log in to";
const SYNTH_REF_BODY: &str = "MitID Preprod Test Service";
const SYNTH_CLIENT_CHECKSUM_BYTES: &[u8] = b"synthetic-coreclient-checksum";
const SYNTH_TICKET: &str = "synthetic-ticket-secret";
const SYNTH_AUTH_CODE: &str = "synthetic-authorization-code-secret";
const SYNTH_SRP_SALT: &str = "synthetic-srp-salt-hex";

fn client_hash_hex() -> String {
    hex::encode(SYNTH_CLIENT_CHECKSUM_BYTES)
}

fn synth_aux_b64(base_uri: &str) -> String {
    let aux = json!({
        "coreClient": {
            "checksum": general_purpose::STANDARD.encode(SYNTH_CLIENT_CHECKSUM_BYTES),
        },
        "parameters": {
            "authenticationSessionId": SYNTH_SESSION_ID,
            "apiUrl": format!("{base_uri}/mitid-core-client-backend/v1/"),
            "correlationId": "synthetic-correlation-id",
        }
    });
    general_purpose::STANDARD.encode(serde_json::to_vec(&aux).unwrap())
}

/// Minimal MitID SRP-6a server state for verifying `MitIdClient::finish` offline.
#[derive(Default)]
struct MockSrpState {
    big_a: Option<BigUint>,
    big_b: Option<BigUint>,
    session_key: Option<[u8; 32]>,
    expected_m1: Option<String>,
    server_m2: Option<String>,
    verified_signature: Option<Vec<u8>>,
    simulator_confirmed: bool,
}

fn pad_to_modulus(value: &BigUint, modulus: &BigUint) -> Vec<u8> {
    let width = modulus.to_bytes_be().len();
    let raw = value.to_bytes_be();
    let mut padded = vec![0u8; width];
    let offset = width - raw.len();
    padded[offset..].copy_from_slice(&raw);
    padded
}

fn compute_server_srp(
    client_a_hex: &str,
    response_b64: &str,
) -> (String, [u8; 32], String, String, BigUint, BigUint) {
    let n = BigUint::from_str(MITID_MODULUS_DECIMAL).unwrap();
    let g = BigUint::from(2u8);
    let big_a = BigUint::parse_bytes(client_a_hex.as_bytes(), 16).unwrap();

    let password = app_password(response_b64, SYNTH_FLOW_KEY).unwrap();
    let x = BigUint::from_bytes_be(&Sha256::digest(
        format!("{SYNTH_SRP_SALT}{password}").as_bytes(),
    ));
    let v = g.modpow(&x, &n);

    let mut k_hash = Sha256::new();
    k_hash.update(n.to_str_radix(10).as_bytes());
    k_hash.update(pad_to_modulus(&g, &n));
    let k = BigUint::from_bytes_be(&k_hash.finalize());

    let b = BigUint::from(0x0123_4567_89ab_cdef_u64);
    let big_b = (&k * &v + g.modpow(&b, &n)) % &n;

    let mut u_hash = Sha256::new();
    u_hash.update(pad_to_modulus(&big_a, &n));
    u_hash.update(pad_to_modulus(&big_b, &n));
    let u = BigUint::from_bytes_be(&u_hash.finalize()) % &n;

    // S = (A * v^u)^b mod N
    let base = (&big_a * v.modpow(&u, &n)) % &n;
    let s = base.modpow(&b, &n);
    let key_bytes: [u8; 32] = Sha256::digest(s.to_str_radix(10).as_bytes()).into();
    let key_hex = hex::encode(key_bytes);

    let x_n = BigUint::from_bytes_be(&Sha256::digest(n.to_str_radix(10).as_bytes()));
    let x_g = BigUint::from_bytes_be(&Sha256::digest(g.to_str_radix(10).as_bytes()));
    let xor_ng = x_n ^ x_g;
    let ident = hex::encode(Sha256::digest(SYNTH_AUTHENTICATOR_SESSION_ID.as_bytes()));

    let m1 = hex::encode(Sha256::digest(
        format!(
            "{}{}{}{}{}{}",
            xor_ng.to_str_radix(10),
            ident,
            SYNTH_SRP_SALT,
            big_a.to_str_radix(10),
            big_b.to_str_radix(10),
            key_hex
        )
        .as_bytes(),
    ));
    let m1_int = BigUint::parse_bytes(m1.as_bytes(), 16).unwrap();
    let m2 = hex::encode(Sha256::digest(
        format!(
            "{}{}{}",
            big_a.to_str_radix(10),
            m1_int.to_str_radix(10),
            key_hex
        )
        .as_bytes(),
    ));

    (big_b.to_str_radix(16), key_bytes, m1, m2, big_a, big_b)
}

struct SequenceResponder {
    counter: AtomicUsize,
    responses: Vec<ResponseTemplate>,
}

impl SequenceResponder {
    fn new(responses: Vec<ResponseTemplate>) -> Self {
        Self {
            counter: AtomicUsize::new(0),
            responses,
        }
    }
}

impl Respond for SequenceResponder {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let idx = self.counter.fetch_add(1, Ordering::SeqCst);
        self.responses
            .get(idx)
            .or_else(|| self.responses.last())
            .cloned()
            .unwrap()
    }
}

#[tokio::test]
async fn end_to_end_direct_bootstrap_simulator_srp_and_finalization() {
    let server = MockServer::start().await;
    let base_uri = server.uri();
    let state = Arc::new(Mutex::new(MockSrpState::default()));
    let response_b64 = general_purpose::STANDARD.encode(b"synthetic-app-response-bytes");
    let signature_bytes = b"synthetic-app-signature-bytes".to_vec();
    let signature_b64 = general_purpose::STANDARD.encode(&signature_bytes);

    // 1. Start URL redirect -> 200 landing page (seeds cookie).
    Mock::given(method("GET"))
        .and(path("/administration/start"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", "/mitid-administrative-idp/landing")
                .insert_header("Set-Cookie", "pp_sess=ok; Path=/"),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/mitid-administrative-idp/landing"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html></html>"))
        .mount(&server)
        .await;

    // 2. Direct MitID initialize returns base64 aux.
    Mock::given(method("POST"))
        .and(path("/mitid-administrative-idp/v1/initialize"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aux": synth_aux_b64(&base_uri)
        })))
        .mount(&server)
        .await;

    // 3. Core session GET + identity PUT.
    Mock::given(method("GET"))
        .and(path(format!(
            "/mitid-core-client-backend/v1/authentication-sessions/{SYNTH_SESSION_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "brokerSecurityContext": SYNTH_BSC,
            "serviceProviderName": SYNTH_SP_NAME,
            "referenceTextHeader": SYNTH_REF_HEADER,
            "referenceTextBody": SYNTH_REF_BODY
        })))
        .mount(&server)
        .await;

    Mock::given(method("PUT"))
        .and(path(format!(
            "/mitid-core-client-backend/v1/authentication-sessions/{SYNTH_SESSION_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;

    // 4. /next: first returns TOKEN + S3 combination, second returns APP, third returns nextSessionId.
    Mock::given(method("POST"))
        .and(path(format!(
            "/mitid-core-client-backend/v2/authentication-sessions/{SYNTH_SESSION_ID}/next"
        )))
        .respond_with(SequenceResponder::new(vec![
            ResponseTemplate::new(200).set_body_json(json!({
                "errors": null,
                "nextAuthenticator": {
                    "authenticatorType": "TOKEN",
                    "authenticatorSessionFlowKey": "unused-token-flow",
                    "eafeHash": "unused-eafe",
                    "authenticatorSessionId": "unused-token-session"
                },
                "combinations": [
                    {"id": "S1"},
                    {"id": "S3"}
                ]
            })),
            ResponseTemplate::new(200).set_body_json(json!({
                "errors": null,
                "nextAuthenticator": {
                    "authenticatorType": "APP",
                    "authenticatorSessionFlowKey": SYNTH_FLOW_KEY,
                    "eafeHash": SYNTH_EAFE_HASH,
                    "authenticatorSessionId": SYNTH_AUTHENTICATOR_SESSION_ID
                },
                "combinations": [{"id": "S3"}]
            })),
            ResponseTemplate::new(200).set_body_json(json!({
                "errors": null,
                "nextAuthenticator": null,
                "nextSessionId": SYNTH_NEXT_SESSION_ID
            })),
        ]))
        .mount(&server)
        .await;

    // 5. APP init-auth.
    Mock::given(method("POST"))
        .and(path(format!(
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{SYNTH_AUTHENTICATOR_SESSION_ID}/init-auth"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "pollUrl": format!("{base_uri}/mitid-code-app-state-notifier/poll"),
            "ticket": SYNTH_TICKET
        })))
        .mount(&server)
        .await;

    // 6. Simulator endpoints: auth-key, pull (NOTFOUND once then transaction), perform-auth, confirm.
    Mock::given(method("GET"))
        .and(path(format!(
            "/mitid-test-api/v4/identities/{SYNTH_IDENTITY_ID}/authenticators/code-app/simulator/{SYNTH_AUTH_ID}/auth-key"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "authKey": "sim-key-1",
            "timestamp": "2026-01-01T00:00:00Z"
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!(
            "/mitid-test-api/v4/identities/{SYNTH_IDENTITY_ID}/authenticators/code-app/{SYNTH_AUTH_ID}/simulator-notifier/pull"
        )))
        .respond_with(SequenceResponder::new(vec![
            ResponseTemplate::new(200).set_body_json(json!({"status": "NOTFOUND"})),
            ResponseTemplate::new(200).set_body_json(json!({
                "status": "OK",
                "ticket": SYNTH_TICKET,
                "msg": {
                    "datagram": "sim-datagram",
                    "msg": "sim-msg"
                }
            })),
        ]))
        .mount(&server)
        .await;

    {
        let resp_b64 = response_b64.clone();
        let sig_b64 = signature_b64.clone();
        Mock::given(method("POST"))
            .and(path(format!(
                "/mitid-test-api/v4/identities/{SYNTH_IDENTITY_ID}/authenticators/code-app/{SYNTH_AUTH_ID}/simulator-notifier/perform-auth"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "response": resp_b64,
                "signedResponse": sig_b64,
                "serviceProviderName": general_purpose::STANDARD.encode(SYNTH_SP_NAME)
            })))
            .mount(&server)
            .await;
    }

    {
        let state = Arc::clone(&state);
        Mock::given(method("POST"))
            .and(path(format!(
                "/mitid-test-api/v4/identities/{SYNTH_IDENTITY_ID}/authenticators/code-app/{SYNTH_AUTH_ID}/simulator-notifier/confirm"
            )))
            .respond_with(move |_req: &Request| {
                state.lock().unwrap().simulator_confirmed = true;
                ResponseTemplate::new(200).set_body_json(json!({"status": "OK"}))
            })
            .mount(&server)
            .await;
    }

    // 7. APP poll: returns TQR, then channel_verified, then OK once simulator confirmed.
    {
        let state = Arc::clone(&state);
        let resp_b64 = response_b64.clone();
        let sig_b64 = signature_b64.clone();
        let poll_step = AtomicUsize::new(0);
        Mock::given(method("POST"))
            .and(path("/mitid-code-app-state-notifier/poll"))
            .respond_with(move |_req: &Request| {
                let n = poll_step.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    return ResponseTemplate::new(200).set_body_json(json!({
                        "status": "channel_validation_tqr",
                        "channelBindingValue": "0123456789abcdef0123456789abcdef",
                        "updateCount": 1
                    }));
                }
                if !state.lock().unwrap().simulator_confirmed {
                    return ResponseTemplate::new(200).set_body_json(json!({
                        "status": "channel_verified",
                        "updateCount": 2
                    }));
                }
                ResponseTemplate::new(200).set_body_json(json!({
                    "status": "OK",
                    "confirmation": true,
                    "updateCount": 3,
                    "payload": {
                        "response": resp_b64,
                        "responseSignature": sig_b64
                    }
                }))
            })
            .mount(&server)
            .await;
    }

    // 8. SRP init -> computes real B, K, expected M1, and M2 for the client's random A.
    {
        let state = Arc::clone(&state);
        let resp_b64 = response_b64.clone();
        Mock::given(method("POST"))
            .and(path(format!(
                "/mitid-code-app-auth/v1/authenticator-sessions/web/{SYNTH_AUTHENTICATOR_SESSION_ID}/init"
            )))
            .respond_with(move |req: &Request| {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                let client_a = body["randomA"]["value"].as_str().unwrap();
                let (b_hex, key, m1, m2, big_a, big_b) = compute_server_srp(client_a, &resp_b64);
                let mut guard = state.lock().unwrap();
                guard.big_a = Some(big_a);
                guard.big_b = Some(big_b);
                guard.session_key = Some(key);
                guard.expected_m1 = Some(m1);
                guard.server_m2 = Some(m2);
                ResponseTemplate::new(200).set_body_json(json!({
                    "srpSalt": {"value": SYNTH_SRP_SALT},
                    "randomB": {"value": b_hex}
                }))
            })
            .mount(&server)
            .await;
    }

    // 9. SRP prove -> verifies M1 and flowValueProof, returns real M2.
    {
        let state = Arc::clone(&state);
        Mock::given(method("POST"))
            .and(path(format!(
                "/mitid-code-app-auth/v1/authenticator-sessions/web/{SYNTH_AUTHENTICATOR_SESSION_ID}/prove"
            )))
            .respond_with(move |req: &Request| {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                let got_m1 = body["m1"]["value"].as_str().unwrap();
                let got_fvp = body["flowValueProof"]["value"].as_str().unwrap();

                let guard = state.lock().unwrap();
                assert_eq!(got_m1, guard.expected_m1.as_deref().unwrap());

                let client_hash = client_hash_hex();
                let flow_values = FlowValues {
                    authenticator_session_id: SYNTH_AUTHENTICATOR_SESSION_ID,
                    authenticator_session_flow_key: SYNTH_FLOW_KEY,
                    client_hash: &client_hash,
                    eafe_hash: SYNTH_EAFE_HASH,
                    broker_security_context: SYNTH_BSC,
                    reference_text_header: SYNTH_REF_HEADER,
                    reference_text_body: SYNTH_REF_BODY,
                    service_provider_name: SYNTH_SP_NAME,
                };
                let expected_fvp = create_flow_value_proof(
                    guard.session_key.as_ref().unwrap(),
                    &flow_values.proof_data(),
                )
                .unwrap();
                assert_eq!(got_fvp, expected_fvp);

                ResponseTemplate::new(200).set_body_json(json!({
                    "m2": {"value": guard.server_m2.as_deref().unwrap()}
                }))
            })
            .mount(&server)
            .await;
    }

    // 10. SRP verify -> decrypts encAuth with AES-256-GCM and verifies the signature bytes.
    {
        let state = Arc::clone(&state);
        let expected_sig = signature_bytes.clone();
        Mock::given(method("POST"))
            .and(path(format!(
                "/mitid-code-app-auth/v1/authenticator-sessions/web/{SYNTH_AUTHENTICATOR_SESSION_ID}/verify"
            )))
            .respond_with(move |req: &Request| {
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                let enc_auth = body["encAuth"].as_str().unwrap();
                let raw = general_purpose::STANDARD.decode(enc_auth).unwrap();
                assert!(raw.len() > 16);
                let (iv, ct) = raw.split_at(16);
                let mut guard = state.lock().unwrap();
                let key = guard.session_key.unwrap();
                let cipher = AesGcm::<Aes256, U16>::new_from_slice(&key).unwrap();
                let nonce_bytes: [u8; 16] = iv.try_into().unwrap();
                let nonce = Nonce::<U16>::from(nonce_bytes);
                let plaintext = cipher.decrypt(&nonce, ct).unwrap();
                assert_eq!(plaintext, expected_sig);
                guard.verified_signature = Some(plaintext);
                ResponseTemplate::new(204)
            })
            .mount(&server)
            .await;
    }

    // 11. Finalization PUT -> returns authorizationCode.
    Mock::given(method("PUT"))
        .and(path(format!(
            "/mitid-core-client-backend/v1/authentication-sessions/{SYNTH_NEXT_SESSION_ID}/finalization"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "authorizationCode": SYNTH_AUTH_CODE
        })))
        .mount(&server)
        .await;

    let base_origin = Url::parse(&base_uri).unwrap();
    let config = ProbeConfig {
        base_origin: base_origin.clone(),
        policy: HostPolicy::LoopbackOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::DirectAdministrativeIdp {
            start_url: Some(base_origin.join("/administration/start").unwrap()),
        },
        simulator: Some(SimulatorConfig {
            base_origin,
            identity_id: SYNTH_IDENTITY_ID.to_owned(),
            authenticator_id: SYNTH_AUTH_ID.to_owned(),
            pin: SYNTH_SIM_PIN.to_owned(),
            poll_interval: Duration::from_millis(20),
            timeout: Duration::from_secs(5),
        }),
        poll_timeout: Duration::from_secs(5),
        max_polls: 30,
    };

    // Verify Debug output redacts all sensitive identifiers before running.
    let debug_cfg = format!("{config:?}");
    for secret in [
        SYNTH_USER_ID,
        SYNTH_IDENTITY_ID,
        SYNTH_AUTH_ID,
        SYNTH_SIM_PIN,
    ] {
        assert!(
            !debug_cfg.contains(secret),
            "ProbeConfig Debug leaked {secret}"
        );
    }

    let transport = ReqwestTransport::new().unwrap();
    let report = run_probe(transport, config).await.unwrap();

    assert_eq!(report.service_provider_name.as_deref(), Some(SYNTH_SP_NAME));
    assert!(report.simulator_approved);
    assert!(report.authorization_code_received);
    assert!(report.observed_challenges.contains(&"open_app".to_owned()));
    assert!(report.observed_challenges.contains(&"qr".to_owned()));
    assert!(state.lock().unwrap().verified_signature.is_some());

    // Verify report JSON and Debug never leak any secret or raw session/identity ID.
    let report_json = serde_json::to_string(&report).unwrap();
    for secret in [
        SYNTH_USER_ID,
        SYNTH_IDENTITY_ID,
        SYNTH_AUTH_ID,
        SYNTH_SIM_PIN,
        SYNTH_SESSION_ID,
        SYNTH_NEXT_SESSION_ID,
        SYNTH_AUTHENTICATOR_SESSION_ID,
        SYNTH_TICKET,
        SYNTH_AUTH_CODE,
    ] {
        assert!(
            !report_json.contains(secret),
            "ProbeReport JSON leaked {secret}: {report_json}"
        );
    }
}

#[tokio::test]
async fn refuses_production_mitid_origin_before_sending_any_request() {
    let config = ProbeConfig {
        base_origin: Url::parse("https://www.mitid.dk").unwrap(),
        policy: HostPolicy::PreprodOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::DirectAdministrativeIdp { start_url: None },
        simulator: None,
        poll_timeout: Duration::from_secs(1),
        max_polls: 1,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(failure.error, ProbeError::DisallowedOrigin { .. }));
    assert!(failure.steps.is_empty());
}

#[tokio::test]
async fn refuses_aux_pointing_to_production_mitid() {
    let prod_aux = json!({
        "coreClient": {
            "checksum": general_purpose::STANDARD.encode(SYNTH_CLIENT_CHECKSUM_BYTES),
        },
        "parameters": {
            "authenticationSessionId": SYNTH_SESSION_ID,
            "apiUrl": "https://www.mitid.dk/mitid-core-client-backend/v1/"
        }
    });
    let aux_b64 = general_purpose::STANDARD.encode(serde_json::to_vec(&prod_aux).unwrap());

    let config = ProbeConfig {
        base_origin: Url::parse(PREPROD_ORIGIN).unwrap(),
        policy: HostPolicy::PreprodOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::AuxBase64(aux_b64),
        simulator: None,
        poll_timeout: Duration::from_secs(1),
        max_polls: 1,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(failure.error, ProbeError::DisallowedOrigin { .. }));
    assert!(failure.steps.is_empty());
}

#[tokio::test]
async fn detects_schema_drift_and_returns_redacted_step_traces() {
    let server = MockServer::start().await;
    let base_uri = server.uri();

    Mock::given(method("GET"))
        .and(path(format!(
            "/mitid-core-client-backend/v1/authentication-sessions/{SYNTH_SESSION_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "unexpectedField": "protocol-drifted"
        })))
        .mount(&server)
        .await;

    let config = ProbeConfig {
        base_origin: Url::parse(&base_uri).unwrap(),
        policy: HostPolicy::LoopbackOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::SessionAndHash {
            session_id: SYNTH_SESSION_ID.to_owned(),
            client_hash_hex: client_hash_hex(),
        },
        simulator: None,
        poll_timeout: Duration::from_secs(1),
        max_polls: 1,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(failure.error, ProbeError::MitId(_)));
    assert_eq!(failure.steps.len(), 1);
    assert_eq!(
        failure.steps[0].path_template,
        "/mitid-core-client-backend/v1/authentication-sessions/{id}"
    );
    assert!(!failure.steps[0].path_template.contains(SYNTH_SESSION_ID));
}

async fn mount_begin_mocks(server: &MockServer, poll_url: &str) {
    Mock::given(method("GET"))
        .and(path(format!(
            "/mitid-core-client-backend/v1/authentication-sessions/{SYNTH_SESSION_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "brokerSecurityContext": SYNTH_BSC,
            "serviceProviderName": SYNTH_SP_NAME,
            "referenceTextHeader": SYNTH_REF_HEADER,
            "referenceTextBody": SYNTH_REF_BODY
        })))
        .mount(server)
        .await;

    Mock::given(method("PUT"))
        .and(path(format!(
            "/mitid-core-client-backend/v1/authentication-sessions/{SYNTH_SESSION_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!(
            "/mitid-core-client-backend/v2/authentication-sessions/{SYNTH_SESSION_ID}/next"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errors": null,
            "nextAuthenticator": {
                "authenticatorType": "APP",
                "authenticatorSessionFlowKey": SYNTH_FLOW_KEY,
                "eafeHash": SYNTH_EAFE_HASH,
                "authenticatorSessionId": SYNTH_AUTHENTICATOR_SESSION_ID
            },
            "combinations": [{"id": "S3"}]
        })))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path(format!(
            "/mitid-code-app-auth/v1/authenticator-sessions/web/{SYNTH_AUTHENTICATOR_SESSION_ID}/init-auth"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "pollUrl": poll_url,
            "ticket": SYNTH_TICKET
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn refuses_drifted_poll_url_pointing_to_production() {
    let server = MockServer::start().await;
    let base_uri = server.uri();
    // Even if init-auth returns a production MitID pollUrl, GuardedTransport blocks it.
    mount_begin_mocks(
        &server,
        "https://www.mitid.dk/mitid-code-app-state-notifier/poll",
    )
    .await;

    let config = ProbeConfig {
        base_origin: Url::parse(&base_uri).unwrap(),
        policy: HostPolicy::LoopbackOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::AuxBase64(synth_aux_b64(&base_uri)),
        simulator: None,
        poll_timeout: Duration::from_secs(2),
        max_polls: 3,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(failure.error, ProbeError::MitId(_)));
    // Only the 4 begin requests (GET session, PUT identity, POST next, POST init-auth) were sent;
    // the poll request to www.mitid.dk was blocked before execution.
    assert_eq!(failure.steps.len(), 4);
}

#[tokio::test]
async fn handles_app_rejection_outcome() {
    let server = MockServer::start().await;
    let base_uri = server.uri();
    mount_begin_mocks(
        &server,
        &format!("{base_uri}/mitid-code-app-state-notifier/poll"),
    )
    .await;

    Mock::given(method("POST"))
        .and(path("/mitid-code-app-state-notifier/poll"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "OK",
            "confirmation": false,
            "updateCount": 1
        })))
        .mount(&server)
        .await;

    let config = ProbeConfig {
        base_origin: Url::parse(&base_uri).unwrap(),
        policy: HostPolicy::LoopbackOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::AuxBase64(synth_aux_b64(&base_uri)),
        simulator: None,
        poll_timeout: Duration::from_secs(2),
        max_polls: 3,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(failure.error, ProbeError::Rejected));
    let methods: Vec<&str> = failure
        .steps
        .iter()
        .map(|step| step.method.as_str())
        .collect();
    assert_eq!(methods, ["GET", "PUT", "POST", "POST", "POST"]);
}

#[tokio::test]
async fn polling_stops_at_the_poll_budget_before_the_deadline() {
    let server = MockServer::start().await;
    let base_uri = server.uri();
    mount_begin_mocks(
        &server,
        &format!("{base_uri}/mitid-code-app-state-notifier/poll"),
    )
    .await;

    Mock::given(method("POST"))
        .and(path("/mitid-code-app-state-notifier/poll"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"status": "timeout"})))
        .mount(&server)
        .await;

    let config = ProbeConfig {
        base_origin: Url::parse(&base_uri).unwrap(),
        policy: HostPolicy::LoopbackOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::AuxBase64(synth_aux_b64(&base_uri)),
        simulator: None,
        poll_timeout: Duration::from_secs(3),
        max_polls: 1,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(failure.error, ProbeError::PollTimeout));
    // Four begin requests and exactly one poll.
    assert_eq!(failure.steps.len(), 5);
}

#[tokio::test]
async fn a_failing_start_url_stops_the_direct_bootstrap() {
    let server = MockServer::start().await;
    let base_uri = server.uri();

    Mock::given(method("GET"))
        .and(path("/administration/start"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let base_origin = Url::parse(&base_uri).unwrap();
    let config = ProbeConfig {
        base_origin: base_origin.clone(),
        policy: HostPolicy::LoopbackOnly,
        user_id: SYNTH_USER_ID.to_owned(),
        bootstrap: BootstrapMode::DirectAdministrativeIdp {
            start_url: Some(base_origin.join("/administration/start").unwrap()),
        },
        simulator: None,
        poll_timeout: Duration::from_secs(1),
        max_polls: 1,
    };

    let transport = ReqwestTransport::new().unwrap();
    let failure = run_probe(transport, config).await.unwrap_err();
    assert!(matches!(
        failure.error,
        ProbeError::BootstrapHttp { status: 404, .. }
    ));
    assert_eq!(failure.steps.len(), 1);
    assert_eq!(failure.steps[0].path_template, "/administration/start");
}
