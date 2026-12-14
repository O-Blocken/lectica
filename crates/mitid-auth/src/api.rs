//! Wire URLs and JSON DTOs for the reverse-engineered MitID core API.
//! Endpoint paths and field names must not leak into the state machine.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use url::Url;

use crate::error::MitIdError;

const PRODUCTION_BASE_URL: &str = "https://www.mitid.dk/";
/// The MitID app's app-switch link (an Android App Link and iOS Universal Link). MitID's web
/// client opens `<host>?ticket=<channel binding value>&returnUrl=<browser>` on a phone, so the
/// app knows the request comes from the same device and skips the QR scan. The host comes from
/// the authenticator's `MitID.CodeApp.appSwitch.androidWebHostUrl` parameter; this is the default.
const APP_SWITCH_URL: &str = "https://appswitch.mitid.dk/";
/// Hosts the MitID app opens app-switch links for; any other configured host is ignored.
const APP_SWITCH_HOSTS: [&str; 2] = ["appswitch.mitid.dk", "appswitch.mitid.nets.eu"];
/// `returnUrl` names the browser the app switches back to after approval. The web client sends
/// `undefined` for a browser it does not recognise, which leaves the user in the MitID app, the
/// right outcome for an app that is not a browser.
const APP_SWITCH_RETURN: &str = "undefined";

#[derive(Clone)]
enum BaseUrl {
    Production,
    Broker(Url),
    Custom(Url),
}

/// MitID API origin and the paths used by the browser client. A custom origin
/// supports pre-production and offline simulators; production uses HTTPS only.
#[derive(Clone)]
pub struct MitIdEndpoints {
    base: BaseUrl,
}

impl Default for MitIdEndpoints {
    fn default() -> Self {
        Self::production()
    }
}

impl MitIdEndpoints {
    pub fn production() -> Self {
        Self {
            base: BaseUrl::Production,
        }
    }

    /// Explicit custom origin for an offline simulator or a compatible deployment.
    /// Broker-supplied origins use [`Self::from_broker`] and are allowlisted instead.
    pub fn new(base_url: Url) -> Self {
        Self {
            base: BaseUrl::Custom(base_url),
        }
    }

    pub(crate) fn from_broker(base_url: Url) -> Self {
        Self {
            base: BaseUrl::Broker(base_url),
        }
    }

    fn base_url(&self) -> Result<Url, MitIdError> {
        let (url, broker_supplied) = match &self.base {
            BaseUrl::Production => (Url::parse(PRODUCTION_BASE_URL)?, true),
            BaseUrl::Broker(url) => (url.clone(), true),
            BaseUrl::Custom(url) => (url.clone(), false),
        };
        let valid_scheme = matches!(url.scheme(), "https" | "http")
            && (!broker_supplied || url.scheme() == "https");
        let valid_host = url.host_str().is_some()
            && (!broker_supplied
                || (url.host_str().is_some_and(is_mitid_host)
                    && matches!(url.port_or_known_default(), Some(443))));
        if !valid_scheme
            || !valid_host
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(MitIdError::InvalidEndpoint);
        }
        Ok(url)
    }

    pub(crate) fn core_session(
        &self,
        version: u8,
        authentication_session_id: &str,
        suffix: &[&str],
    ) -> Result<Url, MitIdError> {
        let mut url = self.base_url()?.join(&format!(
            "/mitid-core-client-backend/v{version}/authentication-sessions/"
        ))?;
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| MitIdError::InvalidEndpoint)?;
        segments.pop_if_empty();
        segments.push(authentication_session_id);
        for segment in suffix {
            segments.push(segment);
        }
        drop(segments);
        Ok(url)
    }

    pub(crate) fn app_authenticator(
        &self,
        authenticator_session_id: &str,
        action: &str,
    ) -> Result<Url, MitIdError> {
        let mut url = self
            .base_url()?
            .join("/mitid-code-app-auth/v1/authenticator-sessions/web/")?;
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| MitIdError::InvalidEndpoint)?;
        segments.pop_if_empty();
        segments.push(authenticator_session_id);
        segments.push(action);
        drop(segments);
        Ok(url)
    }

    pub(crate) fn validate_poll_url(&self, poll_url: &str) -> Result<Url, MitIdError> {
        let url = Url::parse(poll_url).map_err(|_| MitIdError::InvalidPollUrl)?;
        let base = self.base_url()?;
        let production = matches!(&self.base, BaseUrl::Production | BaseUrl::Broker(_));
        let valid_origin = if production {
            url.scheme() == "https"
                && url.host_str().is_some_and(is_mitid_host)
                && url.port_or_known_default() == Some(443)
        } else {
            url.scheme() == base.scheme()
                && url.host_str() == base.host_str()
                && url.port_or_known_default() == base.port_or_known_default()
        };
        if !valid_origin
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(MitIdError::InvalidPollUrl);
        }
        Ok(url)
    }
}

