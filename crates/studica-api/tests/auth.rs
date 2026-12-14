#![allow(clippy::expect_used)]

use std::collections::HashMap;
use std::time::Instant;

use studica_api::auth::{
    AuthError, OAuthClient, OAuthConfig, PkceVerifier, STUDICA_CLIENT_ID, STUDICA_SCOPE,
};
use url::Url;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const RFC_VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const RFC_CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

fn config(server: &MockServer) -> OAuthConfig {
    OAuthConfig::studica(Url::parse("https://app.studica.dk/").expect("redirect URL"))
        .with_endpoints(
            Url::parse(&format!("{}/adfs/oauth2/authorize/", server.uri())).expect("authorize URL"),
            Url::parse(&format!("{}/adfs/oauth2/token/", server.uri())).expect("token URL"),
        )
}

fn token_response(access: &str, refresh: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "access_token": access,
        "expires_in": 3600,
        "id_token": "SENTINEL-ID-TOKEN",
        "refresh_token": refresh,
        "refresh_token_expires_in": "7200",
        "resource": "urn:KMD-Studica-api.prod",
        "scope": STUDICA_SCOPE,
        "token_type": "Bearer"
    })
}

#[test]
fn pkce_matches_the_rfc_s256_vector_and_generated_verifiers_are_valid() {
    let verifier = PkceVerifier::new(RFC_VERIFIER).expect("RFC verifier is valid");
    assert_eq!(verifier.challenge(), RFC_CHALLENGE);
    assert!(!format!("{verifier:?}").contains(RFC_VERIFIER));

    let generated = PkceVerifier::generate();
    assert!((43..=128).contains(&generated.as_str().len()));
    assert!(generated.as_str().chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '.' | '_' | '~')
    }));
    assert_ne!(generated.challenge(), generated.as_str());
}

#[test]
fn authorize_request_uses_the_observed_mitid_route_and_pkce_parameters() {
    let config = OAuthConfig::studica(Url::parse("https://app.studica.dk/").expect("URL"));
    let client = OAuthClient::new(config).expect("client builds");
    let verifier = PkceVerifier::new(RFC_VERIFIER).expect("verifier");
    let request = client.authorize_request(&verifier);
    let parameters: HashMap<String, String> = request.url().query_pairs().into_owned().collect();

    assert_eq!(
        request.url().as_str().split('?').next(),
        Some("https://identity.kmd.dk/adfs/oauth2/authorize/")
    );
    assert_eq!(
        parameters.get("client_id").map(String::as_str),
        Some(STUDICA_CLIENT_ID)
    );
    assert_eq!(
        parameters.get("redirect_uri").map(String::as_str),
        Some("https://app.studica.dk/")
    );
    assert_eq!(
        parameters.get("response_type").map(String::as_str),
        Some("code")
    );
    assert_eq!(
        parameters.get("scope").map(String::as_str),
        Some(STUDICA_SCOPE)
    );
    assert_eq!(
        parameters.get("domain_hint").map(String::as_str),
        Some("unilogin-idp-prod")
    );
    assert_eq!(
        parameters.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert_eq!(
        parameters.get("code_challenge").map(String::as_str),
        Some(RFC_CHALLENGE)
    );
    assert_eq!(parameters.get("state"), Some(&request.state().to_owned()));
    assert_eq!(parameters.get("nonce"), Some(&request.nonce().to_owned()));
    assert!(!parameters.contains_key("login_hint"));
    assert!(request.state().len() >= 32);
    assert!(request.nonce().len() >= 32);
    assert_ne!(request.state(), client.authorize_request(&verifier).state());
    let debug = format!("{request:?}");
    assert!(!debug.contains(request.state()));
    assert!(!debug.contains(request.nonce()));
    assert!(!debug.contains(RFC_CHALLENGE));
}

#[tokio::test]
async fn exchange_code_posts_the_pkce_form_and_returns_a_redacted_token_set() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/adfs/oauth2/token/"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains("code=authorization-code"))
        .and(body_string_contains(format!(
            "code_verifier={RFC_VERIFIER}"
        )))
        .and(body_string_contains(format!(
            "client_id={STUDICA_CLIENT_ID}"
        )))
        .and(body_string_contains(
            "redirect_uri=https%3A%2F%2Fapp.studica.dk%2F",
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(token_response("SENTINEL-ACCESS", Some("SENTINEL-REFRESH"))),
        )
        .mount(&server)
        .await;

    let client = OAuthClient::new(config(&server)).expect("client builds");
    let verifier = PkceVerifier::new(RFC_VERIFIER).expect("verifier");
    let before = Instant::now();
    let tokens = client
        .exchange_code("authorization-code", &verifier)
        .await
        .expect("code exchange succeeds");

    assert_eq!(tokens.access_token(), "SENTINEL-ACCESS");
    assert_eq!(tokens.refresh_token(), Some("SENTINEL-REFRESH"));
    assert!(tokens.expires_at().duration_since(before) >= std::time::Duration::from_secs(3599));
    assert!(
        tokens
            .refresh_token_expires_at()
            .expect("refresh expiry")
            .duration_since(before)
            >= std::time::Duration::from_secs(7199)
    );
    assert_eq!(tokens.session().bearer(), Some("SENTINEL-ACCESS"));
    let debug = format!("{tokens:?}");
    assert!(!debug.contains("SENTINEL-ACCESS"));
    assert!(!debug.contains("SENTINEL-REFRESH"));
    assert!(!debug.contains("SENTINEL-ID-TOKEN"));
}

#[tokio::test]
async fn refresh_uses_refresh_grant_and_retains_an_unchanged_refresh_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/adfs/oauth2/token/"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=SENTINEL-OLD-REFRESH"))
        .and(body_string_contains(format!(
            "client_id={STUDICA_CLIENT_ID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "SENTINEL-NEW-ACCESS",
            "expires_in": 3600,
            "token_type": "Bearer"
        })))
        .mount(&server)
        .await;

    let client = OAuthClient::new(config(&server)).expect("client builds");
    let tokens = client
        .refresh("SENTINEL-OLD-REFRESH")
        .await
        .expect("refresh succeeds");
    assert_eq!(tokens.access_token(), "SENTINEL-NEW-ACCESS");
    assert_eq!(tokens.refresh_token(), Some("SENTINEL-OLD-REFRESH"));
    assert_eq!(tokens.refresh_token_expires_at(), None);

    let requests = server.received_requests().await.expect("captured requests");
    let body = String::from_utf8(requests[0].body.clone()).expect("form is UTF-8");
    assert!(!body.contains("code_verifier"));
    assert!(!body.contains("redirect_uri"));
}

