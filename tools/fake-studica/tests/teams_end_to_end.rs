#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use fake_studica::{spawn_http, state::FakeConfig};
use jiff::civil::Date;
use studica_api::{
    models::teams::{
        auth::{DEVICE_CODE_ENDPOINT, TOKEN_ENDPOINT},
        topics::TopicRequest,
    },
    session::Session,
    teams::{DeviceCodePoll, TeamsAuthClient, TeamsAuthConfig, TeamsClient, TeamsClientConfig},
};
use studica_core::{
    model::{AssignmentStatus, GradeKind},
    poller::SourceError,
    teams_source::TeamsSource,
};
use url::Url;

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn auth_client(base: &str) -> TeamsAuthClient {
    let config = TeamsAuthConfig::production().unwrap().with_endpoints(
        Url::parse(&format!("{base}organizations/oauth2/v2.0/devicecode")).unwrap(),
        Url::parse(&format!("{base}organizations/oauth2/v2.0/token")).unwrap(),
    );
    assert!(DEVICE_CODE_ENDPOINT.contains("login.microsoftonline.com"));
    assert!(TOKEN_ENDPOINT.contains("login.microsoftonline.com"));
    TeamsAuthClient::new(config).unwrap()
}

fn teams_client(base: &str, token: &str) -> TeamsClient {
    TeamsClient::new(
        TeamsClientConfig::build(base, base)
            .unwrap()
            .with_school_code("<school-code>"),
        Session::with_bearer(token),
    )
    .unwrap()
}

async fn control(base: &str, path: &str) {
    let response = reqwest::Client::new()
        .post(format!(
            "{}/_fake/microsoft/{path}",
            base.trim_end_matches('/')
        ))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "control {path} failed");
}

#[tokio::test]
async fn device_code_teams_api_and_teams_source_work_end_to_end() {
    let server = spawn_http(loopback_ephemeral(), FakeConfig::default())
        .await
        .unwrap();
    let base = format!("http://{}/", server.addr);
    let auth = auth_client(&base);

    let code = auth.start_device_code().await.unwrap();
    assert_eq!(code.interval.as_secs(), 1);
    assert!(matches!(
        auth.poll(&code).await.unwrap(),
        DeviceCodePoll::Pending { retry_after } if retry_after.as_secs() == 1
    ));
    assert!(matches!(
        auth.poll(&code).await.unwrap(),
        DeviceCodePoll::Pending { retry_after } if retry_after.as_secs() == 6
    ));
    control(&base, "approve").await;
    let tokens = match auth.poll(&code).await.unwrap() {
        DeviceCodePoll::Completed(tokens) => tokens,
        DeviceCodePoll::Pending { .. } => panic!("approved code stayed pending"),
    };
    let refresh_1 = tokens.refresh_token().unwrap().to_owned();
    let rotated = auth.refresh(&refresh_1).await.unwrap();
    let refresh_2 = rotated.refresh_token().unwrap().to_owned();
    assert_ne!(refresh_1, refresh_2);
    assert!(matches!(
        auth.refresh(&refresh_1).await,
        Err(studica_api::teams::TeamsError::RefreshTokenExpired)
    ));

    let client = teams_client(&base, tokens.access_token());
    let no_class_ids: Vec<String> = Vec::new();
    let no_classes = Vec::new();
    let topics = TopicRequest {
        action_type: "GetTopics",
        class_ids: &no_class_ids,
        classes: &no_classes,
    };
    assert!(matches!(
        client.topics(&topics).await.unwrap(),
        studica_api::models::teams::topics::TopicResponse::Detail(_)
    ));
    let source = TeamsSource::new(client, "0b5c093f-8d43-6522-d22e-57e60d50e8d4");
    let update = source
        .fetch_work(Date::constant(2026, 11, 9), Date::constant(2026, 11, 15))
        .await
        .unwrap();
    assert!(!update.assignments.is_empty());
    assert!(update.assignments.iter().any(|item| !item.title.is_empty()));
    assert!(update.assignments.iter().any(|item| {
        matches!(
            item.status,
            AssignmentStatus::HandedIn | AssignmentStatus::Late | AssignmentStatus::Graded
        )
    }));
    assert!(
        update
            .assignments
            .iter()
            .any(|item| item.status == AssignmentStatus::NotHandedIn)
    );
    assert!(!update.homework.is_empty());
    assert!(
        update
            .homework
            .iter()
            .any(|item| !item.text.is_empty() && item.due.is_some())
    );
    let statistics = update.statistics.unwrap();
    assert!(!statistics.absence.per_subject.is_empty());
    assert!(statistics.absence.overall_registrations > 0);
    assert!(
        statistics
            .absence
            .per_subject
            .iter()
            .any(|item| item.hours.is_some())
    );
    assert!(!statistics.grades.is_empty());
    assert!(
        statistics
            .grades
            .iter()
            .any(|item| !item.grade_label.is_empty())
    );
    assert!(
        statistics
            .grades
            .iter()
            .any(|item| item.kind == GradeKind::Exam)
    );

    server.shutdown().await;
}