fn is_mitid_host(host: &str) -> bool {
    !host.starts_with('.')
        && !host.ends_with('.')
        && (host == "mitid.dk" || host.ends_with(".mitid.dk"))
}

pub(crate) fn is_bot_challenge(url: &Url) -> bool {
    url.host_str() == Some("security-check.stil.dk")
}

/// Whether a response's `Location` header (resolved against the request URL) points at the
/// STIL bot check. With manual redirects a 302 keeps `final_url` on the original request, so
/// the header is the only place a redirected bot challenge shows up.
pub(crate) fn redirect_is_bot_challenge(
    response: &crate::transport::HttpResponse,
    request: &Url,
) -> bool {
    response
        .header("Location")
        .filter(|value| !value.is_empty())
        .and_then(|value| request.join(value).ok())
        .is_some_and(|target| is_bot_challenge(&target))
}

/// One browser risk-data entry. The capture establishes these three string
/// fields, but not the meaning of their values. Debug is therefore redacted.
#[derive(Clone, Serialize)]
pub struct RiskDataEntry {
    obs: String,
    pc: String,
    pt: String,
}

impl RiskDataEntry {
    pub fn new(obs: impl Into<String>, pc: impl Into<String>, pt: impl Into<String>) -> Self {
        Self {
            obs: obs.into(),
            pc: pc.into(),
            pt: pt.into(),
        }
    }
}

impl Default for RiskDataEntry {
    fn default() -> Self {
        Self::new("", "", "")
    }
}

impl fmt::Debug for RiskDataEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RiskDataEntry([redacted])")
    }
}

/// Optional risk-data arrays for app bootstrap and the three SRP requests. The
/// browser client sends them, but the default is empty and empty arrays are not
/// serialized at all: MitID answered `init-auth` with HTTP 400 when it got
/// entries with empty values, while public clients that omit the field (body
/// `{}`) are accepted. Callers can still supply real client data.
#[derive(Clone, Default)]
pub struct RiskData {
    bootstrap: Vec<RiskDataEntry>,
    proof: Vec<RiskDataEntry>,
    platform_version: Option<String>,
}

impl RiskData {
    pub fn new(bootstrap: Vec<RiskDataEntry>, proof: Vec<RiskDataEntry>) -> Self {
        Self {
            bootstrap,
            proof,
            platform_version: None,
        }
    }

    /// What MitID's web client reports once the user chooses to approve on the same device: a
    /// `channelBinding` entry of `AppSwitch`, sent with `init-auth` and the SRP requests. Without
    /// it MitID treats the request as coming from another device, and the app asks for a QR scan
    /// even when it was opened through [`AppSwitchLink`].
    pub fn app_switch() -> Self {
        let entries = vec![RiskDataEntry::new("AppSwitch", "device", "channelBinding")];
        Self::new(entries.clone(), entries)
    }

    /// Sets the optional `MITID-CH-UA-Platform-Version` app-request header.
    pub fn with_platform_version(mut self, platform_version: impl Into<String>) -> Self {
        self.platform_version = Some(platform_version.into());
        self
    }

    pub(crate) fn platform_version(&self) -> Option<&str> {
        self.platform_version.as_deref()
    }

    fn bootstrap(&self) -> &[RiskDataEntry] {
        &self.bootstrap
    }

    fn proof(&self) -> &[RiskDataEntry] {
        &self.proof
    }
}

impl fmt::Debug for RiskData {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RiskData([redacted])")
    }
}

fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthSessionResponse {
    pub broker_security_context: String,
    pub service_provider_name: String,
    pub reference_text_header: String,
    pub reference_text_body: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IdentityRequest<'a> {
    identity_claim: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NextRequest<'a> {
    combination_id: &'a str,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NextAuthenticator {
    pub authenticator_type: String,
    pub authenticator_session_flow_key: String,
    pub eafe_hash: String,
    pub authenticator_session_id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub additional_parameters: AdditionalParameters,
}

