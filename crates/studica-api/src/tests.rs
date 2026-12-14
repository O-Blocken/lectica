//! Offline tests for the request plumbing, run against a local `wiremock` server.
//!
//! No test touches the network or a real Studica endpoint; every URL is the mock's loopback
//! address. Secrets are asserted absent from `Debug`/`Display` output wherever errors or
//! sessions can appear.

use std::time::{Duration, SystemTime};

use url::Url;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::models::test_double::{self, TestDouble};
use crate::{ApiError, ClientConfig, NetworkErrorKind, Session, StudicaClient};

fn config(server: &MockServer) -> ClientConfig {
    let mut config = ClientConfig::new(Url::parse(&server.uri()).expect("mock uri is a URL"));
    config.user_agent = "Lectica/test".to_string();
    config
}

async fn client(server: &MockServer, session: Session) -> StudicaClient {
    StudicaClient::new(config(server), session).expect("client builds")
}

fn json_body() -> serde_json::Value {
    serde_json::json!({
        "id": 42,
        "label": "Fysik",
        "tags": ["a", "b"],
        "fieldFromTheFuture": {"nested": [1, 2]},
    })
}

#[tokio::test]
async fn success_decodes_typed_response() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/42"))
        .and(query_param("verbose", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_body()))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let decoded: TestDouble = client
        .send_json(&test_double::endpoint(42))
        .await
        .expect("decode succeeds");
    assert_eq!(decoded.id, 42);
    assert_eq!(decoded.label, "Fysik");
    assert_eq!(decoded.tags, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(decoded.note, None);
}

#[tokio::test]
async fn unknown_and_missing_fields_are_tolerated() {
    let server = MockServer::start().await;
    // Unknown field present, every optional field missing.
    Mock::given(method("GET"))
        .and(path("/test-double/7"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"id": 7, "somethingKmdAdded": "x"})),
        )
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let decoded: TestDouble = client
        .send_json(&test_double::endpoint_no_query(7))
        .await
        .expect("defaults fill the gaps");
    assert_eq!(decoded.id, 7);
    assert_eq!(decoded.label, "");
    assert!(decoded.tags.is_empty());
    assert_eq!(decoded.note, None);
}

#[tokio::test]
async fn unauthorized_and_forbidden_map_to_unauthorized() {
    let server = MockServer::start().await;
    for (id, status) in [(1_u64, 401), (2, 403)] {
        Mock::given(method("GET"))
            .and(path(format!("/test-double/{id}")))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
    }
    let client = client(&server, Session::new()).await;
    for id in [1, 2] {
        let err = client
            .send_json::<_, TestDouble>(&test_double::endpoint_no_query(id))
            .await
            .expect_err("401/403 fail");
        assert!(matches!(err, ApiError::Unauthorized), "unexpected: {err:?}");
    }
}

#[tokio::test]
async fn rate_limited_with_retry_after_seconds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/3"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "7"))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(3))
        .await
        .expect_err("429 fails");
    match err {
        ApiError::RateLimited {
            retry_after_secs: Some(7),
        } => {}
        other => panic!("unexpected error: {other:?}"),
    }
}

#[tokio::test]
async fn rate_limited_with_retry_after_http_date() {
    let server = MockServer::start().await;
    let when = SystemTime::now() + Duration::from_secs(30);
    Mock::given(method("GET"))
        .and(path("/test-double/4"))
        .respond_with(
            ResponseTemplate::new(429).insert_header("retry-after", httpdate::fmt_http_date(when)),
        )
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(4))
        .await
        .expect_err("429 fails");
    match err {
        ApiError::RateLimited {
            retry_after_secs: Some(secs),
        } => {
            assert!((25..=30).contains(&secs), "unexpected delay: {secs}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[tokio::test]
async fn rate_limited_with_past_http_date_is_zero() {
    let server = MockServer::start().await;
    let when = SystemTime::now() - Duration::from_secs(120);
    Mock::given(method("GET"))
        .and(path("/test-double/5"))
        .respond_with(
            ResponseTemplate::new(429).insert_header("retry-after", httpdate::fmt_http_date(when)),
        )
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(5))
        .await
        .expect_err("429 fails");
    assert!(matches!(
        err,
        ApiError::RateLimited {
            retry_after_secs: Some(0)
        }
    ));
}

#[tokio::test]
async fn rate_limited_without_or_with_unparseable_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/6"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/test-double/7"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "soon"))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    for id in [6, 7] {
        let err = client
            .send_json::<_, TestDouble>(&test_double::endpoint_no_query(id))
            .await
            .expect_err("429 fails");
        assert!(
            matches!(
                err,
                ApiError::RateLimited {
                    retry_after_secs: None
                }
            ),
            "unexpected: {err:?}"
        );
    }
}

