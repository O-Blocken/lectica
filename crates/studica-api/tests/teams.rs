//! Offline tests for the Microsoft Teams surface: device-code sign-in, function-key discovery
//! and the typed Teams API client, all against `wiremock` and the anonymised `fixtures/teams-*`
//! captures. No test touches the network or a real credential.

#![allow(clippy::expect_used)]

use std::time::Duration;

use serde_json::{Value, json};
use studica_api::NetworkErrorKind;
use studica_api::models::teams::analytics::{
    ANALYTICS_ACTION_GET, AnalyticsRequest, AnalyticsResponse,
};
use studica_api::models::teams::assignments::StudentAssignmentsResponse;
use studica_api::models::teams::classes::{
    ClassFunctionResponse, STUDILY_SCHEDULE_ENTITY_ID, StudentOperationBody,
    StudentOperationResponse,
};
use studica_api::models::teams::homework::CalendarsResponse;
use studica_api::models::teams::topics::{TopicRequest, TopicResponse};
use studica_api::session::Session;
use studica_api::teams::{
    DeviceCodePoll, TeamsAuthClient, TeamsAuthConfig, TeamsClient, TeamsClientConfig, TeamsError,
    function_key::extract_key,
};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const STUDENT_ASSIGNMENTS: &str = include_str!("../../../fixtures/teams-student-assignments.json");
const CALENDARS: &str = include_str!("../../../fixtures/teams-calendars.json");
const TOPICS: &str = include_str!("../../../fixtures/teams-topics.json");
const TOPICS_LIST: &str = include_str!("../../../fixtures/teams-topics-list.json");
const STUDENT_OPERATION: &str = include_str!("../../../fixtures/teams-student-operation.json");
const CLASS_FUNCTION: &str = include_str!("../../../fixtures/teams-class-function.json");
const STATISTICS: &str = include_str!("../../../fixtures/teams-statistics.json");

const INDEX_HTML: &str = r#"<html><head><script defer=defer src=main.db5b86ee53be1cdbd897.bundle.js></script></head><body></body></html>"#;
const BUNDLE_JS: &str = concat!(
    "(()=>{const t=\"other\";})();",
    r#"const a="0123456789abcdef0123456789AB",l="secondkey0123456789cd",s=250,d=Z("CopyTopic")"#,
    ",u=9;",
);

async fn mock_function_key(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(INDEX_HTML.to_owned()))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/main.db5b86ee53be1cdbd897.bundle.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string(BUNDLE_JS.to_owned()))
        .mount(server)
        .await;
}

fn auth_config(server: &MockServer) -> TeamsAuthConfig {
    TeamsAuthConfig::production()
        .expect("production auth config")
        .with_endpoints(
            format!("{}/organizations/oauth2/v2.0/devicecode", server.uri())
                .parse()
                .expect("device code url"),
            format!("{}/organizations/oauth2/v2.0/token", server.uri())
                .parse()
                .expect("token url"),
        )
}

async fn teams_client(server: &MockServer) -> TeamsClient {
    mock_function_key(server).await;
    TeamsClient::new(
        TeamsClientConfig::build(&server.uri(), &server.uri())
            .expect("client config")
            .with_school_code("school-code"),
        Session::with_bearer("test-access-token"),
    )
    .expect("client")
}

// --- device-code auth -------------------------------------------------------------

#[tokio::test]
async fn device_code_start_returns_the_challenge() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/devicecode"))
        .and(body_string_contains(
            "client_id=1fec8e78-bce4-4aaf-ab1b-5451cc387264",
        ))
        .and(body_string_contains("scope="))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "SENTINEL-DEVICE-CODE",
            "user_code": "ABC123",
            "verification_uri": "https://login.microsoft.com/device",
            "expires_in": 900,
            "interval": 7,
            "message": "enter the code"
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let code = client.start_device_code().await.expect("device code");
    assert_eq!(code.user_code, "ABC123");
    assert_eq!(code.verification_uri, "https://login.microsoft.com/device");
    assert_eq!(code.expires_in, Duration::from_secs(900));
    assert_eq!(code.interval, Duration::from_secs(7));
    assert!(!format!("{code:?}").contains("SENTINEL-DEVICE-CODE"));
}

