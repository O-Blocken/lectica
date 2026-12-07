//! Cryptographic and encoding helpers used by MitID's app authenticator.

use std::fmt;

use aes_gcm::{
    AesGcm, Nonce,
    aead::{Aead, consts::U16},
    aes::Aes256,
};
use base64::{Engine as _, engine::general_purpose};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use thiserror::Error;

type Aes256Gcm16 = AesGcm<Aes256, U16>;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("{field} is not valid base64")]
    Base64 {
        field: &'static str,
        #[source]
        source: base64::DecodeError,
    },
    #[error("the AES-256-GCM key was rejected")]
    AesKey,
    #[error("AES-256-GCM encryption failed")]
    Encryption,
    #[error("the HMAC-SHA256 key was rejected")]
    HmacKey,
}

/// Derives the password input for app SRP: `SHA256(raw_response || flow_key)`, as hex.
pub fn app_password(response_base64: &str, flow_key: &str) -> Result<String, CryptoError> {
    let response = decode_base64("the app response", response_base64)?;
    let mut hash = Sha256::new();
    hash.update(response);
    hash.update(flow_key.as_bytes());
    Ok(hex::encode(hash.finalize()))
}

/// The session and display values which are bound into the app proof.
pub struct FlowValues<'a> {
    pub authenticator_session_id: &'a str,
    pub authenticator_session_flow_key: &'a str,
    pub client_hash: &'a str,
    pub eafe_hash: &'a str,
    pub broker_security_context: &'a str,
    pub reference_text_header: &'a str,
    pub reference_text_body: &'a str,
    pub service_provider_name: &'a str,
}

impl FlowValues<'_> {
    /// Builds the exact comma-separated message covered by the flow-value HMAC.
    pub fn proof_data(&self) -> Vec<u8> {
        let hashed_context = Sha256::digest(self.broker_security_context.as_bytes());
        let header = general_purpose::STANDARD.encode(self.reference_text_header.as_bytes());
        let body = general_purpose::STANDARD.encode(self.reference_text_body.as_bytes());
        let provider = general_purpose::STANDARD.encode(self.service_provider_name.as_bytes());
        format!(
            "{},{},{},{},{},{},{},{}",
            self.authenticator_session_id,
            self.authenticator_session_flow_key,
            self.client_hash,
            self.eafe_hash,
            hex::encode(hashed_context),
            header,
            body,
            provider,
        )
        .into_bytes()
    }
}

impl fmt::Debug for FlowValues<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("FlowValues").finish_non_exhaustive()
    }
}

/// Computes `HMAC-SHA256(SHA256("flowValues" || hex(K)), proof_data)`, as hex.
pub fn create_flow_value_proof(
    session_key: &[u8; 32],
    proof_data: &[u8],
) -> Result<String, CryptoError> {
    let mut key_input = String::from("flowValues");
    key_input.push_str(&hex::encode(session_key));
    let hmac_key = Sha256::digest(key_input.as_bytes());
    let mut hmac = Hmac::<Sha256>::new_from_slice(&hmac_key).map_err(|_| CryptoError::HmacKey)?;
    hmac.update(proof_data);
    Ok(hex::encode(hmac.finalize().into_bytes()))
}

/// Decodes the signature and returns base64(`IV || ciphertext || GCM tag`).
/// MitID uses a 16-byte IV and a 16-byte authentication tag, with no AAD.
pub fn encrypt_response_signature(
    session_key: &[u8; 32],
    response_signature_base64: &str,
    iv: [u8; 16],
) -> Result<String, CryptoError> {
    let signature = decode_base64("the app response signature", response_signature_base64)?;
    let cipher = Aes256Gcm16::new_from_slice(session_key).map_err(|_| CryptoError::AesKey)?;
    let nonce = Nonce::from(iv);
    let ciphertext = cipher
        .encrypt(&nonce, signature.as_slice())
        .map_err(|_| CryptoError::Encryption)?;
    let mut output = Vec::with_capacity(iv.len() + ciphertext.len());
    output.extend_from_slice(&iv);
    output.extend_from_slice(&ciphertext);
    Ok(general_purpose::STANDARD.encode(output))
}

fn decode_base64(field: &'static str, value: &str) -> Result<Vec<u8>, CryptoError> {
    general_purpose::STANDARD
        .decode(value)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(value))
        .map_err(|source| CryptoError::Base64 { field, source })
}
