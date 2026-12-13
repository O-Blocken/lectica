use std::str::FromStr;

use mitid_auth::srp::SrpClient;
use num_bigint::BigUint;

// Golden values from Saturate/mitid-cli test/srp.test.ts at
// 307dca556a04987d3482cf06f09d7d5d964cce58 (MIT). That file records that they were
// generated with Hundter/MitID-BrowserClient's Python CustomSRP implementation.
const PRIVATE_A: &str =
    "12345678901234567890123456789012345678901234567890123456789012345678901234567890";
const EXPECTED_A: &str = "1b4f8ba17daef6d22646d5216622ce6c725cccd9f56f96b32ef73fef8d1a389cded8e94ef9ddf872bd5a114a5bdc04aa612821d920d5f55b343ae040973a11aaf829b8c1715b4dfa4b40a95cd1b7745425de22c3124963bc3e5dd0433f96cd05437a97a1b14f013bf467618ec5f6e2e56ba86e380ab4b8b983060959c12d14fe1167065111090c944502d0b8e4755d0e33191f79fcad37f7570ea52a7fddeb49182da8752a7e75698fd1eb954d19cca4a7dab2fb83adf726c44f68ad41b1aca70e3c68581b2668850a616a032598937f32bfc6968876b3491fdae2bcddf712735f7983fd0ae21f36947dd077f8eca9ef2bde172e4546b20e878503c354bfc1ae0a7ee23538cb7253d7e84d568e65f7e68ea251d0ea2d22f1e9587e081501161963648097aee9737347e43c2e2db01427122a0daf9dbb3b00515f01bbb0343025351244b52585a47466f87323a3fe6488699e18fbf599fa4a349adcdc1968f18e298aac2965d9a571c7660f4300f88f1d6705cfe29dc7158c2cd582f4fa94e4ca";
const SALT: &str = "aabbccddaabbccddaabbccddaabbccddaabbccddaabbccddaabbccddaabbccdd";
const RANDOM_B: &str = "d4c56256f6923958d8d89e9cb8a39f13ffa9193f1cfea87c6d575cdbda3a173bdca1415b37a3748fe973f9d8cac23504371fca90a07f844633fc4c87194dc954da6a0960c1131e88680794f82b554daab8382fb303120dce40d6339bac669d8010aa51be0011cea4c0f4f21c2168a730674bd2c367a4cc065c1ed3a571e990afa3bbbe34d7ce298f7da33e3c4a4800d47f0bb801e2221e6911a0ce644c11521dac821a4164914bb1a45b80895d648bd095cfbc54d25c6e1ec79c15549bab115ea63ef577ee8c99b42226a4c30a58e0d04e3ecf1567d175f015d705967bfd739895d8d7ede05725f2f0c042de37e1fc398688576e490e11e1c89159a7b4e1a2d132b65bce336121ab4af6e5f10d5db18e206c14941f11b4e7770d683be97e319e54aa796ae2390d1260a7c05af4ca36c266c9631a49050f930b1601af46b5f29710369021e46bebaf32f875ab839cd3f972cca5b7d83ebee9255fa17cf0b0b44cbdab7fb1a257aba4c2e6a612081d737f381ecf62be76d07af0a1d8f0b8a76cdb";
const PASSWORD: &str = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
const SESSION_ID: &str = "test-session-id-12345";
const EXPECTED_M1: &str = "a8b8f62dd8d35aaf31b33158791d1122ff649126a7e86f9f04d37e701edee51d";
const EXPECTED_K: &str = "2ae16ddb4afd73039e63a7bb646710e210b935f8beb6ecc3f93484a9c8a4887c";
const EXPECTED_M2: &str = "d605333532e9403857696844351a1ee5171440a2e2a1e314d97772ff53dc9f5c";

fn client() -> Result<SrpClient, Box<dyn std::error::Error>> {
    Ok(SrpClient::from_private_key(BigUint::from_str(PRIVATE_A)?)?)
}

#[test]
fn computes_mitid_public_value_from_injected_private_key() -> Result<(), Box<dyn std::error::Error>>
{
    assert_eq!(client()?.public_key_hex(), EXPECTED_A);
    Ok(())
}

#[test]
fn matches_reference_session_key_and_client_proof() -> Result<(), Box<dyn std::error::Error>> {
    let session = client()?.derive_session(SALT, RANDOM_B, PASSWORD, SESSION_ID)?;
    assert_eq!(session.client_proof_hex(), EXPECTED_M1);
    assert_eq!(hex::encode(session.session_key_bytes()), EXPECTED_K);
    Ok(())
}

#[test]
fn checks_the_server_proof_and_rejects_a_modified_proof() -> Result<(), Box<dyn std::error::Error>>
{
    let session = client()?.derive_session(SALT, RANDOM_B, PASSWORD, SESSION_ID)?;
    assert_eq!(session.expected_server_proof_hex(), EXPECTED_M2);
    assert!(session.verify_server_proof(EXPECTED_M2));
    assert!(
        !session.verify_server_proof(
            "0000000000000000000000000000000000000000000000000000000000000000"
        )
    );
    assert!(!session.verify_server_proof("not hex"));
    Ok(())
}

#[test]
fn rejects_zero_and_modulus_server_public_values() -> Result<(), Box<dyn std::error::Error>> {
    assert!(
        client()?
            .derive_session(SALT, "0", PASSWORD, SESSION_ID)
            .is_err()
    );

    let modulus = BigUint::from_str(mitid_auth::srp::MITID_MODULUS_DECIMAL)?;
    assert!(
        client()?
            .derive_session(SALT, &modulus.to_str_radix(16), PASSWORD, SESSION_ID)
            .is_err()
    );
    Ok(())
}

#[test]
fn accepts_leading_zero_padding_on_b_up_to_1040_hex_digits()
-> Result<(), Box<dyn std::error::Error>> {
    let padded = format!("{}{RANDOM_B}", "0".repeat(1040 - RANDOM_B.len()));
    let session = client()?.derive_session(SALT, &padded, PASSWORD, SESSION_ID)?;
    assert_eq!(session.client_proof_hex(), EXPECTED_M1);

    let overlong = format!("0{padded}");
    assert!(
        client()?
            .derive_session(SALT, &overlong, PASSWORD, SESSION_ID)
            .is_err()
    );
    Ok(())
}

#[test]
fn rejects_a_zero_private_key() {
    assert!(SrpClient::from_private_key(BigUint::from(0u8)).is_err());
    assert!(SrpClient::from_random_bytes([0; 32]).is_err());
}

#[test]
fn secret_bearing_debug_output_is_redacted() -> Result<(), Box<dyn std::error::Error>> {
    let client = client()?;
    assert!(!format!("{client:?}").contains(EXPECTED_A));
    let session = client.derive_session(SALT, RANDOM_B, PASSWORD, SESSION_ID)?;
    let debug = format!("{session:?}");
    assert!(!debug.contains(EXPECTED_K));
    assert!(!debug.contains(EXPECTED_M1));
    Ok(())
}
