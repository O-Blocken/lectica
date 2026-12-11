#![allow(clippy::expect_used)]

use mitid_auth::{
    qr::{QrError, QrFrames},
    srp::{MITID_MODULUS_DECIMAL, SrpClient, SrpError},
};
use num_bigint::BigUint;
use proptest::prelude::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Frame {
    v: u8,
    p: usize,
    t: u8,
    h: String,
    uc: u64,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn both_qr_payloads_decode_and_reassemble_the_binding(
        bytes in prop::collection::vec(0u8..=127, 1..96),
        update_count in any::<u64>(),
        cycle in 0usize..1000,
    ) {
        let binding = String::from_utf8(bytes).expect("ASCII");
        let frames = QrFrames::new(&binding, update_count).expect("short ASCII binding");
        let mut reassembled = String::new();
        for part in 0..2 {
            let frame = frames.frame(2 * cycle + part);
            let payload: Frame = serde_json::from_str(frame.payload()).expect("JSON payload");
            prop_assert_eq!((payload.v, payload.p, payload.t, payload.uc), (1, part + 1, 2, update_count));
            reassembled.push_str(&payload.h);
        }
        prop_assert_eq!(reassembled, binding);
    }

    #[test]
    fn malformed_srp_hex_returns_an_encoding_error(
        hex in "[0-9a-fA-F]{0,80}",
        invalid in prop_oneof![Just('!'), Just('æ'), Just(' '), Just('\0')],
    ) {
        let public_key = format!("1{invalid}{hex}");
        let client = SrpClient::from_random_bytes([1; 32]).expect("valid private key");
        let result = client.derive_session("salt", &public_key, "password", "session");
        prop_assert!(matches!(result, Err(SrpError::InvalidServerPublicKeyEncoding)));
    }
}

#[test]
fn qr_binding_errors_cover_empty_unicode_and_oversized_input() {
    assert!(matches!(QrFrames::new("", 0), Err(QrError::EmptyBinding)));
    assert!(matches!(
        QrFrames::new("æ", 0),
        Err(QrError::NonAsciiBinding)
    ));
    for binding in ["X".repeat(4663), "\0".repeat(1000)] {
        assert!(matches!(
            QrFrames::new(&binding, u64::MAX),
            Err(QrError::Encoding(qrcode::types::QrError::DataTooLong))
        ));
    }
}

#[test]
fn srp_rejects_out_of_range_values_and_overlong_hex() {
    let client = SrpClient::from_random_bytes([1; 32]).expect("valid private key");
    let modulus: BigUint = MITID_MODULUS_DECIMAL.parse().expect("group modulus");
    for public_key in [
        "0".to_owned(),
        modulus.to_str_radix(16),
        (modulus + 1u8).to_str_radix(16),
    ] {
        assert!(matches!(
            client
                .clone()
                .derive_session("salt", &public_key, "password", "session"),
            Err(SrpError::InvalidServerPublicKey)
        ));
    }
    let overlong = format!("{:0>1041}", "1");
    assert!(matches!(
        client.derive_session("salt", &overlong, "password", "session"),
        Err(SrpError::InvalidServerPublicKeyEncoding)
    ));
}
