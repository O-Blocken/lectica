//! MitID's SRP-6a variant.
//!
//! This deliberately preserves the browser client's non-standard serialisation:
//! several integers are hashed as decimal strings, while `A`, `B`, and `g` are
//! padded to the modulus width where described below.

use std::{fmt, str::FromStr};

use num_bigint::BigUint;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// The 4096-bit safe prime used by the MitID browser client.
pub const MITID_MODULUS_DECIMAL: &str = "4983313092069490398852700692508795473567251422586244806694940877242664573189903192937797446992068818099986958054998012331720869136296780936009508700487789962429161515853541556719593346959929531150706457338429058926505817847524855862259333438239756474464759974189984231409170758360686392625635632084395639143229889862041528635906990913087245817959460948345336333086784608823084788906689865566621015175424691535711520273786261989851360868669067101108956159530739641990220546209432953829448997561743719584980402874346226230488627145977608389858706391858138200618631385210304429902847702141587470513336905449351327122086464725143970313054358650488241167131544692349123381333204515637608656643608393788598011108539679620836313915590459891513992208387515629240292926570894321165482608544030173975452781623791805196546326996790536207359143527182077625412731080411108775183565594553871817639221414953634530830290393130518228654795859";

const GENERATOR: u8 = 2;
// The group is 4096 bits. Allow a small amount of leading-zero padding, as
// accepted by the wire format, without feeding arbitrarily long text to BigUint.
const MAX_SERVER_PUBLIC_KEY_HEX_BYTES: usize = 1024 + 16;

#[derive(Debug, Error)]
pub enum SrpError {
    #[error("the built-in MitID SRP group is invalid")]
    InvalidGroup,
    #[error("the SRP private key must be non-zero and smaller than the group modulus")]
    PrivateKeyOutOfRange,
    #[error("the server public value is not valid hexadecimal")]
    InvalidServerPublicKeyEncoding,
    #[error("the server public value failed the SRP safety check")]
    InvalidServerPublicKey,
    #[error("{0} must contain only ASCII characters")]
    NonAsciiInput(&'static str),
}

/// The client ephemeral key pair. Create it with an injected 256-bit value.
#[derive(Clone)]
pub struct SrpClient {
    n: BigUint,
    a: BigUint,
    big_a: BigUint,
}

impl SrpClient {
    /// Constructs the client ephemeral `A = g^a mod N` from a caller-supplied secret.
    pub fn from_private_key(a: BigUint) -> Result<Self, SrpError> {
        let n = BigUint::from_str(MITID_MODULUS_DECIMAL).map_err(|_| SrpError::InvalidGroup)?;
        if a == BigUint::from(0u8) || a >= n {
            return Err(SrpError::PrivateKeyOutOfRange);
        }
        let big_a = BigUint::from(GENERATOR).modpow(&a, &n);
        Ok(Self { n, a, big_a })
    }

    /// Constructs the client ephemeral from 32 big-endian random bytes.
    pub fn from_random_bytes(random: [u8; 32]) -> Result<Self, SrpError> {
        Self::from_private_key(BigUint::from_bytes_be(&random))
    }

    /// Lower-case, minimally encoded hexadecimal `A`, ready for `randomA.value`.
    pub fn public_key_hex(&self) -> String {
        self.big_a.to_str_radix(16)
    }