#[tokio::test]
async fn server_error_maps_to_http() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/8"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(8))
        .await
        .expect_err("500 fails");
    match err {
        ApiError::Http { endpoint, status } => {
            assert_eq!(endpoint, "test-double/{id}");
            assert_eq!(status, 500);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[tokio::test]
async fn html_login_page_maps_to_unauthorized() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/9"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            "<!DOCTYPE html><html><body>Log ind med MitID</body></html>",
            "text/html",
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/test-double/10"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            "  \n<html lang=\"da\"><body>login</body></html>",
            "text/html",
        ))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    for id in [9, 10] {
        let err = client
            .send_json::<_, TestDouble>(&test_double::endpoint_no_query(id))
            .await
            .expect_err("HTML body fails");
        assert!(matches!(err, ApiError::Unauthorized), "unexpected: {err:?}");
    }
}

#[tokio::test]
async fn html_content_type_with_json_body_is_not_a_login_page() {
    // Detection is conservative: only a body that starts like an HTML document is treated as a
    // login page, even when the content type claims HTML.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/11"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            "{\"id\": 11, \"label\": \"<html in a string>\"}",
            "text/html",
        ))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let decoded: TestDouble = client
        .send_json(&test_double::endpoint_no_query(11))
        .await
        .expect("JSON body decodes even under a text/html content type");
    assert_eq!(decoded.id, 11);
}

#[tokio::test]
async fn malformed_json_maps_to_schema_changed() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/12"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("{not json", "application/json"))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(12))
        .await
        .expect_err("malformed JSON fails");
    match &err {
        ApiError::SchemaChanged { endpoint, source } => {
            assert_eq!(*endpoint, "test-double/{id}");
            assert_eq!(source.class(), "syntax");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    // The redacted error must not quote the body (here `{not json`).
    assert!(!err.to_string().contains("{not json"));
}

#[tokio::test]
async fn schema_drift_error_redacts_the_offending_value() {
    let server = MockServer::start().await;
    // `id` is typed `u64`; serde would normally quote the string in its error message.
    Mock::given(method("GET"))
        .and(path("/test-double/13"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"id": "SENTINEL-SECRET-VALUE"})),
        )
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(13))
        .await
        .expect_err("type mismatch fails");
    match &err {
        ApiError::SchemaChanged { source, .. } => assert_eq!(source.class(), "data"),
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(!err.to_string().contains("SENTINEL-SECRET-VALUE"));
    assert!(!format!("{err:?}").contains("SENTINEL-SECRET-VALUE"));
    // The position is kept so schema drift stays debuggable.
    assert!(err.to_string().contains("at line 1"));
}

#[tokio::test]
async fn redirect_with_location_maps_to_unauthorized() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/14"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "https://app.studica.dk/login"),
        )
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(14))
        .await
        .expect_err("auth bounce fails");
    assert!(matches!(err, ApiError::Unauthorized), "unexpected: {err:?}");
}

#[tokio::test]
async fn redirect_without_location_maps_to_http() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/15"))
        .respond_with(ResponseTemplate::new(302))
        .mount(&server)
        .await;

    let client = client(&server, Session::new()).await;
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(15))
        .await
        .expect_err("bare 302 fails");
    assert!(
        matches!(err, ApiError::Http { status: 302, .. }),
        "unexpected: {err:?}"
    );
}

#[tokio::test]
async fn session_credentials_are_sent() {
    let server = MockServer::start().await;
    // The mock only matches when BOTH the bearer header and the cookie header arrive exactly
    // as set, so a passing test proves they were sent.
    Mock::given(method("GET"))
        .and(path("/test-double/16"))
        .and(header("authorization", "Bearer SENTINEL-BEARER"))
        .and(header("cookie", "session=SENTINEL-COOKIE; theme=dark"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_body()))
        .mount(&server)
        .await;

    let mut session = Session::with_bearer("SENTINEL-BEARER");
    session.insert_cookie("theme", "dark");
    session.insert_cookie("session", "SENTINEL-COOKIE");

    let client = client(&server, session).await;
    client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(16))
        .await
        .expect("credentials were sent");
}

