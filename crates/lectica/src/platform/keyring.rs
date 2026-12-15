//! Native credential storage for the Studica OAuth refresh token.
//!
//! Rune's credential API is used instead of another OS-specific backend: it covers Credential
//! Manager, Keychain and Secret Service, redacts stored credentials, and offers isolated memory
//! stores for tests. Rune has no Android backend, so on Android the same three operations go to
//! the Keystore-backed store in `crate::android::credentials`. Every operation blocks and belongs
//! on the backend thread.

use rune::credentials::{CredentialError, Credentials};
use serde::{Deserialize, Serialize};
use std::fmt;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use studica_api::session::{SecretString, scrub_bytes, sha256_hex};

const SERVICE: &str = "lectica";
const HEADER_SERVICE: &str = "lectica/session";
const CHUNK_PREFIX: &str = "lectica/session/chunk/";
const MICROSOFT_HEADER_SERVICE: &str = "lectica/microsoft";
const MICROSOFT_CHUNK_PREFIX: &str = "lectica/microsoft/chunk/";
const ACCOUNT: &str = "session";
const STORAGE_VERSION: u8 = 1;
const CHUNK_STORAGE_VERSION: u8 = 2;
const CHUNK_SIZE: usize = 2048;
const MAX_CHUNKS: u8 = 16;
#[cfg(test)]
const WINDOWS_CREDENTIAL_BLOB_LIMIT: usize = 2560;

/// Which credential family a [`TokenStore`] writes: the Studica (KMD) refresh token or the
/// Microsoft (Teams) refresh token. The two live under separate service names so one account's
/// sign-out never touches the other's credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenNamespace {
    Session,
    Microsoft,
}

impl TokenNamespace {
    fn header_service(self) -> &'static str {
        match self {
            Self::Session => HEADER_SERVICE,
            Self::Microsoft => MICROSOFT_HEADER_SERVICE,
        }
    }

    fn chunk_prefix(self) -> &'static str {
        match self {
            Self::Session => CHUNK_PREFIX,
            Self::Microsoft => MICROSOFT_CHUNK_PREFIX,
        }
    }

    /// The legacy single-record service, which only ever existed for the Studica session.
    fn legacy_service(self) -> Option<&'static str> {
        match self {
            Self::Session => Some(SERVICE),
            Self::Microsoft => None,
        }
    }

    fn chunk_service(self, index: u8) -> String {
        format!("{}{index}", self.chunk_prefix())
    }
}

/// An opaque refresh secret and its optional absolute expiry. Debug never discloses either value.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken {
    secret: SecretString,
    refresh_expires_at: Option<SystemTime>,
}

impl SessionToken {
    pub fn new(secret: impl Into<String>) -> Self {
        Self::from_secret(SecretString::new(secret), None)
    }

    pub fn with_refresh_expiry(
        secret: impl Into<String>,
        refresh_expires_at: Option<SystemTime>,
    ) -> Self {
        Self::from_secret(SecretString::new(secret), refresh_expires_at)
    }

    fn from_secret(secret: SecretString, refresh_expires_at: Option<SystemTime>) -> Self {
        Self {
            secret,
            refresh_expires_at,
        }
    }

    /// Explicit escape hatch for the OAuth refresh form. Never log this value.
    pub fn expose_secret(&self) -> &str {
        self.secret.expose_secret()
    }

    pub fn refresh_expires_at(&self) -> Option<SystemTime> {
        self.refresh_expires_at
    }

    pub fn is_expired(&self) -> bool {
        self.refresh_expires_at
            .is_some_and(|expiry| expiry <= SystemTime::now())
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionToken")
            .field("secret", &"<redacted>")
            .field(
                "refresh_expires_at",
                &self.refresh_expires_at.map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Legacy single-record envelope, still accepted so existing installs migrate on their next save.
#[derive(Serialize, Deserialize)]
struct StoredSession {
    version: u8,
    refresh_token: SecretString,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token_expires_at: Option<u64>,
}

/// Non-secret commit record for the raw UTF-8 token chunks. It is written after every chunk.
#[derive(Serialize, Deserialize)]
struct ChunkHeader {
    version: u8,
    chunks: u8,
    checksum: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token_expires_at: Option<u64>,
}

#[derive(Debug)]
pub enum TokenStoreError {
    Credential(CredentialError),
    InvalidEncoding,
    InvalidFormat,
    TokenTooLarge,
    #[cfg(test)]
    DeleteFailedForTest,
}

impl TokenStoreError {
    /// Value-free category suitable for diagnostics: no token, OS error text or credential path.
    pub fn diagnostic(&self) -> String {
        let kind = match self {
            Self::Credential(CredentialError::Empty) => "credential-empty",
            Self::Credential(CredentialError::Invalid) => "credential-invalid",
            Self::Credential(CredentialError::Unsupported) => "credential-unsupported",
            Self::Credential(CredentialError::Denied) => "credential-denied",
            Self::Credential(CredentialError::Failed(_)) => "credential-store-failed",
            Self::InvalidEncoding => "invalid-encoding",
            Self::InvalidFormat => "invalid-or-incomplete-record",
            Self::TokenTooLarge => "token-too-large",
            #[cfg(test)]
            Self::DeleteFailedForTest => "delete-failed-for-test",
        };
        format!("token-store/{kind}")
    }
}

impl fmt::Display for TokenStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Credential(error) => write!(f, "{error}"),
            Self::InvalidEncoding => f.write_str("stored session token is not valid UTF-8"),
            Self::InvalidFormat => f.write_str("stored session token has an invalid format"),
            Self::TokenTooLarge => f.write_str("refresh token exceeds the chunked storage limit"),
            #[cfg(test)]
            Self::DeleteFailedForTest => f.write_str("injected credential deletion failure"),
        }
    }
}