    /// Computes `K` and the client proof `M1` from the server's challenge.
    pub fn derive_session(
        self,
        srp_salt: &str,
        random_b: &str,
        password: &str,
        authenticator_session_id: &str,
    ) -> Result<SrpSession, SrpError> {
        if !srp_salt.is_ascii() {
            return Err(SrpError::NonAsciiInput("the SRP salt"));
        }
        if !password.is_ascii() {
            return Err(SrpError::NonAsciiInput("the SRP password input"));
        }

        if random_b.len() > MAX_SERVER_PUBLIC_KEY_HEX_BYTES {
            return Err(SrpError::InvalidServerPublicKeyEncoding);
        }
        let big_b = BigUint::parse_bytes(random_b.as_bytes(), 16)
            .ok_or(SrpError::InvalidServerPublicKeyEncoding)?;
        if big_b == BigUint::from(0u8) || big_b >= self.n || &big_b % &self.n == BigUint::from(0u8)
        {
            return Err(SrpError::InvalidServerPublicKey);
        }

        // x = H(salt || password), with both inputs encoded as ASCII text.
        let mut x_hash = Sha256::new();
        x_hash.update(srp_salt.as_bytes());
        x_hash.update(password.as_bytes());
        let x = BigUint::from_bytes_be(&x_hash.finalize());

        // k = H(decimal(N) || PAD_N(g)); this is MitID's computeLittleS().
        let mut k_hash = Sha256::new();
        k_hash.update(self.n.to_str_radix(10).as_bytes());
        k_hash.update(pad_to_modulus(&BigUint::from(GENERATOR), &self.n)?);
        let k = BigUint::from_bytes_be(&k_hash.finalize());

        // u = H(PAD_N(A) || PAD_N(B)) mod N.
        let mut u_hash = Sha256::new();
        u_hash.update(pad_to_modulus(&self.big_a, &self.n)?);
        u_hash.update(pad_to_modulus(&big_b, &self.n)?);
        let u = BigUint::from_bytes_be(&u_hash.finalize()) % &self.n;

        // S = (B - k * g^x)^(a + u*x) mod N, using a positive modular base.
        let generator_to_x = BigUint::from(GENERATOR).modpow(&x, &self.n);
        let subtract = (k * generator_to_x) % &self.n;
        let b_mod = &big_b % &self.n;
        let base = if b_mod >= subtract {
            b_mod - subtract
        } else {
            &self.n - (subtract - b_mod)
        } % &self.n;
        let exponent = u * x + &self.a;
        let premaster = base.modpow(&exponent, &self.n);

        // K = SHA256(decimal(S)), not SHA256(PAD_N(S)) as in ordinary SRP.
        let session_key: [u8; 32] = Sha256::digest(premaster.to_str_radix(10).as_bytes()).into();
        let identity_hash = hex::encode(Sha256::digest(authenticator_session_id.as_bytes()));

        // M1 hashes decimal(H(N) xor H(g)), hexadecimal H(session ID), the
        // literal salt, decimal A/B, and hexadecimal K, with no separators.
        let hashed_n = BigUint::from_bytes_be(&Sha256::digest(self.n.to_str_radix(10).as_bytes()));
        let hashed_g = BigUint::from_bytes_be(&Sha256::digest(GENERATOR.to_string().as_bytes()));
        let group_xor = hashed_n ^ hashed_g;
        let mut m1_hash = Sha256::new();
        m1_hash.update(group_xor.to_str_radix(10).as_bytes());
        m1_hash.update(identity_hash.as_bytes());
        m1_hash.update(srp_salt.as_bytes());
        m1_hash.update(self.big_a.to_str_radix(10).as_bytes());
        m1_hash.update(big_b.to_str_radix(10).as_bytes());
        m1_hash.update(hex::encode(session_key).as_bytes());
        let m1_bytes: [u8; 32] = m1_hash.finalize().into();

        Ok(SrpSession {
            big_a: self.big_a,
            big_b,
            session_key,
            m1_bytes,
        })
    }
}

impl fmt::Debug for SrpClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SrpClient").finish_non_exhaustive()
    }
}

/// A completed client-side SRP exchange, including its secret session key.
#[derive(Clone)]
pub struct SrpSession {
    big_a: BigUint,
    big_b: BigUint,
    session_key: [u8; 32],
    m1_bytes: [u8; 32],
}

impl SrpSession {
    pub fn session_key_bytes(&self) -> &[u8; 32] {
        &self.session_key
    }

    pub fn client_proof_hex(&self) -> String {
        hex::encode(self.m1_bytes)
    }

    /// The server proof expected for this session. Normally callers only need
    /// [`Self::verify_server_proof`]; this accessor also supports offline servers.
    pub fn expected_server_proof_hex(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.big_a.to_str_radix(10).as_bytes());
        hash.update(
            BigUint::from_bytes_be(&self.m1_bytes)
                .to_str_radix(10)
                .as_bytes(),
        );
        hash.update(hex::encode(self.session_key).as_bytes());
        hex::encode(hash.finalize())
    }

    /// Verifies the server proof without early-exit comparison of the MAC bytes.
    pub fn verify_server_proof(&self, server_proof_hex: &str) -> bool {
        let expected = self.expected_server_proof_hex();
        let mut difference = expected.len() ^ server_proof_hex.len();
        for (left, right) in expected.bytes().zip(server_proof_hex.bytes()) {
            difference |= usize::from(left ^ right);
        }
        difference == 0
    }

    /// Server public value retained for diagnostics and offline protocol tests.
    pub fn server_public_key_decimal(&self) -> String {
        self.big_b.to_str_radix(10)
    }
}

impl fmt::Debug for SrpSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SrpSession").finish_non_exhaustive()
    }
}

fn pad_to_modulus(value: &BigUint, modulus: &BigUint) -> Result<Vec<u8>, SrpError> {
    let width = modulus.to_bytes_be().len();
    let bytes = value.to_bytes_be();
    if bytes.len() > width {
        return Err(SrpError::InvalidGroup);
    }
    let mut padded = vec![0; width - bytes.len()];
    padded.extend_from_slice(&bytes);
    Ok(padded)
}