#[tokio::test]
async fn set_session_swaps_credentials() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/17"))
        .and(header("cookie", "session=OLD"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_body()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/test-double/17"))
        .and(header("cookie", "session=NEW"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": 17, "label": "new"})),
        )
        .mount(&server)
        .await;

    let mut old = Session::new();
    old.insert_cookie("session", "OLD");
    let mut new = Session::new();
    new.insert_cookie("session", "NEW");

    let client = client(&server, old).await;
    assert_eq!(client.session().cookie("session"), Some("OLD"));
    let first: TestDouble = client
        .send_json(&test_double::endpoint_no_query(17))
        .await
        .expect("old session accepted");
    assert_eq!(first.label, "Fysik");

    client.set_session(new);
    assert_eq!(client.session().cookie("session"), Some("NEW"));
    let second: TestDouble = client
        .send_json(&test_double::endpoint_no_query(17))
        .await
        .expect("new session accepted");
    assert_eq!(second.label, "new");
}

#[tokio::test]
async fn errors_and_debug_never_contain_secrets() {
    // A secret in the base URL path, in the query, and in the session must not surface in any
    // error text or debug rendering.
    let mut config =
        ClientConfig::new(Url::parse("http://127.0.0.1:9/SENTINEL-BASE/").expect("url"));
    config.user_agent = "Lectica/test".to_string();
    config = config.with_timeouts(Duration::from_secs(2), Duration::from_secs(2));
    let mut session = Session::new();
    session.insert_cookie("session", "SENTINEL-COOKIE");
    let client = StudicaClient::new(config, session).expect("client builds");

    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint(18))
        .await
        .expect_err("connection to a closed port fails");
    let rendered = format!("{err} / {err:?}");
    assert!(
        matches!(err, ApiError::Network { .. }),
        "unexpected: {err:?}"
    );
    assert!(!rendered.contains("SENTINEL-BASE"), "leaked: {rendered}");
    assert!(!rendered.contains("SENTINEL-COOKIE"), "leaked: {rendered}");
    // The endpoint template stays available for debugging.
    assert!(rendered.contains("test-double/{id}"));

    // The client's Debug output holds the session, whose Debug is redacted.
    let client_debug = format!("{client:?}");
    assert!(
        !client_debug.contains("SENTINEL-COOKIE"),
        "leaked: {client_debug}"
    );
}

#[tokio::test]
async fn network_error_classifies_connect_failures() {
    let mut config = ClientConfig::new(Url::parse("http://127.0.0.1:9/").expect("url"));
    config.user_agent = "Lectica/test".to_string();
    config = config.with_timeouts(Duration::from_secs(2), Duration::from_secs(2));
    let client = StudicaClient::new(config, Session::new()).expect("client builds");
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(19))
        .await
        .expect_err("connection to a closed port fails");
    match err {
        ApiError::Network { endpoint, kind } => {
            assert_eq!(endpoint, "test-double/{id}");
            assert!(matches!(
                kind,
                NetworkErrorKind::Connect
                    | NetworkErrorKind::Dns
                    | NetworkErrorKind::Timeout
                    | NetworkErrorKind::Request
            ));
        }
        other => panic!("unexpected error: {other:?}"),
    }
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
async fn network_error_classifies_a_dropped_connection_as_a_request_failure() {
    let address = serve_and_hang_up();
    let mut config = ClientConfig::new(Url::parse(&format!("http://{address}/")).expect("url"));
    config = config.with_timeouts(Duration::from_secs(5), Duration::from_secs(5));
    let client = StudicaClient::new(config, Session::new()).expect("client builds");
    let err = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(21))
        .await
        .expect_err("a dropped connection fails");
    assert!(
        matches!(
            err,
            ApiError::Network {
                endpoint: "test-double/{id}",
                kind: NetworkErrorKind::Request
            }
        ),
        "unexpected error: {err:?}"
    );
}

#[tokio::test]
async fn oversized_json_is_rejected_before_decoding() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/test-double/20"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(vec![b' '; 8 * 1024 * 1024 + 1], "application/json"),
        )
        .mount(&server)
        .await;
    let client = client(&server, Session::new()).await;
    let error = client
        .send_json::<_, TestDouble>(&test_double::endpoint_no_query(20))
        .await
        .expect_err("oversized response fails");
    assert!(matches!(
        error,
        ApiError::ResponseTooLarge {
            endpoint: "test-double/{id}",
            limit: 8_388_608
        }
    ));
}
