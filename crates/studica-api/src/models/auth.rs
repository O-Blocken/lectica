//! Wire constants and DTOs for KMD's OAuth2 authorization-code + PKCE flow.

use serde::{Deserialize, Serialize};
use std::fmt;
use url::Url;

use super::null_default;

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

#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    pub access_token: String,
    pub expires_in: u64,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub refresh_token_expires_in: Option<ExpirySeconds>,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenResponse")
            .field("access_token", &"<redacted>")
            .field("expires_in", &self.expires_in)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("refresh_token_expires_in", &self.refresh_token_expires_in)
            .finish()
    }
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
    #[serde(default, deserialize_with = "null_default")]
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

#[cfg(test)]
mod tests {
    use super::{OAuthErrorResponse, TokenResponse};

    #[test]
    fn token_response_tolerates_missing_null_and_unknown_fields() {
        let missing: TokenResponse =
            serde_json::from_str(r#"{"access_token":"synthetic","expires_in":3600}"#)
                .expect("missing optional fields");
        assert_eq!(missing.access_token, "synthetic");
        assert_eq!(missing.expires_in, 3600);
        assert!(missing.refresh_token.is_none());
        assert!(missing.refresh_token_expires_in.is_none());

        let nulled: TokenResponse = serde_json::from_str(
            r#"{"access_token":"synthetic","expires_in":3600,"refresh_token":null,"refresh_token_expires_in":null}"#,
        )
        .expect("null optional fields");
        assert!(nulled.refresh_token.is_none());
        assert!(nulled.refresh_token_expires_in.is_none());

        let extra: TokenResponse = serde_json::from_str(
            r#"{"access_token":"synthetic","expires_in":3600,"refresh_token":"synthetic-refresh","refresh_token_expires_in":"7200","token_type":"bearer","futureField":{"nested":true}}"#,
        )
        .expect("extra unknown keys");
        assert_eq!(extra.refresh_token.as_deref(), Some("synthetic-refresh"));
        assert_eq!(
            extra
                .refresh_token_expires_in
                .as_ref()
                .and_then(|value| value.seconds()),
            Some(7200)
        );
    }

    #[test]
    fn oauth_error_response_tolerates_missing_null_and_unknown_fields() {
        let missing: OAuthErrorResponse =
            serde_json::from_str(r#"{}"#).expect("missing error field");
        assert!(missing.error.is_empty());

        let nulled: OAuthErrorResponse =
            serde_json::from_str(r#"{"error":null}"#).expect("null error field");
        assert!(nulled.error.is_empty());

        let extra: OAuthErrorResponse = serde_json::from_str(
            r#"{"error":"invalid_grant","error_description":"extra","code":1}"#,
        )
        .expect("extra unknown keys");
        assert_eq!(extra.error, "invalid_grant");
    }

    #[test]
    fn token_response_debug_redacts_access_and_refresh_tokens() {
        let response: TokenResponse = serde_json::from_str(
            r#"{"access_token":"SENTINEL-ACCESS","expires_in":3600,"refresh_token":"SENTINEL-REFRESH"}"#,
        )
        .expect("valid token response");
        let debug = format!("{response:?}");
        assert!(debug.contains("redacted"));
        assert!(!debug.contains("SENTINEL-ACCESS"));
        assert!(!debug.contains("SENTINEL-REFRESH"));
    }
}
