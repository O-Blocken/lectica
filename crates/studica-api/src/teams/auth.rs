//! Entra ID device-code sign-in for the Microsoft Teams Studica app, plus refresh.
//!
//! The flow is caller-driven: `start_device_code` yields a [`DeviceCode`] the UI shows
//! (`user_code` + `verification_uri`), then [`TeamsAuthClient::poll`] is called at the returned
//! interval until it yields [`DeviceCodePoll::Completed`] or a typed [`TeamsError`]. Tokens live
//! in [`MicrosoftTokens`] (redacted `Debug`, zeroized on drop) and must only ever be persisted
//! through the OS credential store.

use std::fmt;
use std::time::Duration;

use reqwest::redirect::Policy;
use url::Url;

use crate::error::{DecodeError, NetworkErrorKind};
use crate::models::teams::auth::{
    CLIENT_ID_FIELD, DEVICE_CODE_ENDPOINT, DEVICE_CODE_FIELD, DEVICE_TOKEN_RESPONSE_LIMIT,
    DeviceCodeResponse, DeviceTokenErrorResponse, DeviceTokenResponse, ERROR_ACCESS_DENIED,
    ERROR_AUTHORIZATION_DECLINED, ERROR_AUTHORIZATION_PENDING, ERROR_EXPIRED_TOKEN,
    ERROR_INVALID_GRANT, ERROR_SLOW_DOWN, GRANT_DEVICE_CODE, GRANT_REFRESH_TOKEN, GRANT_TYPE_FIELD,
    REFRESH_TOKEN_FIELD, SCOPE_FIELD, TEAMS_API_SCOPE, TEAMS_CLIENT_ID, TOKEN_ENDPOINT,
};
use crate::session::SecretString;
use crate::teams::error::TeamsError;

/// Extra delay applied on `slow_down`, on top of the requested interval (OAuth 2.0 device flow).
const SLOW_DOWN_EXTRA: Duration = Duration::from_secs(5);
/// Fallback poll interval when the server does not give one.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Endpoints and client identity of the device-code flow.
#[derive(Clone)]
pub struct TeamsAuthConfig {
    pub(crate) device_code_url: Url,
    pub(crate) token_url: Url,
    pub(crate) client_id: String,
    pub(crate) scope: String,
}

impl TeamsAuthConfig {
    /// The Microsoft Teams public client on the `organizations` tenant, as the web app uses it.
    pub fn production() -> Result<Self, TeamsError> {
        Ok(Self {
            device_code_url: Url::parse(DEVICE_CODE_ENDPOINT).map_err(|_| build_error())?,
            token_url: Url::parse(TOKEN_ENDPOINT).map_err(|_| build_error())?,
            client_id: TEAMS_CLIENT_ID.to_owned(),
            scope: TEAMS_API_SCOPE.to_owned(),
        })
    }

    /// Overrides the two Entra endpoints; used by offline tests against a loopback mock.
    pub fn with_endpoints(mut self, device_code_url: Url, token_url: Url) -> Self {
        self.device_code_url = device_code_url;
        self.token_url = token_url;
        self
    }
}

impl fmt::Debug for TeamsAuthConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TeamsAuthConfig")
            .field("device_code_url", &self.device_code_url)
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field("scope", &"<redacted>")
            .finish()
    }
}

fn build_error() -> TeamsError {
    TeamsError::Network {
        endpoint: "(auth client build)",
        kind: NetworkErrorKind::Build,
    }
}

/// A pending device-code challenge. `device_code` is the secret poll credential.
#[derive(Clone)]
pub struct DeviceCode {
    device_code: SecretString,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: Duration,
    pub interval: Duration,
}

impl DeviceCode {
    /// Explicit escape hatch for the token form. Never log this value.
    pub fn device_code(&self) -> &str {
        self.device_code.expose_secret()
    }
}

impl fmt::Debug for DeviceCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeviceCode")
            .field("device_code", &"<redacted>")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish()
    }
}

/// The tokens of a completed sign-in or refresh.
#[derive(Clone)]
pub struct MicrosoftTokens {
    access_token: SecretString,
    refresh_token: Option<SecretString>,
    expires_in: Duration,
}

impl MicrosoftTokens {
    pub(crate) fn new(
        access_token: String,
        refresh_token: Option<String>,
        expires_in: Duration,
    ) -> Self {
        Self {
            access_token: SecretString::new(access_token),
            refresh_token: refresh_token.map(SecretString::new),
            expires_in,
        }
    }

    /// Explicit escape hatch for the `Authorization` header. Never log this value.
    pub fn access_token(&self) -> &str {
        self.access_token.expose_secret()
    }

    /// The refresh token, when the response carried one. Never log this value.
    pub fn refresh_token(&self) -> Option<&str> {
        self.refresh_token.as_ref().map(SecretString::expose_secret)
    }

