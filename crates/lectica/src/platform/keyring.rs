//! Native credential storage for the Studica OAuth refresh token.
//!
//! Rune's credential API is used instead of another OS-specific backend: it covers Credential
//! Manager, Keychain and Secret Service, redacts stored credentials, and offers isolated memory
//! stores for tests. Every operation blocks and belongs on the backend thread.

use rune::credentials::{CredentialError, Credentials};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SERVICE: &str = "lectica";
const ACCOUNT: &str = "session";
const STORAGE_VERSION: u8 = 1;

/// An opaque refresh secret and its optional absolute expiry. Debug never discloses either value.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken {
    secret: String,
    refresh_expires_at: Option<SystemTime>,
}

impl SessionToken {
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into(),
            refresh_expires_at: None,
        }
    }

    pub fn with_refresh_expiry(
        secret: impl Into<String>,
        refresh_expires_at: Option<SystemTime>,
    ) -> Self {
        Self {
            secret: secret.into(),
            refresh_expires_at,
        }
    }

    /// Explicit escape hatch for the OAuth refresh form. Never log this value.
    pub fn expose_secret(&self) -> &str {
        &self.secret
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

#[derive(Serialize, Deserialize)]
struct StoredSession {
    version: u8,
    refresh_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token_expires_at: Option<u64>,
}

#[derive(Debug)]
pub enum TokenStoreError {
    Credential(CredentialError),
    InvalidEncoding,
    InvalidFormat,
}

impl fmt::Display for TokenStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Credential(error) => write!(f, "{error}"),
            Self::InvalidEncoding => f.write_str("stored session token is not valid UTF-8"),
            Self::InvalidFormat => f.write_str("stored session token has an invalid format"),
        }
    }
}

impl std::error::Error for TokenStoreError {}

impl From<CredentialError> for TokenStoreError {
    fn from(error: CredentialError) -> Self {
        Self::Credential(error)
    }
}

/// The one credential Lectica persists. No token is ever written to SQLite or settings.toml.
#[derive(Clone, Debug)]
pub struct TokenStore {
    credentials: Credentials,
}

impl TokenStore {
    pub fn system() -> Self {
        Self {
            credentials: Credentials::system(),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            credentials: Credentials::memory(),
        }
    }

    pub fn save(&self, token: &SessionToken) -> Result<(), TokenStoreError> {
        let expires_at = token
            .refresh_expires_at
            .and_then(|expiry| expiry.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs());
        let stored = StoredSession {
            version: STORAGE_VERSION,
            refresh_token: token.secret.clone(),
            refresh_token_expires_at: expires_at,
        };
        let encoded = serde_json::to_vec(&stored).map_err(|_| TokenStoreError::InvalidFormat)?;
        self.credentials.write(SERVICE, ACCOUNT, &encoded)?;
        Ok(())
    }

    pub fn load(&self) -> Result<Option<SessionToken>, TokenStoreError> {
        let Some(credential) = self.credentials.read(SERVICE)? else {
            return Ok(None);
        };
        let secret = String::from_utf8(credential.secret().to_vec())
            .map_err(|_| TokenStoreError::InvalidEncoding)?;
        if !secret.trim_start().starts_with('{') {
            // Compatibility with the opaque token seam used before refresh expiry was persisted.
            return Ok(Some(SessionToken::new(secret)));
        }
        let stored: StoredSession =
            serde_json::from_str(&secret).map_err(|_| TokenStoreError::InvalidFormat)?;
        if stored.version != STORAGE_VERSION || stored.refresh_token.is_empty() {
            return Err(TokenStoreError::InvalidFormat);
        }
        let refresh_expires_at = stored
            .refresh_token_expires_at
            .and_then(|seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)));
        Ok(Some(SessionToken::with_refresh_expiry(
            stored.refresh_token,
            refresh_expires_at,
        )))
    }

    pub fn delete(&self) -> Result<(), TokenStoreError> {
        self.credentials.delete(SERVICE)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrips_and_deletes_without_touching_the_os() {
        let store = TokenStore::in_memory();
        let expiry = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let token = SessionToken::with_refresh_expiry("test-only-opaque-secret", Some(expiry));
        assert!(store.load().unwrap().is_none());
        store.save(&token).unwrap();
        assert_eq!(store.load().unwrap(), Some(token));
        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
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
}