#[tokio::test]
async fn device_code_decline_block_and_expiry_are_controllable() {
    let server = spawn_http(loopback_ephemeral(), FakeConfig::default())
        .await
        .unwrap();
    let base = format!("http://{}/", server.addr);
    let auth = auth_client(&base);

    let declined = auth.start_device_code().await.unwrap();
    control(&base, "decline").await;
    assert!(matches!(
        auth.poll(&declined).await,
        Err(studica_api::teams::TeamsError::Declined)
    ));

    let blocked = auth.start_device_code().await.unwrap();
    control(&base, "block").await;
    assert!(matches!(
        auth.poll(&blocked).await,
        Err(studica_api::teams::TeamsError::Blocked)
    ));

    let expired = auth.start_device_code().await.unwrap();
    control(&base, "expire").await;
    assert!(matches!(
        auth.poll(&expired).await,
        Err(studica_api::teams::TeamsError::DeviceCodeExpired)
    ));
    server.shutdown().await;
}

async fn approved_tokens(base: &str) -> studica_api::teams::MicrosoftTokens {
    let auth = auth_client(base);
    let code = auth.start_device_code().await.unwrap();
    control(base, "approve").await;
    match auth.poll(&code).await.unwrap() {
        DeviceCodePoll::Completed(tokens) => tokens,
        DeviceCodePoll::Pending { .. } => panic!("approved code stayed pending"),
    }
}

#[tokio::test]
async fn teams_source_maps_401_and_client_rediscovers_a_stale_function_key() {
    let server = spawn_http(loopback_ephemeral(), FakeConfig::default())
        .await
        .unwrap();
    let base = format!("http://{}/", server.addr);
    let tokens = approved_tokens(&base).await;
    let valid = teams_client(&base, tokens.access_token());
    let source = TeamsSource::new(valid, "0b5c093f-8d43-6522-d22e-57e60d50e8d4");
    let update = source
        .fetch_work(Date::constant(2026, 11, 9), Date::constant(2026, 11, 15))
        .await
        .unwrap();
    assert!(!update.assignments.is_empty());

    control(&base, "rotate-key").await;
    let refreshed = source
        .fetch_work(Date::constant(2026, 11, 9), Date::constant(2026, 11, 15))
        .await
        .unwrap();
    assert!(!refreshed.assignments.is_empty());

    let wrong_school = TeamsClient::new(
        TeamsClientConfig::build(&base, &base)
            .unwrap()
            .with_school_code("wrong-school"),
        Session::with_bearer(tokens.access_token()),
    )
    .unwrap();
    let rejected_school = TeamsSource::new(wrong_school, "0b5c093f-8d43-6522-d22e-57e60d50e8d4");
    // A persistent 403 (wrong school code) is a policy error, not an expired session: it must not
    // pause work sync behind a Microsoft re-sign-in (issue #14, finding 6).
    assert!(matches!(
        rejected_school
            .fetch_work(Date::constant(2026, 11, 9), Date::constant(2026, 11, 15))
            .await,
        Err(SourceError::Other)
    ));

    let expired = TeamsSource::new(
        teams_client(&base, "invalid-access-token"),
        "0b5c093f-8d43-6522-d22e-57e60d50e8d4",
    );
    assert!(matches!(
        expired
            .fetch_work(Date::constant(2026, 11, 9), Date::constant(2026, 11, 15))
            .await,
        Err(SourceError::MicrosoftUnauthorized)
    ));
    server.shutdown().await;
}