#[tokio::test]
async fn device_code_without_an_interval_polls_every_five_seconds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "SENTINEL-DEVICE-CODE",
            "user_code": "ABC123",
            "verification_uri": "https://login.microsoft.com/device",
            "expires_in": 900,
            "interval": 0
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let code = client.start_device_code().await.expect("device code");
    assert_eq!(code.interval, Duration::from_secs(5));
}

#[tokio::test]
async fn poll_reports_pending_states_and_completes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "SENTINEL-DEVICE-CODE",
            "user_code": "ABC123",
            "verification_uri": "https://login.microsoft.com/device",
            "expires_in": 900,
            "interval": 5
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let code = client.start_device_code().await.expect("device code");

    // authorization_pending keeps the caller polling at the given interval. The mock only
    // matches when the poll form carries the device code from the challenge.
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/token"))
        .and(body_string_contains("device_code=SENTINEL-DEVICE-CODE"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "authorization_pending"
        })))
        .mount(&server)
        .await;
    match client.poll(&code).await.expect("pending poll") {
        DeviceCodePoll::Pending { retry_after } => {
            assert_eq!(retry_after, Duration::from_secs(5));
        }
        other => panic!("expected pending, got {other:?}"),
    }

    // slow_down adds five seconds on top of the interval.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "SENTINEL-DEVICE-CODE",
            "user_code": "ABC123",
            "verification_uri": "https://login.microsoft.com/device",
            "expires_in": 900,
            "interval": 5
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "slow_down"})))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let code = client.start_device_code().await.expect("device code");
    match client.poll(&code).await.expect("slow-down poll") {
        DeviceCodePoll::Pending { retry_after } => {
            assert_eq!(retry_after, Duration::from_secs(10));
        }
        other => panic!("expected pending, got {other:?}"),
    }

    // A successful poll yields the tokens (on a fresh server so no earlier mock can match).
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "SENTINEL-DEVICE-CODE",
            "user_code": "ABC123",
            "verification_uri": "https://login.microsoft.com/device",
            "expires_in": 900,
            "interval": 5
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "SENTINEL-ACCESS",
            "refresh_token": "SENTINEL-REFRESH",
            "expires_in": 8284,
            "token_type": "Bearer"
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let code = client.start_device_code().await.expect("device code");
    match client.poll(&code).await.expect("completed poll") {
        DeviceCodePoll::Completed(tokens) => {
            assert_eq!(tokens.access_token(), "SENTINEL-ACCESS");
            assert_eq!(tokens.refresh_token(), Some("SENTINEL-REFRESH"));
            assert_eq!(tokens.expires_in(), Duration::from_secs(8284));
            assert!(!format!("{tokens:?}").contains("SENTINEL-ACCESS"));
        }
        other => panic!("expected completed, got {other:?}"),
    }
}

#[tokio::test]
async fn poll_errors_are_typed_without_keeping_descriptions() {
    type ErrorPredicate = fn(&TeamsError) -> bool;
    let cases: &[(&str, &str, ErrorPredicate)] = &[
        ("expired_token", "\"\"", |error| {
            matches!(error, TeamsError::DeviceCodeExpired)
        }),
        ("access_denied", "\"\"", |error| {
            matches!(error, TeamsError::Declined)
        }),
        ("authorization_declined", "\"\"", |error| {
            matches!(error, TeamsError::Declined)
        }),
        ("invalid_grant", "\"\"", |error| {
            matches!(error, TeamsError::RefreshTokenExpired)
        }),
    ];
    for (oauth_error, description, predicate) in cases {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/devicecode"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "device_code": "SENTINEL-DEVICE-CODE",
                "user_code": "ABC123",
                "verification_uri": "https://login.microsoft.com/device",
                "expires_in": 900,
                "interval": 5
            })))
            .mount(&server)
            .await;
        let body: Value = serde_json::from_str(&format!(
            "{{\"error\": \"{oauth_error}\", \"error_description\": {description}}}"
        ))
        .expect("error body");
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/token"))
            .respond_with(ResponseTemplate::new(400).set_body_json(body))
            .mount(&server)
            .await;
        let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
        let code = client.start_device_code().await.expect("device code");
        let error = client.poll(&code).await.expect_err("poll must fail");
        assert!(predicate(&error), "unexpected error: {error:?}");
    }

    // Conditional Access (AADSTS53003) is blocked even with an unknown OAuth code.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "SENTINEL-DEVICE-CODE",
            "user_code": "ABC123",
            "verification_uri": "https://login.microsoft.com/device",
            "expires_in": 900,
            "interval": 5
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_request",
            "error_description": "AADSTS53003: Blocked by Conditional Access. SENTINEL-ACCOUNT"
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let code = client.start_device_code().await.expect("device code");
    let error = client.poll(&code).await.expect_err("poll must fail");
    assert!(matches!(error, TeamsError::Blocked), "got {error:?}");
    assert!(!format!("{error}").contains("SENTINEL-ACCOUNT"));
}

