use mitid_auth::crypto::{
    FlowValues, app_password, create_flow_value_proof, encrypt_response_signature,
};

const KEY_HEX: &str = "2ae16ddb4afd73039e63a7bb646710e210b935f8beb6ecc3f93484a9c8a4887c";

fn key() -> Result<[u8; 32], Box<dyn std::error::Error>> {
    let bytes = hex::decode(KEY_HEX)?;
    bytes
        .try_into()
        .map_err(|_| "test key must contain 32 bytes".into())
}

#[test]
fn derives_the_app_srp_password_from_raw_response_and_flow_key()
-> Result<(), Box<dyn std::error::Error>> {
    // Independently generated with Python hashlib/base64, not by the Rust implementation.
    assert_eq!(
        app_password("cmVzcG9uc2U=", "flow-key")?,
        "26052ea97d1cf75f8607b5987678ab4e5ae257ca0e4688995e00c7d42a5b6c2a"
    );
    assert_eq!(
        app_password("cmVzcG9uc2U", "flow-key")?,
        "26052ea97d1cf75f8607b5987678ab4e5ae257ca0e4688995e00c7d42a5b6c2a"
    );
    Ok(())
}

#[test]
fn flow_value_proof_matches_the_reference_hmac_vector() -> Result<(), Box<dyn std::error::Error>> {
    // Golden value from Saturate/mitid-cli test/srp.test.ts at
    // 307dca556a04987d3482cf06f09d7d5d964cce58 (MIT).
    let proof = create_flow_value_proof(
        &key()?,
        b"session1,flowkey1,hash1,eafe1,bsc1,header1,body1,sp1",
    )?;
    assert_eq!(
        proof,
        "9d7489cd9637610fd09b9b459a1fc95b0dbda34d1f75f0176c49c5d9563564d0"
    );
    Ok(())
}

#[test]
fn flow_values_use_the_reference_hash_base64_and_ordering() {
    let values = FlowValues {
        authenticator_session_id: "session1",
        authenticator_session_flow_key: "flowkey1",
        client_hash: "hash1",
        eafe_hash: "eafe1",
        broker_security_context: "bsc1",
        reference_text_header: "header1",
        reference_text_body: "body1",
        service_provider_name: "sp1",
    };
    // The component transformations were independently generated with Python hashlib/base64.
    assert_eq!(
        values.proof_data(),
        b"session1,flowkey1,hash1,eafe1,de6f9f930bde1e44ab1833d44abba235de029ac44aa2d5d39165f0a6a1383378,aGVhZGVyMQ==,Ym9keTE=,c3Ax"
    );
    let debug = format!("{values:?}");
    assert!(!debug.contains("flowkey1"));
    assert!(!debug.contains("session1"));
}

#[test]
fn encrypts_the_signature_as_iv_ciphertext_and_gcm_tag() -> Result<(), Box<dyn std::error::Error>> {
    // Independently generated with Node.js crypto.createCipheriv('aes-256-gcm').
    let encrypted = encrypt_response_signature(
        &key()?,
        "c2lnbmF0dXJl",
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    )?;
    assert_eq!(
        encrypted,
        "AAECAwQFBgcICQoLDA0OD1unuvERVBUTCdZdSqqHFSl+Qc9ftwjYxu0="
    );
    Ok(())
}

#[test]
fn rejects_invalid_base64_without_exposing_the_value() {
    let error =
        app_password("not*base64*secret", "flow-key").expect_err("invalid base64 must fail");
    let rendered = format!("{error:?} {error}");
    assert!(!rendered.contains("not*base64*secret"));
}