    /// Access-token lifetime.
    pub fn expires_in(&self) -> Duration {
        self.expires_in
    }
}

impl fmt::Debug for MicrosoftTokens {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MicrosoftTokens")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// One poll step of the device-code flow.
#[derive(Debug)]
pub enum DeviceCodePoll {
    /// The user has not finished yet; retry after `retry_after`.
    Pending { retry_after: Duration },
    /// Sign-in completed.
    Completed(MicrosoftTokens),
}

/// Device-code auth client. Never logs or persists tokens.
pub struct TeamsAuthClient {
    http: reqwest::Client,
    config: TeamsAuthConfig,
}

impl TeamsAuthClient {
    pub fn new(config: TeamsAuthConfig) -> Result<Self, TeamsError> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .redirect(Policy::none())
            .build()
            .map_err(|_| build_error())?;
        Ok(Self { http, config })
    }

    /// Requests a new device code + user code from Entra ID.
    pub async fn start_device_code(&self) -> Result<DeviceCode, TeamsError> {
        let response = self
            .http
            .post(self.config.device_code_url.clone())
            .form(&[
                (CLIENT_ID_FIELD, self.config.client_id.as_str()),
                (SCOPE_FIELD, self.config.scope.as_str()),
            ])
            .send()
            .await
            .map_err(|err| network_error(&err, DEVICE_CODE_ENDPOINT))?;
        let status = response.status();
        if !status.is_success() {
            return Err(self.token_error(response, status).await);
        }
        let body = crate::client::read_bounded_body(
            response,
            DEVICE_CODE_ENDPOINT,
            DEVICE_TOKEN_RESPONSE_LIMIT,
        )
        .await?;
        let parsed: DeviceCodeResponse =
            serde_json::from_slice(&body).map_err(|err| TeamsError::SchemaChanged {
                endpoint: DEVICE_CODE_ENDPOINT,
                source: DecodeError::from_json(&err),
            })?;
        let interval = if parsed.interval == 0 {
            DEFAULT_INTERVAL
        } else {
            Duration::from_secs(parsed.interval)
        };
        Ok(DeviceCode {
            device_code: SecretString::new(parsed.device_code),
            user_code: parsed.user_code,
            verification_uri: parsed.verification_uri,
            expires_in: Duration::from_secs(parsed.expires_in),
            interval,
        })
    }

    /// Performs one token poll. `authorization_pending` and `slow_down` come back as
    /// [`DeviceCodePoll::Pending`] (`slow_down` adds five seconds to the interval); every other
    /// outcome is typed.
    pub async fn poll(&self, code: &DeviceCode) -> Result<DeviceCodePoll, TeamsError> {
        let device_code = code.device_code().to_owned();
        let response = self
            .http
            .post(self.config.token_url.clone())
            .form(&[
                (GRANT_TYPE_FIELD, GRANT_DEVICE_CODE),
                (CLIENT_ID_FIELD, self.config.client_id.as_str()),
                (DEVICE_CODE_FIELD, device_code.as_str()),
            ])
            .send()
            .await
            .map_err(|err| network_error(&err, TOKEN_ENDPOINT))?;
        let status = response.status();
        let body =
            crate::client::read_bounded_body(response, TOKEN_ENDPOINT, DEVICE_TOKEN_RESPONSE_LIMIT)
                .await?;
        if !status.is_success() {
            let parsed = parse_token_error(&body, status)?;
            return match parsed.error.as_str() {
                ERROR_AUTHORIZATION_PENDING => Ok(DeviceCodePoll::Pending {
                    retry_after: code.interval,
                }),
                ERROR_SLOW_DOWN => Ok(DeviceCodePoll::Pending {
                    retry_after: code.interval + SLOW_DOWN_EXTRA,
                }),
                _ => Err(classify_oauth_error(
                    &parsed.error,
                    &parsed.aad_codes(),
                    status,
                )),
            };
        }
        Ok(DeviceCodePoll::Completed(parse_tokens(&body)?))
    }

    /// Exchanges a refresh token for fresh tokens. `invalid_grant` maps to
    /// [`TeamsError::RefreshTokenExpired`].
    pub async fn refresh(&self, refresh_token: &str) -> Result<MicrosoftTokens, TeamsError> {
        let response = self
            .http
            .post(self.config.token_url.clone())
            .form(&[
                (GRANT_TYPE_FIELD, GRANT_REFRESH_TOKEN),
                (CLIENT_ID_FIELD, self.config.client_id.as_str()),
                (REFRESH_TOKEN_FIELD, refresh_token),
            ])
            .send()
            .await
            .map_err(|err| network_error(&err, TOKEN_ENDPOINT))?;
        let status = response.status();
        let body =
            crate::client::read_bounded_body(response, TOKEN_ENDPOINT, DEVICE_TOKEN_RESPONSE_LIMIT)
                .await?;
        if !status.is_success() {
            let parsed = parse_token_error(&body, status)?;
            return Err(classify_oauth_error(
                &parsed.error,
                &parsed.aad_codes(),
                status,
            ));
        }
        parse_tokens(&body)
    }

