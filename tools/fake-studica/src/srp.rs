//! Server side of MitID's 4096-bit SRP-6a variant, flow-value proof verification,
//! and AES-256-GCM signature decryption.
//!
//! Reuses `mitid_auth`'s modulus constant, app-password derivation, and flow-value
//! proof helpers so the fake server and client share a single definition of the
//! protocol primitives.

use std::str::FromStr;

use aes_gcm::{
    AesGcm, Nonce,
    aead::{Aead, KeyInit, consts::U16},
    aes::Aes256,
};
use base64::{Engine as _, engine::general_purpose};
use mitid_auth::{
    crypto::{FlowValues, app_password, create_flow_value_proof},
    srp::MITID_MODULUS_DECIMAL,
};
use num_bigint::BigUint;
use sha2::{Digest, Sha256};
use thiserror::Error;

const GENERATOR: u8 = 2;
type Aes256Gcm16 = AesGcm<Aes256, U16>;

#[derive(Debug, Error)]
pub enum ServerSrpError {
    #[error("the built-in MitID SRP modulus is invalid")]
    InvalidGroup,
    #[error("client public value A is not valid hexadecimal")]
    InvalidClientPublicKeyEncoding,
    #[error("client public value A failed the SRP safety check")]
    InvalidClientPublicKey,
    #[error("server ephemeral b could not be derived")]
    InvalidServerEphemeral,
    #[error("failed to derive app SRP password")]
    AppPassword,
    #[error("failed to compute flow-value proof")]
    FlowProof,
    #[error("encrypted auth payload is not valid base64")]
    InvalidEncAuthBase64,
    #[error("encrypted auth payload is too short")]
    EncAuthTooShort,
    #[error("AES-256-GCM decryption failed")]
    DecryptionFailed,
}

/// Completed server-side SRP state created at `POST .../init` and verified at
/// `POST .../prove` and `POST .../verify`.
#[derive(Clone)]
pub struct ServerSrpSession {
    pub srp_salt: String,
    pub random_b_hex: String,
    pub session_key: [u8; 32],
    pub expected_m1_hex: String,
    pub m2_hex: String,
}

impl ServerSrpSession {
    /// Computes the server side of MitID's SRP-6a exchange given the client's
    /// `randomA.value`, the app `payload.response` (base64), the authenticator
    /// `flow_key`, and `authenticator_session_id`.
    pub fn initiate(
        random_a_hex: &str,
        srp_salt: String,
        response_base64: &str,
        flow_key: &str,
        authenticator_session_id: &str,
        server_random: [u8; 32],
    ) -> Result<Self, ServerSrpError> {
        let n =
            BigUint::from_str(MITID_MODULUS_DECIMAL).map_err(|_| ServerSrpError::InvalidGroup)?;
        let g = BigUint::from(GENERATOR);

        let big_a = BigUint::parse_bytes(random_a_hex.as_bytes(), 16)
            .ok_or(ServerSrpError::InvalidClientPublicKeyEncoding)?;
        let zero = BigUint::from(0u8);
        if big_a == zero || big_a >= n || &big_a % &n == zero {
            return Err(ServerSrpError::InvalidClientPublicKey);
        }

        let password =
            app_password(response_base64, flow_key).map_err(|_| ServerSrpError::AppPassword)?;

        // x = H(srpSalt || password) as big-endian unsigned int.
        let x = BigUint::from_bytes_be(&Sha256::digest(format!("{srp_salt}{password}").as_bytes()));
        // v = g^x mod N.
        let v = g.modpow(&x, &n);

        // k = H(decimal(N) || PAD_N(g)).
        let mut k_hash = Sha256::new();
        k_hash.update(n.to_str_radix(10).as_bytes());
        k_hash.update(pad_to_modulus(&g, &n)?);
        let k = BigUint::from_bytes_be(&k_hash.finalize());

        let b = BigUint::from_bytes_be(&server_random);
        if b == zero || b >= n {
            return Err(ServerSrpError::InvalidServerEphemeral);
        }

        // B = (k * v + g^b) mod N.
        let big_b = ((&k * &v) + g.modpow(&b, &n)) % &n;
        if big_b == zero {
            return Err(ServerSrpError::InvalidServerEphemeral);
        }

        // u = H(PAD_N(A) || PAD_N(B)) mod N.
        let mut u_hash = Sha256::new();
        u_hash.update(pad_to_modulus(&big_a, &n)?);
        u_hash.update(pad_to_modulus(&big_b, &n)?);
        let u = BigUint::from_bytes_be(&u_hash.finalize()) % &n;

        // S = (A * v^u)^b mod N.
        let v_to_u = v.modpow(&u, &n);
        let premaster = ((&big_a * &v_to_u) % &n).modpow(&b, &n);

        // K = SHA256(decimal(S)).
        let session_key: [u8; 32] = Sha256::digest(premaster.to_str_radix(10).as_bytes()).into();
        let session_key_hex = hex::encode(session_key);

        let identity_hash = hex::encode(Sha256::digest(authenticator_session_id.as_bytes()));
        let hashed_n = BigUint::from_bytes_be(&Sha256::digest(n.to_str_radix(10).as_bytes()));
        let hashed_g = BigUint::from_bytes_be(&Sha256::digest(GENERATOR.to_string().as_bytes()));
        let group_xor = hashed_n ^ hashed_g;

        let mut m1_hash = Sha256::new();
        m1_hash.update(group_xor.to_str_radix(10).as_bytes());
        m1_hash.update(identity_hash.as_bytes());
        m1_hash.update(srp_salt.as_bytes());
        m1_hash.update(big_a.to_str_radix(10).as_bytes());
        m1_hash.update(big_b.to_str_radix(10).as_bytes());
        m1_hash.update(session_key_hex.as_bytes());
        let m1_bytes: [u8; 32] = m1_hash.finalize().into();
        let expected_m1_hex = hex::encode(m1_bytes);

        let mut m2_hash = Sha256::new();
        m2_hash.update(big_a.to_str_radix(10).as_bytes());
        m2_hash.update(
            BigUint::from_bytes_be(&m1_bytes)
                .to_str_radix(10)
                .as_bytes(),
        );
        m2_hash.update(session_key_hex.as_bytes());
        let m2_hex = hex::encode(m2_hash.finalize());

        Ok(Self {
            srp_salt,
            random_b_hex: big_b.to_str_radix(16),
            session_key,
            expected_m1_hex,
            m2_hex,
        })
    }

