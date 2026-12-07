//! Wire constants and DTOs for KMD's OAuth2 authorization-code + PKCE flow.

use serde::{Deserialize, Serialize};
use url::Url;

pub const AUTHORIZE_ENDPOINT: &str = "https://identity.kmd.dk/adfs/oauth2/authorize/";
pub const TOKEN_ENDPOINT: &str = "https://identity.kmd.dk/adfs/oauth2/token/";
pub const STUDICA_CLIENT_ID: &str = "ed38c47c-562e-4887-bd79-945ba90b22d5";
pub const STUDICA_SCOPE: &str = "openid allatclaims urn:KMD-Studica-api.prod/user_impersonation";
pub const MITID_DOMAIN_HINT: &str = "unilogin-idp-prod";

pub(crate) struct AuthorizeParameters<'a> {
    pub nonce: &'a str,
    pub redirect_uri: &'a str,
    pub code_challenge: &'a str,
    pub state: &'a str,
    pub client_id: &'a str,
}

pub(crate) fn build_authorize_url(base: &Url, parameters: AuthorizeParameters<'_>) -> Url {
    let mut url = base.clone();
    url.query_pairs_mut()
        .append_pair("nonce", parameters.nonce)
        .append_pair("redirect_uri", parameters.redirect_uri)
        .append_pair("scope", STUDICA_SCOPE)
        .append_pair("code_challenge", parameters.code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", parameters.state)
        .append_pair("domain_hint", MITID_DOMAIN_HINT)
        .append_pair("client_id", parameters.client_id)
        .append_pair("response_type", "code");
    url
}

#[derive(Debug, Deserialize)]
pub(crate) struct TokenResponse {
    pub access_token: String,
    pub expires_in: u64,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub refresh_token_expires_in: Option<ExpirySeconds>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum ExpirySeconds {
    Number(u64),
    String(String),
}

impl ExpirySeconds {
    pub fn seconds(&self) -> Option<u64> {
        match self {
            Self::Number(seconds) => Some(*seconds),
            Self::String(seconds) => seconds.parse().ok(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct OAuthErrorResponse {
    #[serde(default)]
    pub error: String,
}

#[derive(Serialize)]
pub(crate) struct AuthorizationCodeForm<'a> {
    pub client_id: &'a str,
    pub code: &'a str,
    pub code_verifier: &'a str,
    pub grant_type: &'static str,
    pub redirect_uri: &'a str,
}

#[derive(Serialize)]
pub(crate) struct RefreshForm<'a> {
    pub client_id: &'a str,
    pub refresh_token: &'a str,
    pub grant_type: &'static str,
}