    /// Classifies a non-success token-endpoint response without keeping its body.
    async fn token_error(
        &self,
        response: reqwest::Response,
        status: reqwest::StatusCode,
    ) -> TeamsError {
        let body = match crate::client::read_bounded_body(
            response,
            TOKEN_ENDPOINT,
            DEVICE_TOKEN_RESPONSE_LIMIT,
        )
        .await
        {
            Ok(body) => body,
            Err(error) => return error.into(),
        };
        match parse_token_error(&body, status) {
            Ok(parsed) => classify_oauth_error(&parsed.error, &parsed.aad_codes(), status),
            Err(error) => error,
        }
    }
}

fn parse_tokens(body: &[u8]) -> Result<MicrosoftTokens, TeamsError> {
    let parsed: DeviceTokenResponse =
        serde_json::from_slice(body).map_err(|err| TeamsError::SchemaChanged {
            endpoint: TOKEN_ENDPOINT,
            source: DecodeError::from_json(&err),
        })?;
    Ok(MicrosoftTokens::new(
        parsed.access_token,
        parsed.refresh_token,
        Duration::from_secs(parsed.expires_in),
    ))
}

fn parse_token_error(
    body: &[u8],
    status: reqwest::StatusCode,
) -> Result<DeviceTokenErrorResponse, TeamsError> {
    serde_json::from_slice(body).map_err(|_| TeamsError::Http {
        endpoint: TOKEN_ENDPOINT,
        status: status.as_u16(),
    })
}

/// Maps an OAuth error code + AADSTS codes onto a typed error. The error text itself is never
/// kept or logged.
pub(crate) fn classify_oauth_error(
    error: &str,
    aad_codes: &[i64],
    status: reqwest::StatusCode,
) -> TeamsError {
    match error {
        ERROR_EXPIRED_TOKEN => TeamsError::DeviceCodeExpired,
        ERROR_ACCESS_DENIED | ERROR_AUTHORIZATION_DECLINED => TeamsError::Declined,
        ERROR_INVALID_GRANT => TeamsError::RefreshTokenExpired,
        _ if aad_codes.iter().any(is_policy_code) => TeamsError::Blocked,
        // An unclassifiable AADSTS failure is a policy/protocol refusal, not a transport problem:
        // surface it as blocked rather than as a retryable HTTP error.
        _ if !aad_codes.is_empty() => TeamsError::Blocked,
        _ => TeamsError::Http {
            endpoint: TOKEN_ENDPOINT,
            status: status.as_u16(),
        },
    }
}

fn is_policy_code(code: &i64) -> bool {
    // Conditional Access / sign-in policy families (53xxx) and the "requires interaction"
    // family (50199).
    (53000..=53099).contains(code) || *code == 50199
}

fn network_error(err: &reqwest::Error, endpoint: &'static str) -> TeamsError {
    let kind = if err.is_timeout() {
        NetworkErrorKind::Timeout
    } else if err.is_dns() {
        NetworkErrorKind::Dns
    } else if err.is_connect() {
        NetworkErrorKind::Connect
    } else if err.is_redirect() {
        NetworkErrorKind::Redirect
    } else if err.is_builder() {
        NetworkErrorKind::Build
    } else if err.is_request() || err.is_body() {
        NetworkErrorKind::Request
    } else {
        NetworkErrorKind::Other
    };
    TeamsError::Network { endpoint, kind }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_errors_map_to_categories_without_keeping_text() {
        let status = reqwest::StatusCode::BAD_REQUEST;
        assert!(matches!(
            classify_oauth_error(ERROR_EXPIRED_TOKEN, &[], status),
            TeamsError::DeviceCodeExpired
        ));
        assert!(matches!(
            classify_oauth_error(ERROR_ACCESS_DENIED, &[], status),
            TeamsError::Declined
        ));
        assert!(matches!(
            classify_oauth_error(ERROR_AUTHORIZATION_DECLINED, &[], status),
            TeamsError::Declined
        ));
        assert!(matches!(
            classify_oauth_error(ERROR_INVALID_GRANT, &[], status),
            TeamsError::RefreshTokenExpired
        ));
        assert!(matches!(
            classify_oauth_error("invalid_request", &[53003], status),
            TeamsError::Blocked
        ));
        assert!(matches!(
            classify_oauth_error("invalid_request", &[50199], status),
            TeamsError::Blocked
        ));
        assert!(matches!(
            classify_oauth_error("invalid_request", &[90014], status),
            TeamsError::Blocked
        ));
        assert!(matches!(
            classify_oauth_error("server_error", &[], status),
            TeamsError::Http { status: 400, .. }
        ));
    }
}