impl std::error::Error for TokenStoreError {}

impl From<CredentialError> for TokenStoreError {
    fn from(error: CredentialError) -> Self {
        Self::Credential(error)
    }
}

/// Where the credential records live: Rune's store (desktop, and in-memory for tests) or the
/// Android Keystore-backed store.
#[derive(Clone, Debug)]
enum Backend {
    Rune(Credentials),
    #[cfg(target_os = "android")]
    Android(crate::android::credentials::AndroidCredentials),
}

/// A secret read back from a [`Backend`]; its bytes are scrubbed on drop.
struct StoredSecret(Vec<u8>);

impl StoredSecret {
    fn secret(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for StoredSecret {
    fn drop(&mut self) {
        scrub_bytes(&mut self.0);
    }
}

impl Backend {
    fn system() -> Self {
        #[cfg(target_os = "android")]
        if let Ok(store) = crate::android::credentials::AndroidCredentials::system() {
            return Self::Android(store);
        }
        // Off Android this is the OS store; on Android, if the Keystore is unusable, Rune's
        // stub reports `Unsupported` and sign-in fails with a token-persistence error.
        Self::Rune(Credentials::system())
    }

    fn write(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), CredentialError> {
        match self {
            Self::Rune(credentials) => credentials.write(service, account, secret),
            #[cfg(target_os = "android")]
            Self::Android(store) => store.write(service, secret),
        }
    }

    fn read(&self, service: &str) -> Result<Option<StoredSecret>, CredentialError> {
        match self {
            Self::Rune(credentials) => Ok(credentials
                .read(service)?
                .map(|credential| StoredSecret(credential.secret().to_vec()))),
            #[cfg(target_os = "android")]
            Self::Android(store) => Ok(store.read(service)?.map(StoredSecret)),
        }
    }

    fn delete(&self, service: &str) -> Result<(), CredentialError> {
        match self {
            Self::Rune(credentials) => credentials.delete(service),
            #[cfg(target_os = "android")]
            Self::Android(store) => store.delete(service),
        }
    }
}

/// Serialises every save, load and delete of credential records in this process. A record is
/// several entries (chunks, then a header that commits them), so two writers interleaving, or a
/// reader between them, would see chunks that do not match the header's checksum and lose the
/// sign-in. Android can briefly run two activities, and with them two backends, in one process.
static STORE_LOCK: Mutex<()> = Mutex::new(());

fn store_lock() -> MutexGuard<'static, ()> {
    // The guarded data is `()`: a panic while holding it leaves nothing inconsistent to protect.
    STORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Chunked refresh-token persistence. No token bytes are written to SQLite or settings.toml.
/// Each [`TokenNamespace`] (Studica session, Microsoft session) has its own store instance and
/// its own credential names, so both tokens can coexist and sign-out can clear both.
#[derive(Clone, Debug)]
pub struct TokenStore {
    credentials: Backend,
    namespace: TokenNamespace,
    #[cfg(test)]
    fail_delete: Arc<AtomicBool>,
}

impl TokenStore {
    /// The Studica (KMD) refresh token store.
    pub fn system() -> Self {
        Self::for_namespace(TokenNamespace::Session)
    }

    /// The Microsoft (Teams) refresh token store, under a separate credential name.
    pub fn microsoft() -> Self {
        Self::for_namespace(TokenNamespace::Microsoft)
    }

    fn for_namespace(namespace: TokenNamespace) -> Self {
        Self {
            credentials: Backend::system(),
            namespace,
            #[cfg(test)]
            fail_delete: Arc::new(AtomicBool::new(false)),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::in_memory_for(TokenNamespace::Session)
    }

    #[cfg(test)]
    pub fn in_memory_for(namespace: TokenNamespace) -> Self {
        Self {
            credentials: Backend::Rune(Credentials::memory()),
            namespace,
            fail_delete: Arc::new(AtomicBool::new(false)),
        }
    }

    #[cfg(test)]
    pub fn fail_deletes(&self) {
        self.fail_delete.store(true, Ordering::Relaxed);
    }

    pub fn save(&self, token: &SessionToken) -> Result<(), TokenStoreError> {
        let _guard = store_lock();
        let secret = token.secret.expose_secret().as_bytes();
        if secret.is_empty() {
            return Err(TokenStoreError::InvalidFormat);
        }
        let max_bytes = usize::from(MAX_CHUNKS) * CHUNK_SIZE;
        if secret.len() > max_bytes {
            return Err(TokenStoreError::TokenTooLarge);
        }
        let chunks = secret.chunks(CHUNK_SIZE);
        let chunk_count = u8::try_from(chunks.len()).map_err(|_| TokenStoreError::TokenTooLarge)?;
        let expires_at = token
            .refresh_expires_at
            .and_then(|expiry| expiry.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs());

        // Chunks go first, so a crash cannot expose a valid header for an incomplete new record.
        for (index, chunk) in chunks.enumerate() {
            let index = u8::try_from(index).map_err(|_| TokenStoreError::TokenTooLarge)?;
            self.credentials
                .write(&self.namespace.chunk_service(index), ACCOUNT, chunk)?;
        }
        // Remove every stale chunk, including entries above the new count from an older/larger
        // token. The fixed bound also covers a previously corrupt header.
        for index in chunk_count..MAX_CHUNKS {
            self.credentials
                .delete(&self.namespace.chunk_service(index))?;
        }
        let header = ChunkHeader {
            version: CHUNK_STORAGE_VERSION,
            chunks: chunk_count,
            checksum: sha256_hex(secret),
            refresh_token_expires_at: expires_at,
        };
        let encoded = serde_json::to_vec(&header).map_err(|_| TokenStoreError::InvalidFormat)?;
        // The small header is the commit point: readers accept the chunks only after verifying
        // this count and checksum. It contains no refresh-token material.
        self.credentials
            .write(self.namespace.header_service(), ACCOUNT, &encoded)?;
        // Remove the legacy oversized/single record only after the new record is complete.
        if let Some(legacy) = self.namespace.legacy_service() {
            self.credentials.delete(legacy)?;
        }
        Ok(())
    }

    pub fn load(&self) -> Result<Option<SessionToken>, TokenStoreError> {
        let _guard = store_lock();
        if let Some(credential) = self.credentials.read(self.namespace.header_service())? {
            let header: ChunkHeader = serde_json::from_slice(credential.secret())
                .map_err(|_| TokenStoreError::InvalidFormat)?;
            if header.version != CHUNK_STORAGE_VERSION
                || header.chunks == 0
                || header.chunks > MAX_CHUNKS
            {
                return Err(TokenStoreError::InvalidFormat);
            }
            let mut encoded = Vec::new();
            for index in 0..header.chunks {
                let chunk = self
                    .credentials
                    .read(&self.namespace.chunk_service(index))?
                    .ok_or(TokenStoreError::InvalidFormat)?;
                if chunk.secret().len() > CHUNK_SIZE {
                    return Err(TokenStoreError::InvalidFormat);
                }
                encoded.extend_from_slice(chunk.secret());
            }
            if sha256_hex(&encoded) != header.checksum {
                scrub_bytes(&mut encoded);
                return Err(TokenStoreError::InvalidFormat);
            }
            let refresh_expires_at = header
                .refresh_token_expires_at
                .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)));
            return match String::from_utf8(encoded) {
                Ok(secret) if !secret.is_empty() => Ok(Some(SessionToken::from_secret(
                    SecretString::new(secret),
                    refresh_expires_at,
                ))),
                Ok(_) => Err(TokenStoreError::InvalidFormat),
                Err(error) => {
                    let mut bytes = error.into_bytes();
                    scrub_bytes(&mut bytes);
                    Err(TokenStoreError::InvalidEncoding)
                }
            };
        }

        let Some(legacy_service) = self.namespace.legacy_service() else {
            return Ok(None);
        };
        let Some(credential) = self.credentials.read(legacy_service)? else {
            return Ok(None);
        };
        let secret = match String::from_utf8(credential.secret().to_vec()) {
            Ok(secret) => SecretString::new(secret),
            Err(error) => {
                let mut bytes = error.into_bytes();
                scrub_bytes(&mut bytes);
                return Err(TokenStoreError::InvalidEncoding);
            }
        };
        if !secret.expose_secret().trim_start().starts_with('{') {
            // Compatibility with the opaque token seam used before refresh expiry was persisted.
            return Ok(Some(SessionToken::from_secret(secret, None)));
        }
        let stored: StoredSession = serde_json::from_str(secret.expose_secret())
            .map_err(|_| TokenStoreError::InvalidFormat)?;
        if stored.version != STORAGE_VERSION || stored.refresh_token.expose_secret().is_empty() {
            return Err(TokenStoreError::InvalidFormat);
        }
        let refresh_expires_at = stored
            .refresh_token_expires_at
            .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)));
        Ok(Some(SessionToken::from_secret(
            stored.refresh_token,
            refresh_expires_at,
        )))
    }

    pub fn delete(&self) -> Result<(), TokenStoreError> {
        let _guard = store_lock();
        #[cfg(test)]
        if self.fail_delete.load(Ordering::Relaxed) {
            return Err(TokenStoreError::DeleteFailedForTest);
        }
        let mut first_error = None;
        for index in 0..MAX_CHUNKS {
            if let Err(error) = self
                .credentials
                .delete(&self.namespace.chunk_service(index))
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        let mut services = vec![self.namespace.header_service()];
        if let Some(legacy) = self.namespace.legacy_service() {
            services.push(legacy);
        }
        for service in services {
            if let Err(error) = self.credentials.delete(service)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        if let Some(error) = first_error {
            return Err(error.into());
        }
        Ok(())
    }
}

#[cfg(test)]
fn chunk_service(index: u8) -> String {
    format!("{CHUNK_PREFIX}{index}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_store_is_empty(store: &TokenStore) {
        assert!(store.credentials.read(HEADER_SERVICE).unwrap().is_none());
        assert!(store.credentials.read(SERVICE).unwrap().is_none());
        for index in 0..MAX_CHUNKS {
            assert!(
                store
                    .credentials
                    .read(&chunk_service(index))
                    .unwrap()
                    .is_none(),
                "chunk {index} survived deletion"
            );
        }
    }

    #[test]
    fn concurrent_saves_and_loads_never_see_a_mixed_record() {
        // Two backends (two Android activities in one process) save different multi-chunk
        // tokens over each other while a third thread reads: every read is one whole token.
        let store = TokenStore::in_memory();
        let a = "a".repeat(CHUNK_SIZE * 3);
        let b = "b".repeat(CHUNK_SIZE * 3);
        store
            .save(&SessionToken::new(a.clone()))
            .expect("first save");
        let (a, b) = (a.as_str(), b.as_str());
        std::thread::scope(|scope| {
            for token in [a, b] {
                let store = store.clone();
                scope.spawn(move || {
                    for _ in 0..200 {
                        store.save(&SessionToken::new(token)).expect("save");
                    }
                });
            }
            let store = store.clone();
            scope.spawn(move || {
                for _ in 0..400 {
                    let loaded = store.load().expect("a whole record").expect("a token");
                    let secret = loaded.expose_secret();
                    assert!(secret == a || secret == b, "a mixed record was read");
                }
            });
        });
    }

    #[test]
    fn memory_store_roundtrips_and_deletes_without_touching_the_os() {
        let store = TokenStore::in_memory();
        let expiry = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let token = SessionToken::with_refresh_expiry("test-only-opaque-secret", Some(expiry));
        assert!(store.load().unwrap().is_none());
        store.save(&token).unwrap();
        assert_eq!(store.load().unwrap(), Some(token));
        store.delete().unwrap();
        assert_store_is_empty(&store);
    }

    #[test]
    fn token_debug_is_redacted() {
        let token = SessionToken::new("never-print-this-test-secret");
        let debug = format!("{token:?}");
        assert!(debug.contains("redacted"));
        assert!(!debug.contains("never-print-this-test-secret"));
        assert_eq!(token.expose_secret(), "never-print-this-test-secret");
    }

    #[test]
    fn a_known_expiry_is_roundtripped_as_unix_seconds() {
        let store = TokenStore::in_memory();
        let expiry = UNIX_EPOCH + Duration::from_secs(1_900_000_123);
        store
            .save(&SessionToken::with_refresh_expiry(
                "test-refresh",
                Some(expiry),
            ))
            .unwrap();
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(loaded.refresh_expires_at(), Some(expiry));
        assert!(!loaded.is_expired());
        assert!(SessionToken::with_refresh_expiry("old", Some(UNIX_EPOCH)).is_expired());
    }

    #[test]
    fn six_kilobyte_token_roundtrips_in_bounded_chunks_and_cleans_up_overwrites() {
        let store = TokenStore::in_memory();
        let long_secret = "x".repeat(6_000);
        let token = SessionToken::new(long_secret.clone());
        let legacy_single = serde_json::to_vec(&StoredSession {
            version: STORAGE_VERSION,
            refresh_token: SecretString::new(long_secret),
            refresh_token_expires_at: None,
        })
        .unwrap();
        assert!(legacy_single.len() > WINDOWS_CREDENTIAL_BLOB_LIMIT);
        assert_eq!(2_561, WINDOWS_CREDENTIAL_BLOB_LIMIT + 1);

        store.save(&token).unwrap();
        for index in 0..3 {
            let chunk = store
                .credentials
                .read(&chunk_service(index))
                .unwrap()
                .unwrap();
            assert!(chunk.secret().len() <= WINDOWS_CREDENTIAL_BLOB_LIMIT);
        }
        assert_eq!(store.load().unwrap(), Some(token));

        let shorter = SessionToken::new("short-refresh");
        store.save(&shorter).unwrap();
        assert_eq!(store.load().unwrap(), Some(shorter));
        for index in 1..MAX_CHUNKS {
            assert!(
                store
                    .credentials
                    .read(&chunk_service(index))
                    .unwrap()
                    .is_none(),
                "stale chunk {index} survived overwrite"
            );
        }
        store.delete().unwrap();
        assert_store_is_empty(&store);
    }

    #[test]
    fn mixed_or_corrupt_chunks_fail_checksum_verification() {
        let store = TokenStore::in_memory();
        store.save(&SessionToken::new("y".repeat(6_000))).unwrap();
        store
            .credentials
            .write(&chunk_service(0), ACCOUNT, b"mixed-generation")
            .unwrap();
        assert!(matches!(store.load(), Err(TokenStoreError::InvalidFormat)));
        store.delete().unwrap();
        assert_store_is_empty(&store);
    }

    #[test]
    fn legacy_single_record_still_loads() {
        let store = TokenStore::in_memory();
        let expiry = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let stored = StoredSession {
            version: STORAGE_VERSION,
            refresh_token: SecretString::new("legacy-refresh"),
            refresh_token_expires_at: Some(2_000_000_000),
        };
        store
            .credentials
            .write(SERVICE, ACCOUNT, &serde_json::to_vec(&stored).unwrap())
            .unwrap();
        assert_eq!(
            store.load().unwrap(),
            Some(SessionToken::with_refresh_expiry(
                "legacy-refresh",
                Some(expiry)
            ))
        );
    }

    #[test]
    fn diagnostics_contain_a_kind_but_no_secret_or_os_detail() {
        let error =
            TokenStoreError::Credential(CredentialError::Failed("SENTINEL-OS-DETAIL".to_owned()));
        assert_eq!(error.diagnostic(), "token-store/credential-store-failed");
        assert!(!error.diagnostic().contains("SENTINEL-OS-DETAIL"));
    }

    #[test]
    fn session_and_microsoft_credentials_do_not_overlap() {
        let session = TokenStore::in_memory();
        let microsoft = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        session
            .save(&SessionToken::new("session-side-secret"))
            .unwrap();
        microsoft
            .save(&SessionToken::new("microsoft-side-secret"))
            .unwrap();
        assert_eq!(
            session.load().unwrap().unwrap().expose_secret(),
            "session-side-secret"
        );
        assert_eq!(
            microsoft.load().unwrap().unwrap().expose_secret(),
            "microsoft-side-secret"
        );
        // Deleting one account's credential never touches the other's.
        microsoft.delete().unwrap();
        assert!(microsoft.load().unwrap().is_none());
        assert_eq!(
            session.load().unwrap().unwrap().expose_secret(),
            "session-side-secret"
        );
        session.delete().unwrap();
        assert!(session.load().unwrap().is_none());
    }

    #[test]
    fn microsoft_chunks_stay_within_the_windows_blob_limit() {
        let store = TokenStore::in_memory_for(TokenNamespace::Microsoft);
        let long_secret = "m".repeat(6_000);
        store.save(&SessionToken::new(long_secret)).unwrap();
        for index in 0..3 {
            let chunk = store
                .credentials
                .read(&TokenNamespace::Microsoft.chunk_service(index))
                .unwrap()
                .unwrap();
            assert!(chunk.secret().len() <= WINDOWS_CREDENTIAL_BLOB_LIMIT);
        }
        store.delete().unwrap();
    }
}