    /// Verifies both the client SRP proof `M1` and the MitID `flowValueProof`.
    pub fn verify_prove(
        &self,
        client_m1_hex: &str,
        client_flow_proof_hex: &str,
        flow_values: &FlowValues<'_>,
    ) -> Result<bool, ServerSrpError> {
        let expected_flow_proof =
            create_flow_value_proof(&self.session_key, &flow_values.proof_data())
                .map_err(|_| ServerSrpError::FlowProof)?;
        Ok(
            constant_time_eq(self.expected_m1_hex.as_bytes(), client_m1_hex.as_bytes())
                && constant_time_eq(
                    expected_flow_proof.as_bytes(),
                    client_flow_proof_hex.as_bytes(),
                ),
        )
    }

    /// Decrypts `encAuth` (base64 of `16-byte IV || ciphertext || 16-byte GCM tag`)
    /// and checks that the plaintext matches the raw `responseSignature` bytes.
    pub fn verify_enc_auth(
        &self,
        enc_auth_base64: &str,
        expected_signature_base64: &str,
    ) -> Result<bool, ServerSrpError> {
        let raw =
            decode_base64(enc_auth_base64).map_err(|_| ServerSrpError::InvalidEncAuthBase64)?;
        if raw.len() < 32 {
            return Err(ServerSrpError::EncAuthTooShort);
        }
        let (iv, ciphertext) = raw.split_at(16);
        let cipher = Aes256Gcm16::new_from_slice(&self.session_key)
            .map_err(|_| ServerSrpError::DecryptionFailed)?;
        let mut nonce_bytes = [0u8; 16];
        nonce_bytes.copy_from_slice(iv);
        let nonce = Nonce::from(nonce_bytes);
        let plaintext = cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| ServerSrpError::DecryptionFailed)?;
        let expected = decode_base64(expected_signature_base64)
            .map_err(|_| ServerSrpError::DecryptionFailed)?;
        Ok(constant_time_eq(&plaintext, &expected))
    }
}

fn pad_to_modulus(value: &BigUint, modulus: &BigUint) -> Result<Vec<u8>, ServerSrpError> {
    let width = modulus.to_bytes_be().len();
    let bytes = value.to_bytes_be();
    if bytes.len() > width {
        return Err(ServerSrpError::InvalidGroup);
    }
    let mut padded = vec![0; width - bytes.len()];
    padded.extend_from_slice(&bytes);
    Ok(padded)
}

fn decode_base64(value: &str) -> Result<Vec<u8>, base64::DecodeError> {
    general_purpose::STANDARD
        .decode(value)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(value))
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut diff = left.len() ^ right.len();
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= usize::from(a ^ b);
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use mitid_auth::{
        crypto::{FlowValues, encrypt_response_signature},
        srp::SrpClient,
    };

    #[test]
    fn server_srp_round_trips_with_mitid_client() {
        let response_b64 = general_purpose::STANDARD.encode(b"fake-app-response-bytes");
        let signature_b64 = general_purpose::STANDARD.encode(b"fake-app-signature-bytes");
        let flow_key = "test-flow-key";
        let auth_session_id = "test-authenticator-session";
        let srp_salt = "a1b2c3d4e5f60708".to_owned();

        let client = SrpClient::from_random_bytes([7u8; 32]).unwrap();
        let server = ServerSrpSession::initiate(
            &client.public_key_hex(),
            srp_salt.clone(),
            &response_b64,
            flow_key,
            auth_session_id,
            [9u8; 32],
        )
        .unwrap();

        let password = app_password(&response_b64, flow_key).unwrap();
        let client_session = client
            .derive_session(&srp_salt, &server.random_b_hex, &password, auth_session_id)
            .unwrap();

        assert_eq!(client_session.session_key_bytes(), &server.session_key);
        assert_eq!(client_session.client_proof_hex(), server.expected_m1_hex);
        assert!(client_session.verify_server_proof(&server.m2_hex));

        let values = FlowValues {
            authenticator_session_id: auth_session_id,
            authenticator_session_flow_key: flow_key,
            client_hash: "deadbeef",
            eafe_hash: "eafe-hash",
            broker_security_context: "broker-ctx",
            reference_text_header: "Log in to",
            reference_text_body: "Studica",
            service_provider_name: "Studica",
        };
        let flow_proof =
            create_flow_value_proof(client_session.session_key_bytes(), &values.proof_data())
                .unwrap();
        assert!(
            server
                .verify_prove(&client_session.client_proof_hex(), &flow_proof, &values)
                .unwrap()
        );

        let enc_auth = encrypt_response_signature(
            client_session.session_key_bytes(),
            &signature_b64,
            [3u8; 16],
        )
        .unwrap();
        assert!(server.verify_enc_auth(&enc_auth, &signature_b64).unwrap());
    }
}