#[derive(Clone, Default, Deserialize)]
pub(crate) struct AdditionalParameters {
    /// Where MitID's web client sends Android browsers for app switch.
    #[serde(rename = "MitID.CodeApp.appSwitch.androidWebHostUrl", default)]
    pub android_web_host_url: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Combination {
    pub id: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CoreError {
    #[serde(default)]
    pub error_code: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NextResponse {
    #[serde(default, deserialize_with = "null_default")]
    pub errors: Vec<CoreError>,
    #[serde(default)]
    pub next_authenticator: Option<NextAuthenticator>,
    #[serde(default, deserialize_with = "null_default")]
    pub combinations: Vec<Combination>,
    #[serde(default)]
    pub next_session_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppInitResponse {
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub poll_url: Option<String>,
    #[serde(default)]
    pub ticket: Option<String>,
    #[serde(default)]
    pub channel_binding_value_app_switch: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PollResponse {
    pub status: String,
    #[serde(default, deserialize_with = "null_default")]
    pub confirmation: bool,
    #[serde(default)]
    pub channel_binding_value: Option<String>,
    #[serde(default)]
    pub channel_binding_value_app_switch: Option<String>,
    #[serde(default)]
    pub update_count: Option<u64>,
    #[serde(default)]
    pub payload: Option<AppPayload>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppPayload {
    pub response: String,
    pub response_signature: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ValueWrapper {
    pub value: String,
}

/// `{"value": "..."}` as MitID sends it, also accepting a bare string.
fn wrapped_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum WrappedOrBare {
        Wrapped(ValueWrapper),
        Bare(String),
    }
    Ok(match WrappedOrBare::deserialize(deserializer)? {
        WrappedOrBare::Wrapped(wrapper) => wrapper.value,
        WrappedOrBare::Bare(value) => value,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SrpInitResponse {
    #[serde(deserialize_with = "wrapped_string")]
    pub srp_salt: String,
    pub random_b: ValueWrapper,
}

#[derive(Deserialize)]
pub(crate) struct ProveResponse {
    pub m2: ValueWrapper,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FinalizationResponse {
    pub authorization_code: String,
}

#[derive(Serialize)]
pub(crate) struct QrPayload<'a> {
    pub v: u8,
    pub p: u8,
    pub t: u8,
    pub h: &'a str,
    pub uc: u64,
}

#[derive(Serialize)]
struct InitAuthRequest<'a> {
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    riskdata: &'a [RiskDataEntry],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RandomARequest<'a> {
    random_a: ValueWrapperRef<'a>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    riskdata: &'a [RiskDataEntry],
}

#[derive(Serialize)]
struct ValueWrapperRef<'a> {
    value: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProveRequest<'a> {
    m1: ValueWrapperRef<'a>,
    flow_value_proof: ValueWrapperRef<'a>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    riskdata: &'a [RiskDataEntry],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VerifyRequest<'a> {
    enc_auth: &'a str,
    front_end_processing_time: u64,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    riskdata: &'a [RiskDataEntry],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PollRequest<'a> {
    ticket: &'a str,
    update_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorResponse {
    #[serde(default)]
    error_code: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuxResponse {
    pub core_client: AuxCoreClient,
    pub parameters: AuxParameters,
}

#[derive(Deserialize)]
pub(crate) struct AuxCoreClient {
    pub checksum: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuxParameters {
    pub authentication_session_id: String,
    #[serde(default)]
    pub api_url: Option<String>,
    #[serde(default)]
    pub correlation_id: Option<String>,
}

pub(crate) fn identity_request(user_id: &str) -> Result<Value, serde_json::Error> {
    serde_json::to_value(IdentityRequest {
        identity_claim: user_id,
    })
}

pub(crate) fn next_request(combination_id: &str) -> Result<Value, serde_json::Error> {
    serde_json::to_value(NextRequest { combination_id })
}

pub(crate) fn init_auth_request(risk_data: &RiskData) -> Result<Value, serde_json::Error> {
    serde_json::to_value(InitAuthRequest {
        riskdata: risk_data.bootstrap(),
    })
}

pub(crate) fn random_a_request(
    public_a: &str,
    risk_data: &RiskData,
) -> Result<Value, serde_json::Error> {
    serde_json::to_value(RandomARequest {
        random_a: ValueWrapperRef { value: public_a },
        riskdata: risk_data.proof(),
    })
}

pub(crate) fn prove_request(
    m1: &str,
    flow_proof: &str,
    risk_data: &RiskData,
) -> Result<Value, serde_json::Error> {
    serde_json::to_value(ProveRequest {
        m1: ValueWrapperRef { value: m1 },
        flow_value_proof: ValueWrapperRef { value: flow_proof },
        riskdata: risk_data.proof(),
    })
}

pub(crate) fn verify_request(
    enc_auth: &str,
    time_ms: u64,
    risk_data: &RiskData,
) -> Result<Value, serde_json::Error> {
    serde_json::to_value(VerifyRequest {
        enc_auth,
        front_end_processing_time: time_ms,
        riskdata: risk_data.proof(),
    })
}

pub(crate) fn poll_request(ticket: &str, update_count: u64) -> Result<Value, serde_json::Error> {
    serde_json::to_value(PollRequest {
        ticket,
        update_count,
    })
}

pub(crate) fn empty_object() -> Value {
    Value::Object(serde_json::Map::new())
}

pub(crate) fn error_code(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<ErrorResponse>(body)
        .ok()
        .and_then(|response| response.error_code)
}

/// The app-switch link for one app authentication. It carries the session's channel binding
/// ticket, so `Debug` is redacted and the link must not be logged.
#[derive(Clone, PartialEq, Eq)]
pub struct AppSwitchLink(Box<Url>);

impl AppSwitchLink {
    /// The app-switch host for an authenticator: its configured host when that is an https URL
    /// on a MitID app-switch host, the default otherwise.
    pub(crate) fn host(configured: Option<&str>) -> Option<Url> {
        configured
            .and_then(|value| Url::parse(value).ok())
            .filter(|url| {
                url.scheme() == "https"
                    && url
                        .host_str()
                        .is_some_and(|host| APP_SWITCH_HOSTS.contains(&host))
            })
            .or_else(|| Url::parse(APP_SWITCH_URL).ok())
    }

    /// `None` for an empty ticket.
    pub(crate) fn new(host: Option<&Url>, ticket: &str) -> Option<Self> {
        if ticket.is_empty() {
            return None;
        }
        let mut url = host?.clone();
        url.set_query(None);
        url.set_fragment(None);
        url.query_pairs_mut()
            .append_pair("ticket", ticket)
            .append_pair("returnUrl", APP_SWITCH_RETURN);
        Some(Self(Box::new(url)))
    }

    pub fn url(&self) -> &Url {
        &self.0
    }
}

impl fmt::Debug for AppSwitchLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AppSwitchLink([redacted])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_switch_link_carries_the_encoded_ticket_and_an_empty_return_url() {
        let host = AppSwitchLink::host(None);
        let link = AppSwitchLink::new(host.as_ref(), "ab+c/d=").expect("non-empty ticket");
        assert_eq!(
            link.url().as_str(),
            "https://appswitch.mitid.dk/?ticket=ab%2Bc%2Fd%3D&returnUrl=undefined"
        );
        assert_eq!(format!("{link:?}"), "AppSwitchLink([redacted])");
        assert!(AppSwitchLink::new(host.as_ref(), "").is_none());
    }

    #[test]
    fn app_switch_host_accepts_only_mitid_app_switch_hosts() {
        let host = |value| AppSwitchLink::host(Some(value)).map(|url| url.to_string());
        assert_eq!(
            host("https://appswitch.mitid.nets.eu/").as_deref(),
            Some("https://appswitch.mitid.nets.eu/")
        );
        assert_eq!(
            host("https://appswitch.mitid.dk").as_deref(),
            Some("https://appswitch.mitid.dk/")
        );
        assert_eq!(
            host("http://appswitch.mitid.dk/").as_deref(),
            Some("https://appswitch.mitid.dk/")
        );
        assert_eq!(
            host("https://example.com/").as_deref(),
            Some("https://appswitch.mitid.dk/")
        );
        assert_eq!(
            host("not a url").as_deref(),
            Some("https://appswitch.mitid.dk/")
        );
    }

    #[test]
    fn app_switch_risk_data_reports_the_channel_binding_in_init_auth() {
        let body = init_auth_request(&RiskData::app_switch()).expect("serializes");
        assert_eq!(
            body,
            serde_json::json!({
                "riskdata": [{"obs": "AppSwitch", "pc": "device", "pt": "channelBinding"}]
            })
        );
    }
}