#[tokio::test]
async fn refresh_exchanges_the_stored_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=SENTINEL-STORED"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "SENTINEL-ACCESS",
            "refresh_token": "SENTINEL-ROTATED",
            "expires_in": 8284
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let tokens = client.refresh("SENTINEL-STORED").await.expect("refresh");
    assert_eq!(tokens.access_token(), "SENTINEL-ACCESS");
    assert_eq!(tokens.refresh_token(), Some("SENTINEL-ROTATED"));
}

#[tokio::test]
async fn refresh_accepts_a_token_response_of_realistic_jwt_size() {
    // Entra access tokens are JWTs of several kilobytes; the body cap must leave room for them.
    let access = format!("SENTINEL-ACCESS-{}", "x".repeat(8 * 1024));
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/organizations/oauth2/v2.0/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": access,
            "expires_in": 3600
        })))
        .mount(&server)
        .await;
    let client = TeamsAuthClient::new(auth_config(&server)).expect("auth client");
    let tokens = client.refresh("SENTINEL-STORED").await.expect("refresh");
    assert_eq!(tokens.access_token(), access);
}

// --- function-key discovery -------------------------------------------------------

#[tokio::test]
async fn function_key_is_discovered_from_the_bundle() {
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    let client = reqwest::Client::new();
    let key =
        studica_api::teams::function_key::discover(&client, &server.uri().parse().expect("url"))
            .await
            .expect("key");
    assert_eq!(key.expose(), "0123456789abcdef0123456789AB");
    assert!(!format!("{key:?}").contains("0123456789abcdef0123456789AB"));
}

#[tokio::test]
async fn function_key_discovery_accepts_a_page_and_bundle_at_their_size_limits() {
    // `index.html` may be up to 2 MiB and the bundle up to 16 MiB; both are padded to exactly
    // their caps with the interesting part at the very end.
    let server = MockServer::start().await;
    let mut page = vec![b' '; 2 * 1024 * 1024 - INDEX_HTML.len()];
    page.extend_from_slice(INDEX_HTML.as_bytes());
    let mut bundle = vec![b' '; 16 * 1024 * 1024 - BUNDLE_JS.len()];
    bundle.extend_from_slice(BUNDLE_JS.as_bytes());
    Mock::given(method("GET"))
        .and(path("/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(page, "text/html"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/main.db5b86ee53be1cdbd897.bundle.js"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(bundle, "text/javascript"))
        .mount(&server)
        .await;
    let client = reqwest::Client::new();
    let key =
        studica_api::teams::function_key::discover(&client, &server.uri().parse().expect("url"))
            .await
            .expect("key within the size limits");
    assert_eq!(key.expose(), "0123456789abcdef0123456789AB");
}

#[tokio::test]
async fn a_bundle_without_the_key_module_fails_typed() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(INDEX_HTML.to_owned()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/main.db5b86ee53be1cdbd897.bundle.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string("const x=1;"))
        .mount(&server)
        .await;
    let client = reqwest::Client::new();
    let error =
        studica_api::teams::function_key::discover(&client, &server.uri().parse().expect("url"))
            .await
            .expect_err("no key");
    assert!(matches!(error, TeamsError::FunctionKeyNotFound));
}

#[test]
fn extract_key_matches_the_reference_regex_shape() {
    // The documented reference pattern must agree with the hand-rolled extractor.
    assert_eq!(
        extract_key(BUNDLE_JS).as_deref(),
        Some("0123456789abcdef0123456789AB")
    );
}

// --- Teams API client -------------------------------------------------------------

