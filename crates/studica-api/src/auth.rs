//! KMD OAuth2 authorization-code + PKCE authentication for Studica's MitID route.
//!
//! The browser/MitID hop chain ends with `code` and `state` at the Studica redirect URI. This
//! module creates the matching authorize URL, exchanges that code, and refreshes the resulting
//! tokens. It deliberately does not follow redirects or retain provider response text.

use std::fmt;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::redirect::Policy;
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;
use zeroize::Zeroize;

use crate::client::read_bounded_body;
use crate::models::auth::{
    AUTHORIZE_ENDPOINT, AuthorizationCodeForm, AuthorizeParameters, OAuthErrorResponse,
    RefreshForm, TOKEN_ENDPOINT, TokenResponse, build_authorize_url,
};
use crate::{ApiError, Session};

pub use crate::models::auth::{STUDICA_CLIENT_ID, STUDICA_SCOPE};

/// Errors from the KMD authorize/token client. Provider error descriptions are never retained.
#[derive(Debug, Error)]
pub enum AuthError {
    #[error("refresh token expired or revoked; run MitID login again")]
    RefreshTokenExpired,
    #[error("authorization code was rejected; restart the MitID login flow")]
    AuthorizationCodeRejected,
    #[error("PKCE verifier must be 43-128 URL-safe characters")]
    InvalidVerifier,
    #[error("identity provider returned HTTP {status}")]
    Http { status: u16 },
    #[error("identity provider response no longer matches the expected schema")]
    SchemaChanged,
    #[error("identity provider response exceeded the 8 MiB limit")]
    ResponseTooLarge,
    #[error("network failure during Studica authentication")]
    Network,
    #[error("could not build the Studica authentication client")]
    Build,
}

/// Configuration for Studica's public OAuth client on the MitID route.
#[derive(Clone)]
pub struct OAuthConfig {
    client_id: String,
    redirect_uri: Url,
    authorize_url: String,
    token_url: String,
}

impl OAuthConfig {
    pub fn studica(redirect_uri: Url) -> Self {
        Self {
            client_id: STUDICA_CLIENT_ID.to_owned(),
            redirect_uri,
            authorize_url: AUTHORIZE_ENDPOINT.to_owned(),
            token_url: TOKEN_ENDPOINT.to_owned(),
        }
    }

    /// Overrides token endpoints, primarily for loopback tests and compatible deployments.
    pub fn with_endpoints(mut self, authorize_url: Url, token_url: Url) -> Self {
        self.authorize_url = authorize_url.into();
        self.token_url = token_url.into();
        self
    }
}

/// A secret PKCE verifier. Its S256 challenge is safe to put in the authorize URL.
pub struct PkceVerifier(String);

impl PkceVerifier {
    pub fn generate() -> Self {
        let mut bytes = [0_u8; 48];
        rand::fill(&mut bytes);
        Self(URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn new(value: impl Into<String>) -> Result<Self, AuthError> {
        let value = value.into();
        let valid_length = (43..=128).contains(&value.len());
        let valid_characters = value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'));
        if !valid_length || !valid_characters {
            return Err(AuthError::InvalidVerifier);
        }
        Ok(Self(value))
    }

    pub fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.0.as_bytes()))
    }

    /// Secret verifier value for the token form. Never log it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PkceVerifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PkceVerifier(<redacted>)")
    }
}

impl Drop for PkceVerifier {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// An authorize URL plus the state and nonce the caller must retain for callback validation.
pub struct AuthorizeRequest {
    url: Url,
    state: String,
    nonce: String,
}

impl AuthorizeRequest {
    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    /// OIDC nonce sent on the authorize request. Lectica does not parse or rely on the
    /// returned ID token: API claims establish identity, while PKCE and state protect this
    /// code exchange. If an ID token is ever consumed, its `nonce`, `iss`, `aud` and `exp`
    /// claims must be validated first; this accessor alone does not perform that validation.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }
}

impl fmt::Debug for AuthorizeRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthorizeRequest")
            .field("url", &"<redacted>")
            .field("state", &"<redacted>")
            .field("nonce", &"<redacted>")
            .finish()
    }
}

impl Drop for AuthorizeRequest {
    fn drop(&mut self) {
        self.state.zeroize();
        self.nonce.zeroize();
    }
}

/// Access and refresh tokens with relative expiry instants. No `Display` implementation exists.
pub struct TokenSet {
    access_token: String,
    expires_at: Instant,
    refresh_token: Option<String>,
    refresh_token_expires_at: Option<Instant>,
}

