#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use fake_studica::{
    spawn_http_with_state, spawn_https_with_state,
    state::{FakeConfig, SharedState},
    tls::FAKE_HOSTS,
};
use jiff::{Span, Timestamp, civil::Date, tz::TimeZone};
use mitid_auth::{
    MitIdError, ReqwestTransport, StudicaLogin,
    flow::{AppChallenge, PollOutcome},
};
use studica_api::{
    ApiError, ClientConfig, StudicaClient,
    auth::{AuthError, OAuthClient, OAuthConfig, PkceVerifier},
    models::exams::PublishedExamsForStudentQuery,
    models::schedule::{EntityType, SessionPlanQuery},
};
use studica_core::{
    Cache, StudicaSource, diff::diff, model::ScheduleEvent, poller::ScheduleSource,
};
use url::Url;

const REDIRECT_URI: &str = "https://app.studica.dk/";
const AUTHORIZE_URL: &str = "https://identity.kmd.dk/adfs/oauth2/authorize/";

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn build_tls_transport(tls_addr: SocketAddr, cert_pem: &str) -> ReqwestTransport {
    let cert = reqwest::Certificate::from_pem(cert_pem.as_bytes()).unwrap();
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .add_root_certificate(cert);
    for host in FAKE_HOSTS {
        builder = builder.resolve(host, tls_addr);
    }
    ReqwestTransport::from_client(builder.build().unwrap())
}