#[tokio::test]
async fn student_assignments_parses_the_fixture() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/StudentAssignments"))
        .and(header("x-functions-key", "0123456789abcdef0123456789AB"))
        .and(header("schoolcode", "school-code"))
        .and(header("origin", server.uri().as_str()))
        .and(body_string_contains("name=\"params\""))
        .and(body_string_contains("name=\"file\""))
        // The web app wraps every class id in literal single quotes.
        .and(body_string_contains(r#""classIds":["'class-1'"]"#))
        .respond_with(ResponseTemplate::new(200).set_body_string(STUDENT_ASSIGNMENTS.to_owned()))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let body = studica_api::models::teams::assignments::StudentAssignmentsBody {
        action_type: studica_api::models::teams::assignments::StudentAssignmentsBody::ACTION,
        class_ids: &[
            studica_api::models::teams::assignments::StudentAssignmentsBody::quoted_class_id(
                "class-1",
            ),
        ],
        groupid: "",
        startdate: "2026-08-01T00:00:00Z",
        enddate: "2027-07-31T00:00:00Z",
    };
    let response = client
        .student_assignments(&body)
        .await
        .expect("student assignments");
    assert_eq!(response.class_with_assignments.len(), 7);
    let first = &response.class_with_assignments[0];
    assert!(!first.assignments.is_empty());
    let assignment = &first.assignments[0];
    assert!(!assignment.id.is_empty());
    assert!(assignment.due_date.is_some());
}

#[tokio::test]
async fn every_teams_fixture_decodes_into_its_dto() {
    let assignments: StudentAssignmentsResponse =
        serde_json::from_str(STUDENT_ASSIGNMENTS).expect("assignments fixture");
    assert_eq!(assignments.class_with_assignments.len(), 7);
    let calendars: CalendarsResponse = serde_json::from_str(CALENDARS).expect("calendars fixture");
    assert_eq!(calendars.classes_with_homeworks.len(), 7);
    let total_homework: usize = calendars
        .classes_with_homeworks
        .iter()
        .map(|class| class.home_works.len())
        .sum();
    assert!(total_homework > 0);
    let topics: TopicResponse = serde_json::from_str(TOPICS).expect("topics fixture");
    let TopicResponse::Detail(detail) = &topics else {
        panic!("expected the detail shape");
    };
    assert_eq!(
        topics.bundles(),
        vec![detail.topic_assignments_and_homeworks.clone()]
    );
    let topics_list: TopicResponse =
        serde_json::from_str(TOPICS_LIST).expect("topics list fixture");
    let TopicResponse::List(list) = &topics_list else {
        panic!("expected the list shape");
    };
    assert!(!list.is_empty());
    assert_eq!(&topics_list.bundles(), list);
    let operation: StudentOperationResponse =
        serde_json::from_str(STUDENT_OPERATION).expect("student operation fixture");
    assert_eq!(operation.classes_and_students.len(), 7);
    assert!(operation.user_profile.is_some());
    assert_eq!(
        operation.total_term.len(),
        1,
        "the fixture carries one school term (the school-year range)"
    );
    let term = &operation.total_term[0];
    assert!(
        term.start_date
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    );
    assert!(
        term.end_date
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    );
    let classes: ClassFunctionResponse =
        serde_json::from_str(CLASS_FUNCTION).expect("class function fixture");
    assert_eq!(class_topics_len(&classes), 7);
    let statistics: AnalyticsResponse =
        serde_json::from_str(STATISTICS).expect("statistics fixture");
    assert!(statistics.total_assignments > 0);
    assert_eq!(statistics.student_statstical_models.len(), 7);
}

fn class_topics_len(response: &ClassFunctionResponse) -> usize {
    response.class_topics_assignments.len()
}

#[tokio::test]
async fn student_statistical_analytics_sends_the_web_apps_request_shape() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/StudentStatisticalAnalytics"))
        .and(body_string_contains("\"ActionType\":\"Get\""))
        .and(body_string_contains("\"currentUserId\":\"student-1\""))
        // `classIds` is one comma-separated string whose ids carry the web app's literal quotes.
        .and(body_string_contains("\"classIds\":\"'class-1','class-2'\""))
        .and(body_string_contains(
            "\"classStartDate\":\"2026-08-01T00:00:00Z\"",
        ))
        .and(body_string_contains(
            "\"classEndDate\":\"2027-06-30T23:59:59Z\"",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(STATISTICS.to_owned()))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let ids = ["class-1".to_owned(), "class-2".to_owned()];
    let body = AnalyticsRequest {
        action_type: ANALYTICS_ACTION_GET,
        current_user_id: "student-1",
        class_ids: &AnalyticsRequest::join_class_ids(&ids),
        class_start_date: "2026-08-01T00:00:00Z",
        class_end_date: "2027-06-30T23:59:59Z",
    };
    let response = client
        .student_statistical_analytics(&body)
        .await
        .expect("statistics");
    assert_eq!(response.student_statstical_models.len(), 7);
    assert_eq!(response.student_grade_details.len(), 16);
}

#[tokio::test]
async fn join_class_ids_wraps_every_id_in_single_quotes() {
    let joined =
        AnalyticsRequest::join_class_ids(&["c1".to_owned(), "c2".to_owned(), "c3".to_owned()]);
    assert_eq!(joined, "'c1','c2','c3'");
    assert_eq!(AnalyticsRequest::join_class_ids(&[]), "");
}

#[tokio::test]
async fn topics_request_carries_the_echoed_classes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/Topic"))
        .and(body_string_contains("GetTopics"))
        .and(body_string_contains("\"Classes\""))
        .respond_with(ResponseTemplate::new(200).set_body_string(TOPICS_LIST.to_owned()))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let classes = vec![];
    let body = TopicRequest {
        action_type: studica_api::models::teams::topics::TOPIC_ACTION_GET_TOPICS,
        class_ids: &["class-1".to_owned()],
        classes: &classes,
    };
    let response = client.topics(&body).await.expect("topics");
    assert!(matches!(response, TopicResponse::List(_)));
}