impl TokenSet {
    pub fn access_token(&self) -> &str {
        &self.access_token
    }

    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }

    pub fn refresh_token(&self) -> Option<&str> {
        self.refresh_token.as_deref()
    }

    pub fn refresh_token_expires_at(&self) -> Option<Instant> {
        self.refresh_token_expires_at
    }

    /// Creates the bearer session used by [`StudicaClient`](crate::StudicaClient).
    pub fn session(&self) -> Session {
        Session::with_bearer(self.access_token.clone())
    }

    fn from_response(
        response: TokenResponse,
        fallback_refresh: Option<&str>,
    ) -> Result<Self, AuthError> {
        if response.access_token.is_empty() {
            return Err(AuthError::SchemaChanged);
        }
        let now = Instant::now();
        let expires_at = expiry_from(now, response.expires_in);
        let refresh_token = response
            .refresh_token
            .filter(|token| !token.is_empty())
            .or_else(|| fallback_refresh.map(str::to_owned));
        let refresh_token_expires_at = response
            .refresh_token_expires_in
            .and_then(|seconds| seconds.seconds())
            .map(|seconds| expiry_from(now, seconds));
        Ok(Self {
            access_token: response.access_token,
            expires_at,
            refresh_token,
            refresh_token_expires_at,
        })
    }
}

fn expiry_from(now: Instant, seconds: u64) -> Instant {
    // An unrepresentable far-future lifetime is treated as already expired, never as a panic.
    now.checked_add(Duration::from_secs(seconds)).unwrap_or(now)
}

impl fmt::Debug for TokenSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenSet")
            .field("access_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("refresh_token_expires_at", &self.refresh_token_expires_at)
            .finish()
    }
}

impl Drop for TokenSet {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(refresh_token) = self.refresh_token.as_mut() {
            refresh_token.zeroize();
        }
    }
}

/// HTTP client for KMD's authorize and token endpoints.
pub struct OAuthClient {
    http: reqwest::Client,
    config: OAuthConfig,
    authorize_url: Url,
    token_url: Url,
}

impl OAuthClient {
    pub fn new(config: OAuthConfig) -> Result<Self, AuthError> {
        let authorize_url = Url::parse(&config.authorize_url).map_err(|_| AuthError::Build)?;
        let token_url = Url::parse(&config.token_url).map_err(|_| AuthError::Build)?;
        let http = reqwest::Client::builder()
            .user_agent(format!("Lectica/{}", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(Policy::none())
            .build()
            .map_err(|_| AuthError::Build)?;
        Ok(Self {
            http,
            config,
            authorize_url,
            token_url,
        })
    }

    pub fn authorize_request(&self, verifier: &PkceVerifier) -> AuthorizeRequest {
        let state = random_urlsafe();
        let nonce = random_urlsafe();
        let url = build_authorize_url(
            &self.authorize_url,
            AuthorizeParameters {
                nonce: &nonce,
                redirect_uri: self.config.redirect_uri.as_str(),
                code_challenge: &verifier.challenge(),
                state: &state,
                client_id: &self.config.client_id,
            },
        );
        AuthorizeRequest { url, state, nonce }
    }

    pub async fn exchange_code(
        &self,
        code: &str,
        verifier: &PkceVerifier,
    ) -> Result<TokenSet, AuthError> {
        let form = AuthorizationCodeForm {
            client_id: &self.config.client_id,
            code,
            code_verifier: verifier.as_str(),
            grant_type: "authorization_code",
            redirect_uri: self.config.redirect_uri.as_str(),
        };
        let (status, body) = self.post_form(&form).await?;
        if !status.is_success() {
            return Err(token_http_error(
                status.as_u16(),
                &body,
                Grant::AuthorizationCode,
            ));
        }
        let response = serde_json::from_slice(&body).map_err(|_| AuthError::SchemaChanged)?;
        TokenSet::from_response(response, None)
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenSet, AuthError> {
        let form = RefreshForm {
            client_id: &self.config.client_id,
            refresh_token,
            grant_type: "refresh_token",
        };
        let (status, body) = self.post_form(&form).await?;
        if !status.is_success() {
            return Err(token_http_error(status.as_u16(), &body, Grant::Refresh));
        }
        let response = serde_json::from_slice(&body).map_err(|_| AuthError::SchemaChanged)?;
        TokenSet::from_response(response, Some(refresh_token))
    }

    async fn post_form<Form: Serialize>(
        &self,
        form: &Form,
    ) -> Result<(reqwest::StatusCode, Vec<u8>), AuthError> {
        let response = self
            .http
            .post(self.token_url.clone())
            .form(form)
            .send()
            .await
            .map_err(|_| AuthError::Network)?;
        let status = response.status();
        let body = read_bounded_body(response, "(OAuth token)", 8 * 1024 * 1024)
            .await
            .map_err(|error| match error {
                ApiError::ResponseTooLarge { .. } => AuthError::ResponseTooLarge,
                _ => AuthError::Network,
            })?;
        Ok((status, body))
    }
}

#[derive(Clone, Copy)]
enum Grant {
    AuthorizationCode,
    Refresh,
}

fn token_http_error(status: u16, body: &[u8], grant: Grant) -> AuthError {
    let error = serde_json::from_slice::<OAuthErrorResponse>(body).unwrap_or_default();
    if error.error == "invalid_grant" {
        return match grant {
            Grant::AuthorizationCode => AuthError::AuthorizationCodeRejected,
            Grant::Refresh => AuthError::RefreshTokenExpired,
        };
    }
    AuthError::Http { status }
}

fn random_urlsafe() -> String {
    let mut bytes = [0_u8; 32];
    rand::fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}
