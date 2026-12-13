#![allow(clippy::expect_used)]

use std::str::FromStr;

use mitid_auth::srp::{MITID_MODULUS_DECIMAL, SrpClient};
use num_bigint::BigUint;
use proptest::prelude::*;
use sha2::{Digest, Sha256};

fn modulus() -> BigUint {
    BigUint::from_str(MITID_MODULUS_DECIMAL).expect("valid built-in MitID modulus")
}

fn arb_nonzero_key32() -> impl Strategy<Value = [u8; 32]> {
    any::<[u8; 32]>().prop_filter("non-zero 32-byte key", |bytes| {
        bytes.iter().any(|&b| b != 0)
    })
}

fn arb_ascii_token() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_\\-]{1,32}"
}

fn pad_to_modulus(value: &BigUint, n: &BigUint) -> Vec<u8> {
    let width = n.to_bytes_be().len();
    let bytes = value.to_bytes_be();
    let mut padded = vec![0u8; width - bytes.len()];
    padded.extend_from_slice(&bytes);
    padded
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(8))]

    #[test]
    fn public_key_hex_is_minimal_lowercase_and_roundtrips_to_g_pow_a(
        a_bytes in arb_nonzero_key32(),
    ) {
        let n = modulus();
        let client = SrpClient::from_random_bytes(a_bytes).expect("valid private key");
        let hex_a = client.public_key_hex();

        prop_assert!(!hex_a.is_empty());
        prop_assert!(!hex_a.starts_with('0'));
        prop_assert!(hex_a.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

        let parsed = BigUint::parse_bytes(hex_a.as_bytes(), 16).expect("valid hex");
        let expected = BigUint::from(2u8).modpow(&BigUint::from_bytes_be(&a_bytes), &n);
        prop_assert_eq!(parsed, expected);
    }

    #[test]
    fn server_public_key_hex_variants_roundtrip_to_decimal_and_proofs_are_valid_hex(
        a_bytes in arb_nonzero_key32(),
        b_seed in prop::collection::vec(any::<u8>(), 1..=64)
            .prop_filter("non-zero server value", |bytes| bytes.iter().any(|&b| b != 0)),
        uppercase in any::<bool>(),
        leading_zeros in 0usize..=8,
        salt in arb_ascii_token(),
        password in arb_ascii_token(),
        session_id in arb_ascii_token(),
    ) {
        let n = modulus();
        let big_b = BigUint::from_bytes_be(&b_seed) % &n;
        prop_assume!(big_b > BigUint::from(0u8));

        let mut b_hex = big_b.to_str_radix(16);
        if uppercase {
            b_hex = b_hex.to_ascii_uppercase();
        }
        let padded_b_hex = format!("{}{b_hex}", "0".repeat(leading_zeros));

        let client = SrpClient::from_random_bytes(a_bytes).expect("valid private key");
        let session = client
            .derive_session(&salt, &padded_b_hex, &password, &session_id)
            .expect("valid SRP derivation");

        let decimal = session.server_public_key_decimal();
        prop_assert_eq!(BigUint::from_str(&decimal).expect("valid decimal"), big_b);

        let m1_hex = session.client_proof_hex();
        prop_assert_eq!(m1_hex.len(), 64);
        prop_assert_eq!(hex::decode(&m1_hex).expect("valid M1 hex").len(), 32);

        let m2_hex = session.expected_server_proof_hex();
        prop_assert_eq!(m2_hex.len(), 64);
        prop_assert_eq!(hex::decode(&m2_hex).expect("valid M2 hex").len(), 32);
        prop_assert!(session.verify_server_proof(&m2_hex));

        // Flipping the first hex nibble must invalidate the server proof.
        let mut tampered = m2_hex.into_bytes();
        tampered[0] = if tampered[0] == b'0' { b'1' } else { b'0' };
        let tampered = String::from_utf8(tampered).expect("ASCII hex");
        prop_assert!(!session.verify_server_proof(&tampered));
    }
}

/// Runs the client against an independent server-side SRP-6a computation using
/// MitID's decimal/padded encodings and checks that both agree on K and M2.
/// Returns whether `B` was smaller than `k * g^x mod N`, i.e. whether the
/// client had to wrap its base around the modulus.
fn agree_with_reference_server(
    a_bytes: [u8; 32],
    b_bytes: [u8; 32],
    salt: &str,
    password: &str,
    session_id: &str,
) -> Result<bool, TestCaseError> {
    let n = modulus();
    let g = BigUint::from(2u8);

    let client = SrpClient::from_random_bytes(a_bytes).expect("valid client key");
    let big_a = BigUint::parse_bytes(client.public_key_hex().as_bytes(), 16).expect("hex A");

    let x = BigUint::from_bytes_be(&Sha256::digest(format!("{salt}{password}").as_bytes()));
    let verifier = g.modpow(&x, &n);

    let mut k_hash = Sha256::new();
    k_hash.update(n.to_str_radix(10).as_bytes());
    k_hash.update(pad_to_modulus(&g, &n));
    let k = BigUint::from_bytes_be(&k_hash.finalize());

    let b = BigUint::from_bytes_be(&b_bytes);
    let k_times_verifier = (&k * &verifier) % &n;
    let big_b = (&k_times_verifier + g.modpow(&b, &n)) % &n;
    prop_assume!(big_b > BigUint::from(0u8));

    let mut u_hash = Sha256::new();
    u_hash.update(pad_to_modulus(&big_a, &n));
    u_hash.update(pad_to_modulus(&big_b, &n));
    let u = BigUint::from_bytes_be(&u_hash.finalize()) % &n;

    let server_premaster = ((&big_a * verifier.modpow(&u, &n)) % &n).modpow(&b, &n);
    let server_key: [u8; 32] = Sha256::digest(server_premaster.to_str_radix(10).as_bytes()).into();

    let session = client
        .derive_session(salt, &big_b.to_str_radix(16), password, session_id)
        .expect("client derives session");

    prop_assert_eq!(session.session_key_bytes(), &server_key);
    prop_assert_eq!(session.server_public_key_decimal(), big_b.to_str_radix(10));

    let m1_bytes = hex::decode(session.client_proof_hex()).expect("M1 hex");
    let mut m2_hash = Sha256::new();
    m2_hash.update(big_a.to_str_radix(10).as_bytes());
    m2_hash.update(
        BigUint::from_bytes_be(&m1_bytes)
            .to_str_radix(10)
            .as_bytes(),
    );
    m2_hash.update(hex::encode(server_key).as_bytes());
    let server_m2_hex = hex::encode(m2_hash.finalize());

    prop_assert!(session.verify_server_proof(&server_m2_hex));
    Ok(big_b < k_times_verifier)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]

    #[test]
    fn srp_client_and_reference_server_agree_on_key_and_server_proof(
        a_bytes in arb_nonzero_key32(),
        b_bytes in arb_nonzero_key32(),
        salt in arb_ascii_token(),
        password in arb_ascii_token(),
        session_id in arb_ascii_token(),
    ) {
        agree_with_reference_server(a_bytes, b_bytes, &salt, &password, &session_id)?;
    }
}

#[test]
fn client_agrees_with_the_server_whether_or_not_the_base_wraps_the_modulus() {
    let mut seen = [false, false];
    for seed in 1..=16u8 {
        let wrapped =
            agree_with_reference_server([7; 32], [seed; 32], "salt", "password", "session")
                .expect("client and server agree");
        seen[usize::from(wrapped)] = true;
    }
    assert_eq!(seen, [true, true], "both base branches must be exercised");
}