#[tokio::test]
async fn full_login_chain_oauth_pkce_refresh_studica_api_and_mutations() {
    let state = SharedState::new(FakeConfig {
        auto_approve_after: Some(Duration::ZERO),
        ..FakeConfig::default()
    })
    .unwrap();

    let now = Timestamp::now()
        .to_zoned_datetime(TimeZone::get("Europe/Copenhagen").unwrap())
        .datetime();
    let published_day = now.date().checked_add(Span::new().months(3)).unwrap();
    let beyond_horizon = now.date().checked_add(Span::new().months(13)).unwrap();
    for (id, day) in [
        ("exam-in-three-months", published_day),
        ("exam-next-year", beyond_horizon),
    ] {
        state
            .inner
            .lock()
            .unwrap()
            .studica
            .published_exams
            .push(serde_json::json!({
                "examTeamId": id,
                "subjectId": "synthetic-subject",
                "evaluationForm": "Written",
                "examType": "Exam",
                "activities": [{
                    "startTime": format!("{day}T08:00:00Z"),
                    "endTime": format!("{day}T10:00:00Z"),
                    "activityType": "Exam"
                }]
            }));
    }

    let https_server = spawn_https_with_state(loopback_ephemeral(), state.clone())
        .await
        .unwrap();
    let http_server = spawn_http_with_state(loopback_ephemeral(), state.clone())
        .await
        .unwrap();
    let cert_pem = https_server.cert_pem.as_deref().unwrap();

    let http_base = format!("http://{}", http_server.addr);
    let token_url = Url::parse(&format!("{http_base}/adfs/oauth2/token/")).unwrap();
    let authorize_base = Url::parse(AUTHORIZE_URL).unwrap();
    let redirect_uri = Url::parse(REDIRECT_URI).unwrap();

    let oauth = OAuthClient::new(
        OAuthConfig::studica(redirect_uri.clone()).with_endpoints(authorize_base, token_url),
    )
    .unwrap();
    let verifier = PkceVerifier::generate();
    let authorize = oauth.authorize_request(&verifier);

    // 1. Run the real StudicaLogin + ReqwestTransport over self-signed HTTPS.
    let transport = build_tls_transport(https_server.addr, cert_pem);
    let mut login = StudicaLogin::start(transport, authorize.url().clone(), redirect_uri)
        .await
        .unwrap();

    let initial = login.submit_username("fake-student").await.unwrap();
    assert!(matches!(initial, AppChallenge::OpenApp));

    // Poll 1: TQR two-frame QR challenge.
    let first = login.poll().await.unwrap();
    match first {
        PollOutcome::Pending(pending) => {
            assert!(matches!(pending.challenge, AppChallenge::Qr(_)));
            assert_eq!(pending.update_count, 1);
        }
        other => panic!("expected TQR pending challenge, got {other:?}"),
    }

    // Poll 2: channel_verified.
    let second = login.poll().await.unwrap();
    match second {
        PollOutcome::Pending(pending) => {
            assert!(matches!(pending.challenge, AppChallenge::AwaitingApproval));
            assert_eq!(pending.update_count, 2);
        }
        other => panic!("expected channel_verified pending, got {other:?}"),
    }

    // Poll 3: approved.
    let third = login.poll().await.unwrap();
    assert!(matches!(third, PollOutcome::Approved));

    // Finish: SRP-6a init/prove/verify, finalization, and SAML return hops -> OAuth code & state.
    let auth_response = login.finish().await.unwrap();
    assert_eq!(auth_response.state(), authorize.state());
    assert!(!auth_response.code().is_empty());

    // 2. Verify PKCE S256 check rejects a wrong verifier.
    let wrong_verifier = PkceVerifier::generate();
    let bad_exchange = oauth
        .exchange_code(auth_response.code(), &wrong_verifier)
        .await;
    assert!(matches!(
        bad_exchange,
        Err(AuthError::AuthorizationCodeRejected)
    ));

    // 3. Exchange the authorization code with the real PKCE verifier.
    let tokens = oauth
        .exchange_code(auth_response.code(), &verifier)
        .await
        .unwrap();
    let refresh_1 = tokens.refresh_token().unwrap().to_owned();

    // Replaying the same authorization code must fail with invalid_grant.
    let replay = oauth.exchange_code(auth_response.code(), &verifier).await;
    assert!(matches!(replay, Err(AuthError::AuthorizationCodeRejected)));

    // 4. Refresh with rotation: old refresh token is invalidated.
    let rotated = oauth.refresh(&refresh_1).await.unwrap();
    let refresh_2 = rotated.refresh_token().unwrap().to_owned();
    assert_ne!(refresh_1, refresh_2);
    let reused = oauth.refresh(&refresh_1).await;
    assert!(matches!(reused, Err(AuthError::RefreshTokenExpired)));

    // 5. Fetch schools, claims, profile, and session plan through StudicaClient & StudicaSource.
    let api_base = Url::parse(&format!("{http_base}/")).unwrap();
    let pre_client =
        StudicaClient::new(ClientConfig::new(api_base.clone()), rotated.session()).unwrap();
    let schools = pre_client.available_schools().await.unwrap();
    assert_eq!(schools.len(), 1);
    let school_code = schools[0].school_code.clone();

    let client = StudicaClient::new(
        ClientConfig::new(api_base).with_school_code(school_code),
        rotated.session(),
    )
    .unwrap();
    let claims = client.authorization_claims().await.unwrap();
    let entity_id = claims.user_roles[0].entity_id.clone();
    let profile = client
        .student_profile_for_student(&entity_id)
        .await
        .unwrap();
    assert_eq!(profile.id, entity_id);

    let from = Date::constant(2026, 11, 9);
    let to = Date::constant(2026, 11, 15);
    let raw_plan = client
        .session_plan(SessionPlanQuery::new(
            from,
            to,
            &entity_id,
            EntityType::Student,
        ))
        .await
        .unwrap();
    assert_eq!(raw_plan.sessions.len(), 3);

    // The fake serves exam dates inclusively and filters out records outside the request.
    let narrow_exams = client
        .published_exams_for_student(
            PublishedExamsForStudentQuery::new(&entity_id).within(published_day, published_day),
        )
        .await
        .unwrap();
    assert_eq!(narrow_exams.len(), 1);
    assert_eq!(narrow_exams[0].exam_team_id, "exam-in-three-months");

    // 6. Exercise StudicaSource + schedule mutations (`/_fake/mutate?kind=...`).
    let source = StudicaSource::new(client, entity_id);
    let (scheduled_from, scheduled_to) = studica_core::poller::fetch_window(now).unwrap();
    let scheduled = source.fetch(scheduled_from, scheduled_to).await.unwrap();
    assert!(published_day > scheduled.to);
    assert!(
        scheduled
            .exams
            .iter()
            .all(|exam| exam.id.0 != "exam-next-year")
    );
    let distant = scheduled
        .exams
        .iter()
        .find(|exam| exam.id.0 == "exam-in-three-months")
        .unwrap();
    assert_eq!(distant.activities[0].time.start.date(), published_day);
    let cache = Cache::open_in_memory().unwrap();
    cache.save_snapshot(&scheduled).unwrap();
    cache.prune(now).unwrap();
    let loaded = cache
        .load_scheduled_snapshot(scheduled_from, scheduled_to, now.date())
        .unwrap();
    assert_eq!(
        loaded.exams.iter().find(|exam| exam.id == distant.id),
        Some(distant)
    );

    let baseline = source.fetch(from, to).await.unwrap();
    assert_eq!(baseline.lessons.len(), 3);

    let control = reqwest::Client::new();
    let resp = control
        .post(format!("{http_base}/_fake/mutate?kind=room"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "mutate room failed");
    let after_room = source.fetch(from, to).await.unwrap();
    let room_events = diff(&baseline, &after_room);
    assert!(
        room_events
            .iter()
            .any(|e| matches!(e, ScheduleEvent::RoomChanged { .. })),
        "expected RoomChanged in {room_events:?}"
    );

    for kind in ["cancel", "time", "add"] {
        let resp = control
            .post(format!("{http_base}/_fake/mutate?kind={kind}"))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success(), "mutate {kind} failed");
    }

    let mutated = source.fetch(from, to).await.unwrap();
    let events = diff(&after_room, &mutated);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ScheduleEvent::LessonCancelled { .. })),
        "expected LessonCancelled in {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ScheduleEvent::TimeShifted { .. })),
        "expected TimeShifted in {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ScheduleEvent::LessonAdded { .. })),
        "expected LessonAdded in {events:?}"
    );

    // 7. Expire tokens via `/_fake/expire-tokens?refresh=true` -> 401 and invalid_grant.
    let resp = control
        .post(format!("{http_base}/_fake/expire-tokens?refresh=true"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    let expired_api = pre_client.available_schools().await;
    assert!(matches!(expired_api, Err(ApiError::Unauthorized)));

    let expired_refresh = oauth.refresh(&refresh_2).await;
    assert!(matches!(
        expired_refresh,
        Err(AuthError::RefreshTokenExpired)
    ));

    http_server.shutdown().await;
    https_server.shutdown().await;
}

#[tokio::test]
async fn manual_approve_and_reject_via_control_endpoints() {
    let state = SharedState::new(FakeConfig {
        auto_approve_after: None,
        ..FakeConfig::default()
    })
    .unwrap();
    let https_server = spawn_https_with_state(loopback_ephemeral(), state.clone())
        .await
        .unwrap();
    let http_server = spawn_http_with_state(loopback_ephemeral(), state.clone())
        .await
        .unwrap();
    let cert_pem = https_server.cert_pem.as_deref().unwrap();
    let http_base = format!("http://{}", http_server.addr);

    let oauth = OAuthClient::new(OAuthConfig::studica(Url::parse(REDIRECT_URI).unwrap())).unwrap();
    let verifier = PkceVerifier::generate();
    let authorize = oauth.authorize_request(&verifier);

    // Approve path: manual approve wakes long-poll and completes login.
    let transport = build_tls_transport(https_server.addr, cert_pem);
    let mut login = StudicaLogin::start(
        transport,
        authorize.url().clone(),
        Url::parse(REDIRECT_URI).unwrap(),
    )
    .await
    .unwrap();
    login.submit_username("manual-user").await.unwrap();

    // First poll yields TQR.
    let tqr = login.poll().await.unwrap();
    assert!(matches!(
        tqr,
        PollOutcome::Pending(ref p) if matches!(p.challenge, AppChallenge::Qr(_))
    ));

    // Trigger `/_fake/approve` concurrently while polling.
    let approve_url = format!("{http_base}/_fake/approve");
    let approver = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        let resp = reqwest::Client::new()
            .post(approve_url)
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success());
    });
    let approved = login.poll().await.unwrap();
    approver.await.unwrap();
    assert!(matches!(approved, PollOutcome::Approved));
    let response = login.finish().await.unwrap();
    assert_eq!(response.state(), authorize.state());

    // Reject path: `/_fake/reject` produces AuthenticationRejected.
    let verifier2 = PkceVerifier::generate();
    let authorize2 = oauth.authorize_request(&verifier2);
    let transport2 = build_tls_transport(https_server.addr, cert_pem);
    let mut login2 = StudicaLogin::start(
        transport2,
        authorize2.url().clone(),
        Url::parse(REDIRECT_URI).unwrap(),
    )
    .await
    .unwrap();
    login2.submit_username("manual-user").await.unwrap();
    let _ = login2.poll().await.unwrap();

    let resp = reqwest::Client::new()
        .post(format!("{http_base}/_fake/reject"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    let rejected = login2.poll().await;
    assert!(matches!(
        rejected,
        Err(MitIdError::AuthenticationRejected { .. })
    ));

    http_server.shutdown().await;
    https_server.shutdown().await;
}

#[tokio::test]
async fn bot_check_redirect_maps_to_bot_challenge_error() {
    let state = SharedState::new(FakeConfig {
        bot_check_armed: true,
        ..FakeConfig::default()
    })
    .unwrap()
    .with_initial_bot_check();

    let https_server = spawn_https_with_state(loopback_ephemeral(), state)
        .await
        .unwrap();
    let cert_pem = https_server.cert_pem.as_deref().unwrap();

    let oauth = OAuthClient::new(OAuthConfig::studica(Url::parse(REDIRECT_URI).unwrap())).unwrap();
    let verifier = PkceVerifier::generate();
    let authorize = oauth.authorize_request(&verifier);

    let transport = build_tls_transport(https_server.addr, cert_pem);
    let err = StudicaLogin::start(
        transport,
        authorize.url().clone(),
        Url::parse(REDIRECT_URI).unwrap(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, MitIdError::BotChallenge));

    https_server.shutdown().await;
}

#[tokio::test]
async fn plain_http_mode_serves_chain_and_guards_api() {
    let server = fake_studica::spawn_http(loopback_ephemeral(), FakeConfig::default())
        .await
        .unwrap();
    let base = format!("http://{}", server.addr);
    let client = reqwest::Client::builder()
        .no_proxy()
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // Unauthenticated Studica API call must return 401.
    let unauth = client
        .get(format!("{base}/api-permission-management/AvailableSchools"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Hop 1 over plain HTTP stays on http://127.0.0.1:<port>.
    let verifier = PkceVerifier::generate();
    let hop1 = client
        .get(format!(
            "{base}/adfs/oauth2/authorize/?client_id=test&redirect_uri=https%3A%2F%2Fapp.studica.dk%2F\
             &response_type=code&scope=openid&state=st1&nonce=n1&code_challenge={}&code_challenge_method=S256\
             &domain_hint=unilogin-idp-prod",
            verifier.challenge()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(hop1.status(), reqwest::StatusCode::FOUND);
    let loc1 = hop1
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        loc1.starts_with(&base),
        "expected loopback redirect: {loc1}"
    );
    assert!(loc1.contains("RedirectToIdentityProvider=unilogin-idp-prod"));

    // Hop 7 -> Hop 8 over plain HTTP disambiguates /idp/saml/3.0/ via _hop=mitid.
    let hop7 = client
        .get(format!("{base}/idp/saml/3.0/?RelayState=r1"))
        .send()
        .await
        .unwrap();
    assert_eq!(hop7.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
    let loc7 = hop7
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(loc7.contains("_hop=mitid"), "expected _hop=mitid in {loc7}");

    let hop8 = client.get(&loc7).send().await.unwrap();
    assert_eq!(hop8.status(), reqwest::StatusCode::FOUND);
    assert_eq!(
        hop8.headers().get("location").unwrap().to_str().unwrap(),
        "/login/mitid"
    );

    server.shutdown().await;
}