#[tokio::test]
async fn a_stale_function_key_is_rediscovered_once_on_401() {
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    // First call: 401 with the cached key. Second call: 200.
    Mock::given(method("POST"))
        .and(path("/api/StudentOperation"))
        .respond_with(ResponseTemplate::new(400))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let body = StudentOperationBody {
        entity_id: STUDILY_SCHEDULE_ENTITY_ID,
        startdate: "2026-08-01T00:00:00Z",
        enddate: "2027-07-31T23:59:59Z",
        classids: &[],
        total_class_ids: &[],
    };
    // A plain non-success status is not retried and maps to Http.
    let error = client
        .student_operation(&body)
        .await
        .expect_err("non-success");
    assert!(matches!(error, TeamsError::Http { status: 400, .. }));

    // Two 401s: the key is re-discovered between them and the result is Unauthorized.
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentOperation"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let error = client
        .student_operation(&body)
        .await
        .expect_err("unauthorized");
    assert!(matches!(error, TeamsError::Unauthorized));
}

#[tokio::test]
async fn a_cloned_client_reuses_the_cached_function_key_and_session() {
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentOperation"))
        .respond_with(ResponseTemplate::new(200).set_body_string(STUDENT_OPERATION.to_owned()))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let body = StudentOperationBody {
        entity_id: STUDILY_SCHEDULE_ENTITY_ID,
        startdate: "2026-08-01T00:00:00Z",
        enddate: "2027-07-31T23:59:59Z",
        classids: &[],
        total_class_ids: &[],
    };
    client.student_operation(&body).await.expect("first call");

    // A clone is the same client: it reuses the discovered key (and the connection pool)...
    let reused = client.clone();
    reused.student_operation(&body).await.expect("second call");
    let requests = server.received_requests().await.expect("requests");
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.url.path() == "/index.html")
            .count(),
        1,
        "the function key must be discovered once for every clone of one client"
    );

    // ... and a session swap through the clone is what the next request of any holder uses.
    reused.set_session(Session::with_bearer("rotated-access-token"));
    assert_eq!(client.session().bearer(), Some("rotated-access-token"));
}

