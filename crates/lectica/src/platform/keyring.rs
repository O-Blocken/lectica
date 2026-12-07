//! Native credential storage for the opaque Studica session token.
//!
//! Rune's credential API is used instead of another OS-specific backend: it covers Credential
//! Manager, Keychain and Secret Service, redacts stored credentials, and offers isolated memory
//! stores for tests. Every operation blocks and belongs on the backend thread.

#![expect(
    dead_code,
    reason = "save/load are the typed seam for the upcoming real login; sign-out already uses delete"
)]

use rune::credentials::{CredentialError, Credentials};
use std::fmt;

const SERVICE: &str = "lectica";
const ACCOUNT: &str = "session";

/// An opaque session secret whose debug representation cannot disclose it.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken(String);

impl SessionToken {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// Explicit escape hatch for the future HTTP authentication adapter.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

#[derive(Debug)]
pub enum TokenStoreError {
    Credential(CredentialError),
    InvalidEncoding,
}

impl fmt::Display for TokenStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Credential(error) => write!(f, "{error}"),
            Self::InvalidEncoding => f.write_str("stored session token is not valid UTF-8"),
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
        self.credentials
            .write(SERVICE, ACCOUNT, token.0.as_bytes())?;
        Ok(())
    }

    pub fn load(&self) -> Result<Option<SessionToken>, TokenStoreError> {
        let Some(credential) = self.credentials.read(SERVICE)? else {
            return Ok(None);
        };
        let secret = String::from_utf8(credential.secret().to_vec())
            .map_err(|_| TokenStoreError::InvalidEncoding)?;
        Ok(Some(SessionToken(secret)))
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
        let token = SessionToken::new("test-only-opaque-secret");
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
}