#[tokio::test]
async fn invalid_grant_tells_the_app_to_run_mitid_again_without_leaking_the_description() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/adfs/oauth2/token/"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "error": "invalid_grant",
            "error_description": "SENTINEL-PROVIDER-DETAIL"
        })))
        .expect(2)
        .mount(&server)
        .await;

    let client = OAuthClient::new(config(&server)).expect("client builds");
    let error = client
        .refresh("old-refresh")
        .await
        .expect_err("refresh rejected");
    assert!(matches!(error, AuthError::RefreshTokenExpired));
    assert!(!format!("{error} / {error:?}").contains("SENTINEL-PROVIDER-DETAIL"));

    let verifier = PkceVerifier::new(RFC_VERIFIER).expect("verifier");
    let error = client
        .exchange_code("rejected-code", &verifier)
        .await
        .expect_err("code rejected");
    assert!(matches!(error, AuthError::AuthorizationCodeRejected));
    assert!(!format!("{error} / {error:?}").contains("SENTINEL-PROVIDER-DETAIL"));
}

#[tokio::test]
async fn malformed_token_response_is_a_redacted_schema_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/adfs/oauth2/token/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": ["SENTINEL-NOT-A-STRING"],
            "expires_in": 3600
        })))
        .mount(&server)
        .await;
    let client = OAuthClient::new(config(&server)).expect("client builds");
    let error = client
        .refresh("old-refresh")
        .await
        .expect_err("schema drift");
    assert!(matches!(error, AuthError::SchemaChanged));
    assert!(!format!("{error} / {error:?}").contains("SENTINEL-NOT-A-STRING"));
}

#[tokio::test]
async fn oversized_token_response_is_a_typed_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/adfs/oauth2/token/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(vec![b' '; 8 * 1024 * 1024 + 1], "application/json"),
        )
        .mount(&server)
        .await;
    let client = OAuthClient::new(config(&server)).expect("client builds");
    let error = client
        .refresh("old-refresh")
        .await
        .expect_err("oversized response fails");
    assert!(matches!(error, AuthError::ResponseTooLarge));
}

#[tokio::test]
async fn token_response_exactly_at_the_size_limit_is_accepted() {
    let server = MockServer::start().await;
    let mut body = serde_json::to_vec(&token_response("SENTINEL-ACCESS", None)).expect("JSON");
    body.resize(8 * 1024 * 1024, b' ');
    Mock::given(method("POST"))
        .and(path("/adfs/oauth2/token/"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .mount(&server)
        .await;
    let client = OAuthClient::new(config(&server)).expect("client builds");
    let tokens = client
        .refresh("old-refresh")
        .await
        .expect("a padded response at the limit is accepted");
    assert_eq!(tokens.access_token(), "SENTINEL-ACCESS");
}