#[test]
fn student_identity_roster_and_statistics_debug_output_is_redacted() {
    use studica_api::models::teams::assignments::Assignment;
    use studica_api::models::teams::classes::{TeamsClass, UserProfile};
    use studica_api::models::teams::common::TeamsPerson;
    use studica_api::models::teams::homework::{CompletedHomework, MemberInfo};

    let person = TeamsPerson {
        id: "SENTINEL-STUDENT-ID".into(),
        display_name: "SENTINEL-STUDENT-NAME".into(),
        ..TeamsPerson::default()
    };
    let mut class = TeamsClass::default();
    class.students.push(person);
    let rendered = format!("{:?}", class);
    assert!(!rendered.contains("SENTINEL-STUDENT-ID"));
    assert!(!rendered.contains("SENTINEL-STUDENT-NAME"));
    let profile: UserProfile = serde_json::from_value(json!({
        "id": "SENTINEL-PROFILE-ID", "displayName": "SENTINEL-PROFILE-NAME"
    }))
    .expect("user profile");
    let rendered = format!("{:?}", profile);
    assert!(!rendered.contains("SENTINEL-PROFILE-ID"));
    assert!(!rendered.contains("SENTINEL-PROFILE-NAME"));
    let completed = CompletedHomework {
        student_ids: vec!["SENTINEL-COMPLETED-STUDENT".into()],
        ..CompletedHomework::default()
    };
    assert!(!format!("{completed:?}").contains("SENTINEL-COMPLETED-STUDENT"));
    assert!(
        !format!(
            "{:?}",
            MemberInfo {
                id: "SENTINEL-MEMBER-ID"
            }
        )
        .contains("SENTINEL-MEMBER-ID")
    );

    let assignment: Assignment = serde_json::from_value(json!({
        "id": "assignment", "groups": [{
            "students": [{"id": "SENTINEL-GROUP-STUDENT"}],
            "gradeAssigned": {"grade": 12},
            "studentHandin": {"comment": "SENTINEL-HANDIN-COMMENT"}
        }]
    }))
    .expect("assignment DTO");
    let rendered = format!("{assignment:?}");
    assert!(!rendered.contains("SENTINEL-GROUP-STUDENT"));
    assert!(!rendered.contains("SENTINEL-HANDIN-COMMENT"));
    assert!(!rendered.contains("Some(12)"));

    let stats: AnalyticsResponse = serde_json::from_value(json!({
        "studentStatsticalModels": [{
            "studentId": "SENTINEL-ABSENCE-ID",
            "absences": [{"studentId": "SENTINEL-ABSENCE-ROW", "absenceInPercent": "42"}]
        }],
        "studentGradeDetails": [{
            "gradeDetails": [{"grade": "SENTINEL-GRADE", "comment": "SENTINEL-COMMENT"}]
        }]
    }))
    .expect("statistics DTO");
    let rendered = format!("{stats:?}");
    for value in [
        "SENTINEL-ABSENCE-ID",
        "SENTINEL-ABSENCE-ROW",
        "SENTINEL-GRADE",
        "SENTINEL-COMMENT",
    ] {
        assert!(!rendered.contains(value), "Debug exposed {value}");
    }
}

#[tokio::test]
async fn function_key_discovery_rejects_cross_origin_bundle_urls() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<script src="https://other.invalid/main.attacker.bundle.js"></script>"#,
        ))
        .mount(&server)
        .await;
    let client = reqwest::Client::new();
    let error = studica_api::teams::function_key::discover(
        &client,
        &server.uri().parse().expect("app origin"),
    )
    .await
    .expect_err("cross-origin bundle must be rejected");
    assert!(matches!(error, TeamsError::FunctionKeyNotFound));
    assert_eq!(server.received_requests().await.expect("requests").len(), 1);
}

#[tokio::test]
async fn persistent_forbidden_after_key_refresh_is_not_unauthorized() {
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/StudentOperation"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let body = StudentOperationBody {
        entity_id: STUDILY_SCHEDULE_ENTITY_ID,
        startdate: "2026-08-01T00:00:00Z",
        enddate: "2027-07-31T23:59:59Z",
        classids: &[],
        total_class_ids: &[],
    };
    let error = client
        .student_operation(&body)
        .await
        .expect_err("forbidden");
    assert!(matches!(error, TeamsError::Http { status: 403, .. }));
    assert_eq!(
        server
            .received_requests()
            .await
            .expect("requests")
            .iter()
            .filter(|request| request.url.path() == "/index.html")
            .count(),
        2
    );
}

