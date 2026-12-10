//! Android credential storage for [`TokenStore`](crate::platform::keyring::TokenStore).
//!
//! Rune's credential API has no Android backend, so the token store uses
//! `android-native-keyring-store` here: secrets are AES-GCM encrypted with a key that lives in the
//! Android Keystore and never leaves it, and the ciphertext sits in the app's private
//! `SharedPreferences`. The store does not require user authentication per read, because the
//! background sync job has to refresh the session while nobody is looking at the phone; the
//! biometric lock (`super::biometric`) guards the UI instead.
//!
//! It mirrors the three calls `TokenStore` makes on Rune's `Credentials` (read by service, write,
//! delete) and maps every failure onto Rune's `CredentialError`, so the chunking, checksum and
//! redaction logic above it is shared with desktop. Error values carry categories only: never a
//! secret, a service name or Keystore text.

use android_native_keyring_store::Store;
use keyring_core::{CredentialStore, Entry, Error};
use rune::credentials::CredentialError;
use std::fmt;
use std::sync::{Arc, OnceLock};

/// keyring-core keys entries by (service, user). `TokenStore` reads by service alone, like Rune's
/// API, so every entry uses this one user name.
const USER: &str = "lectica";

#[derive(Clone)]
pub(crate) struct AndroidCredentials {
    store: Arc<CredentialStore>,
}

impl fmt::Debug for AndroidCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AndroidCredentials")
    }
}

impl AndroidCredentials {
    /// The process-wide Keystore-backed store. `ndk-context` must be initialised first, which
    /// `LecticaNative.initialize` does before any Rust code runs.
    pub(crate) fn system() -> Result<Self, CredentialError> {
        static STORE: OnceLock<Result<Arc<CredentialStore>, String>> = OnceLock::new();
        let store = STORE.get_or_init(|| {
            Store::new()
                .map(|store| store as Arc<CredentialStore>)
                .map_err(|error| category(&error).to_owned())
        });
        match store {
            Ok(store) => Ok(Self {
                store: store.clone(),
            }),
            Err(category) => {
                tracing::warn!(category, "android credential store unavailable");
                Err(CredentialError::Failed(format!("keystore/{category}")))
            }
        }
    }

    fn entry(&self, service: &str) -> Result<Entry, CredentialError> {
        if service.is_empty() {
            return Err(CredentialError::Empty);
        }
        Entry::new_in_store(&self.store, service, USER).map_err(map_error)
    }

    pub(crate) fn write(&self, service: &str, secret: &[u8]) -> Result<(), CredentialError> {
        self.entry(service)?.set_secret(secret).map_err(map_error)
    }

    pub(crate) fn read(&self, service: &str) -> Result<Option<Vec<u8>>, CredentialError> {
        match self.entry(service)?.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(map_error(error)),
        }
    }

    pub(crate) fn delete(&self, service: &str) -> Result<(), CredentialError> {
        match self.entry(service)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(map_error(error)),
        }
    }
}

fn map_error(error: Error) -> CredentialError {
    match error {
        Error::NoStorageAccess(_) => CredentialError::Denied,
        Error::TooLong(..) | Error::Invalid(..) => CredentialError::Invalid,
        other => CredentialError::Failed(format!("keystore/{}", category(&other))),
    }
}

/// A value-free name for an error: keyring-core's `Display` may quote attribute values.
fn category(error: &Error) -> &'static str {
    match error {
        Error::PlatformFailure(_) => "platform-failure",
        Error::NoStorageAccess(_) => "no-storage-access",
        Error::NoEntry => "no-entry",
        Error::BadEncoding(_) => "bad-encoding",
        Error::BadDataFormat(..) => "bad-data-format",
        Error::BadStoreFormat(_) => "bad-store-format",
        Error::TooLong(..) => "too-long",
        Error::Invalid(..) => "invalid",
        Error::Ambiguous(_) => "ambiguous",
        _ => "other",
    }
}
