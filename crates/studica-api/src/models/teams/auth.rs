//! Entra ID wire constants and DTOs for the Microsoft Teams public-client device-code flow.
//!
//! Form field names and JSON field names of the `devicecode` and `token` endpoints live here.
//! OAuth error strings are classified without retaining their descriptions, which can quote
//! account identifiers.

use std::fmt;

use serde::Deserialize;

use crate::models::null_default;

/// Device-code request endpoint (tenant `organizations`: work/school accounts only).
pub const DEVICE_CODE_ENDPOINT: &str =
    "https://login.microsoftonline.com/organizations/oauth2/v2.0/devicecode";
/// Token endpoint used for both the device-code grant and refresh-token grant.
pub const TOKEN_ENDPOINT: &str =
    "https://login.microsoftonline.com/organizations/oauth2/v2.0/token";
/// Public client id of the Microsoft Teams Studica app.
pub const TEAMS_CLIENT_ID: &str = "1fec8e78-bce4-4aaf-ab1b-5451cc387264";
/// Scope of the Studica Teams API plus the offline-access scope needed for a refresh token.
pub const TEAMS_API_SCOPE: &str = "api://studicamsteamapp.azurewebsites.net/911c4b6d-0efa-4097-aedc-2ad4d34a20f0/.default openid profile offline_access";

// Form field names.
pub const CLIENT_ID_FIELD: &str = "client_id";
pub const SCOPE_FIELD: &str = "scope";
pub const GRANT_TYPE_FIELD: &str = "grant_type";
pub const DEVICE_CODE_FIELD: &str = "device_code";
pub const REFRESH_TOKEN_FIELD: &str = "refresh_token";

// Grant types.
pub const GRANT_DEVICE_CODE: &str = "urn:ietf:params:oauth:grant-type:device_code";
pub const GRANT_REFRESH_TOKEN: &str = "refresh_token";

// OAuth error codes observed on the token endpoint.
pub const ERROR_AUTHORIZATION_PENDING: &str = "authorization_pending";
pub const ERROR_SLOW_DOWN: &str = "slow_down";
pub const ERROR_EXPIRED_TOKEN: &str = "expired_token";
pub const ERROR_ACCESS_DENIED: &str = "access_denied";
pub const ERROR_AUTHORIZATION_DECLINED: &str = "authorization_declined";
pub const ERROR_INVALID_GRANT: &str = "invalid_grant";

/// Bounded cap for token-endpoint response bodies (they are tiny in practice).
pub const DEVICE_TOKEN_RESPONSE_LIMIT: usize = 256 * 1024;

/// Successful `devicecode` response. `device_code` is a secret poll credential.
#[derive(Clone, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    #[serde(default, deserialize_with = "null_default")]
    pub interval: u64,
    #[serde(default)]
    pub message: Option<String>,
}

impl fmt::Debug for DeviceCodeResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceCodeResponse")
            .field("device_code", &"<redacted>")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// Successful `token` response (device-code or refresh grant).
#[derive(Clone, Deserialize)]
pub struct DeviceTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub expires_in: u64,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

impl fmt::Debug for DeviceTokenResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceTokenResponse")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("expires_in", &self.expires_in)
            .finish_non_exhaustive()
    }
}

/// OAuth error body of the token endpoints. `error_description` is deliberately not kept past
/// classification: it can quote account identifiers and AADSTS text.
#[derive(Debug, Deserialize)]
pub(crate) struct DeviceTokenErrorResponse {
    #[serde(default, deserialize_with = "null_default")]
    pub error: String,
    #[serde(default)]
    pub error_description: Option<String>,
    #[serde(default, rename = "error_codes", deserialize_with = "null_default")]
    pub error_codes: Vec<i64>,
}

impl DeviceTokenErrorResponse {
    /// The `AADSTS` codes this error carries, from both `error_codes` and the description text.
    /// Only numeric codes are extracted; the description itself is dropped.
    pub(crate) fn aad_codes(&self) -> Vec<i64> {
        let mut codes = self.error_codes.clone();
        if let Some(description) = &self.error_description {
            let bytes = description.as_bytes();
            let mut index = 0;
            while let Some(found) = find_subslice(&bytes[index..], b"AADSTS") {
                let start = index + found + b"AADSTS".len();
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start
                    && let Ok(code) = description[start..end].parse::<i64>()
                {
                    codes.push(code);
                }
                index = end.max(start + 1);
            }
        }
        codes.sort_unstable();
        codes.dedup();
        codes
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_tokens_or_device_codes() {
        let response = DeviceTokenResponse {
            access_token: "SENTINEL-ACCESS".to_owned(),
            refresh_token: Some("SENTINEL-REFRESH".to_owned()),
            expires_in: 3600,
            token_type: Some("Bearer".to_owned()),
            scope: None,
        };
        let rendered = format!("{response:?}");
        assert!(rendered.contains("redacted"));
        assert!(!rendered.contains("SENTINEL-ACCESS"));
        assert!(!rendered.contains("SENTINEL-REFRESH"));

        let code = DeviceCodeResponse {
            device_code: "SENTINEL-DEVICE".to_owned(),
            user_code: "ABC123".to_owned(),
            verification_uri: "https://example.invalid/device".to_owned(),
            expires_in: 900,
            interval: 5,
            message: None,
        };
        let rendered = format!("{code:?}");
        assert!(!rendered.contains("SENTINEL-DEVICE"));
        assert!(rendered.contains("ABC123"));
    }

    #[test]
    fn aad_codes_are_extracted_from_description_without_keeping_it() {
        let error = DeviceTokenErrorResponse {
            error: "invalid_request".to_owned(),
            error_description: Some(
                "AADSTS53003: Blocked by Conditional Access. user@example.invalid".to_owned(),
            ),
            error_codes: vec![70000],
        };
        let codes = error.aad_codes();
        assert!(codes.contains(&53003));
        assert!(codes.contains(&70000));
    }

    #[test]
    fn aad_codes_finds_every_code_anywhere_in_the_description() {
        let error = DeviceTokenErrorResponse {
            error: "invalid_grant".to_owned(),
            error_description: Some("Sign-in failed: AADSTS50076 and then AADSTS53003".to_owned()),
            error_codes: vec![],
        };
        assert_eq!(error.aad_codes(), vec![50076, 53003]);
    }
}
