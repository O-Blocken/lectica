//! Boundary between a relying-party broker and the generic MitID core client.
//!
//! The Studica → Unilogin chain is intentionally not implemented yet: its
//! redirect requests, bootstrap extraction, and code exchange need live capture.

use std::fmt;

use base64::{Engine as _, engine::general_purpose};
use thiserror::Error;
use url::Url;

use crate::api::AuxResponse;

#[derive(Debug, Error)]
pub enum BrokerError {
    #[error("the authentication session ID is empty")]
    EmptyAuthenticationSessionId,
    #[error("the MitID client hash is not hexadecimal")]
    InvalidClientHash,
    #[error("the broker auxiliary data has an unexpected schema")]
    AuxSchema(#[from] serde_json::Error),
    #[error("the broker client checksum is not valid base64")]
    ChecksumBase64(#[from] base64::DecodeError),
    #[error("the broker supplied an invalid MitID API URL")]
    InvalidApiUrl(#[from] url::ParseError),
}

/// Parameters the broker must supply to start the generic MitID core flow.
#[derive(Clone)]
pub struct BrokerParameters {
    authentication_session_id: String,
    client_hash: String,
    api_base_url: Option<Url>,
}

impl BrokerParameters {
    pub fn new(
        authentication_session_id: impl Into<String>,
        client_hash_hex: impl Into<String>,
    ) -> Result<Self, BrokerError> {
        let authentication_session_id = authentication_session_id.into();
        let client_hash = client_hash_hex.into();
        if authentication_session_id.is_empty() {
            return Err(BrokerError::EmptyAuthenticationSessionId);
        }
        let decoded_hash = hex::decode(&client_hash).map_err(|_| BrokerError::InvalidClientHash)?;
        if decoded_hash.is_empty() {
            return Err(BrokerError::InvalidClientHash);
        }
        Ok(Self {
            authentication_session_id,
            client_hash,
            api_base_url: None,
        })
    }

    /// Parses the broker `aux` shape used by the reference clients. This does
    /// not assert where Studica/Unilogin stores that value.
    pub fn from_aux(aux: serde_json::Value) -> Result<Self, BrokerError> {
        let aux: AuxResponse = serde_json::from_value(aux)?;
        let checksum = general_purpose::STANDARD
            .decode(&aux.core_client.checksum)
            .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(&aux.core_client.checksum))?;
        let api_base_url = aux
            .parameters
            .api_url
            .as_deref()
            .map(Url::parse)
            .transpose()?;
        let mut parameters = Self::new(
            aux.parameters.authentication_session_id,
            hex::encode(checksum),
        )?;
        parameters.api_base_url = api_base_url;
        Ok(parameters)
    }

    pub fn authentication_session_id(&self) -> &str {
        &self.authentication_session_id
    }

    pub fn client_hash(&self) -> &str {
        &self.client_hash
    }

    pub fn api_base_url(&self) -> Option<&Url> {
        self.api_base_url.as_ref()
    }

    pub fn with_api_base_url(mut self, api_base_url: Url) -> Self {
        self.api_base_url = Some(api_base_url);
        self
    }
}

impl fmt::Debug for BrokerParameters {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrokerParameters")
            .finish_non_exhaustive()
    }
}

/// Secret returned by MitID and consumed by the broker's next hop.
#[derive(Clone)]
pub struct AuthorizationCode(String);

impl AuthorizationCode {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AuthorizationCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AuthorizationCode([redacted])")
    }
}

/// Broker result after exchanging the MitID authorization code. The location
/// may itself contain credentials, so Debug deliberately omits it.
pub struct BrokerRedirect {
    location: Url,
}

impl BrokerRedirect {
    pub fn new(location: Url) -> Self {
        Self { location }
    }

    pub fn location(&self) -> &Url {
        &self.location
    }
}

impl fmt::Debug for BrokerRedirect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrokerRedirect")
            .finish_non_exhaustive()
    }
}

/// Required broker operations. No Studica or Unilogin URLs are assumed here.
pub trait UniloginBroker {
    type Error;

    /// TODO(api-mapping): capture how Studica reaches Unilogin and where the
    /// `aux` session ID/checksum (and optional API origin) must be extracted.
    fn bootstrap(&mut self) -> impl Future<Output = Result<BrokerParameters, Self::Error>> + Send;

    /// TODO(api-mapping): capture the callback/form/redirect which exchanges
    /// the MitID authorization code and establishes the Studica session.
    fn exchange(
        &mut self,
        authorization_code: AuthorizationCode,
    ) -> impl Future<Output = Result<BrokerRedirect, Self::Error>> + Send;
}