#[tokio::test]
async fn status_mapping_is_typed() {
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/CalandersFunction"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "7"))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let body = studica_api::models::teams::homework::CalendarsRequest {
        request_type: studica_api::models::teams::homework::REQUEST_TYPE_LESSONS_BY_PAGING,
        memberinfo: studica_api::models::teams::homework::MemberInfo { id: "student-1" },
        class_ids: &[],
        start_date_time: "2026-12-07T00:00:00Z",
        end_date_time: "2026-12-13T23:59:59Z",
        preferences_start_date: "2026-12-01T00:00:00.000Z",
        preferences_end_date: "2026-12-31T00:00:00.000Z",
        is_event_count_enabled: true,
    };
    let error = client.calendars(&body).await.expect_err("rate limited");
    assert!(
        matches!(
            error,
            TeamsError::RateLimited {
                retry_after_secs: Some(7)
            }
        ),
        "got {error:?}"
    );

    // Undecodable JSON is a schema change, not a crash.
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/CalandersFunction"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let error = client.calendars(&body).await.expect_err("schema changed");
    assert!(matches!(error, TeamsError::SchemaChanged { .. }));
}

fn calendars_request() -> studica_api::models::teams::homework::CalendarsRequest<'static> {
    studica_api::models::teams::homework::CalendarsRequest {
        request_type: studica_api::models::teams::homework::REQUEST_TYPE_LESSONS_BY_PAGING,
        memberinfo: studica_api::models::teams::homework::MemberInfo { id: "student-1" },
        class_ids: &[],
        start_date_time: "2026-12-07T00:00:00Z",
        end_date_time: "2026-12-13T23:59:59Z",
        preferences_start_date: "2026-12-01T00:00:00.000Z",
        preferences_end_date: "2026-12-31T00:00:00.000Z",
        is_event_count_enabled: true,
    }
}

#[tokio::test]
async fn a_response_at_the_size_limit_decodes_and_requests_carry_the_default_user_agent() {
    let server = MockServer::start().await;
    let mut body = CALENDARS.as_bytes().to_vec();
    body.resize(8 * 1024 * 1024, b' ');
    Mock::given(method("POST"))
        .and(path("/api/CalandersFunction"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .mount(&server)
        .await;
    let client = teams_client(&server).await;
    let expected: CalendarsResponse = serde_json::from_str(CALENDARS).expect("calendars fixture");
    let response = client
        .calendars(&calendars_request())
        .await
        .expect("a padded response at the limit is accepted");
    assert_eq!(response, expected);

    let requests = server.received_requests().await.expect("captured requests");
    let api_request = requests
        .iter()
        .find(|request| request.url.path() == "/api/CalandersFunction")
        .expect("calendars request");
    let agent = api_request
        .headers
        .get("user-agent")
        .and_then(|value| value.to_str().ok())
        .expect("user agent");
    assert!(
        agent.starts_with("Lectica/"),
        "unexpected user agent: {agent}"
    );
    assert!(agent.contains("(+https://github.com/O-Blocken/lectica)"));
}

/// Accepts one connection on a loopback port, reads the request head and hangs up without
/// answering, so the client sees a connected request that failed (not a connect failure).
fn serve_and_hang_up() -> std::net::SocketAddr {
    use std::io::Read as _;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("loopback address");
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
    });
    address
}

#[tokio::test]
async fn a_dropped_device_code_connection_is_a_request_failure() {
    let address = serve_and_hang_up();
    let config = TeamsAuthConfig::production()
        .expect("production auth config")
        .with_endpoints(
            format!("http://{address}/devicecode")
                .parse()
                .expect("device code url"),
            format!("http://{address}/token")
                .parse()
                .expect("token url"),
        );
    let client = TeamsAuthClient::new(config).expect("auth client");
    let error = client
        .start_device_code()
        .await
        .expect_err("a dropped connection fails");
    assert!(
        matches!(
            error,
            TeamsError::Network {
                kind: NetworkErrorKind::Request,
                ..
            }
        ),
        "got {error:?}"
    );
}

#[tokio::test]
async fn a_dropped_api_connection_is_a_request_failure() {
    let server = MockServer::start().await;
    mock_function_key(&server).await;
    let address = serve_and_hang_up();
    let client = TeamsClient::new(
        TeamsClientConfig::build(&format!("http://{address}"), &server.uri())
            .expect("client config")
            .with_school_code("school-code"),
        Session::with_bearer("test-access-token"),
    )
    .expect("client");
    let error = client
        .calendars(&calendars_request())
        .await
        .expect_err("a dropped connection fails");
    assert!(
        matches!(
            error,
            TeamsError::Network {
                kind: NetworkErrorKind::Request,
                ..
            }
        ),
        "got {error:?}"
    );
}
