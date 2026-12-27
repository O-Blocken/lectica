//! What the student allows an assistant to read, and the cache it is read from.
//!
//! Every call goes through [`Reader::open`], which reads the settings and the sign-out marker
//! again: a switch turned off in Lectica applies to the next question, without a restart.

use std::io;
use std::path::{Path, PathBuf};

use jiff::civil::DateTime;
use serde::Deserialize;
use studica_core::{Cache, CoreError};
use thiserror::Error;

/// The switches under Settings > AI assistants. The keys are fields of the app's `Settings`; a
/// test in `crates/lectica` keeps the two in step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Access {
    /// Schedule, changes, exams, school events, assignments and homework.
    #[serde(rename = "ai_access")]
    pub enabled: bool,
    #[serde(rename = "ai_absence")]
    pub absence: bool,
    #[serde(rename = "ai_grades")]
    pub grades: bool,
}

impl Access {
    /// A missing, unreadable or damaged file grants nothing.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }
}

/// Where the app keeps its files (`AppPaths` in `crates/lectica`, checked by the same test).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub cache_db: PathBuf,
    pub settings_toml: PathBuf,
    /// Present while the student is signed out. `None` in demo mode, which has no session.
    pub signed_out_marker: Option<PathBuf>,
}

impl Paths {
    /// The current user's Lectica files; `demo` picks the demo cache.
    pub fn discover(demo: bool) -> io::Result<Self> {
        let missing = || io::Error::other("the OS storage directories are unavailable");
        let project = directories::ProjectDirs::from("", "", "lectica").ok_or_else(missing)?;
        let config = if cfg!(target_os = "windows") {
            let base = directories::BaseDirs::new().ok_or_else(missing)?;
            base.config_dir().join("lectica")
        } else {
            project.config_dir().to_path_buf()
        };
        let data = project.data_local_dir();
        Ok(Self {
            cache_db: data.join(if demo { "cache-demo.db" } else { "cache.db" }),
            settings_toml: config.join("settings.toml"),
            signed_out_marker: (!demo).then(|| data.join("signed-out")),
        })
    }
}

/// Why a question could not be answered. The text reaches the assistant, so it says what the
/// student can do and never carries a path or a cached value.
#[derive(Debug, Error)]
pub enum ReadError {
    #[error(
        "AI access is turned off. The student can turn it on in Lectica under Settings > AI assistants."
    )]
    Disabled,
    #[error(
        "Access to {0} is turned off. The student can turn it on in Lectica under Settings > AI assistants."
    )]
    CategoryDisabled(&'static str),
    #[error("Lectica is signed out. The student has to sign in there first.")]
    SignedOut,
    #[error("Lectica has not synced anything yet. The student has to open it and sign in first.")]
    NoData,
    #[error("Lectica and this server are different versions. Update both, then open Lectica once.")]
    VersionMismatch,
    #[error("Lectica's local data could not be read. Try again in a moment.")]
    Unreadable,
    #[error("{0}")]
    InvalidArgument(&'static str),
}

impl From<CoreError> for ReadError {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::UnsupportedSchemaVersion { .. }
            | CoreError::OutdatedSchemaVersion { .. } => Self::VersionMismatch,
            // The source error can quote cached content, so it is dropped here.
            _ => Self::Unreadable,
        }
    }
}

/// One question's view of the cache: opened, read and closed again.
pub struct Reader {
    pub access: Access,
    pub cache: Cache,
    pub last_sync: DateTime,
}

impl Reader {
    pub fn open(paths: &Paths) -> Result<Self, ReadError> {
        let access = Access::load(&paths.settings_toml);
        if !access.enabled {
            return Err(ReadError::Disabled);
        }
        if let Some(marker) = &paths.signed_out_marker {
            match marker.try_exists() {
                Ok(false) => {}
                Ok(true) => return Err(ReadError::SignedOut),
                Err(_) => return Err(ReadError::Unreadable),
            }
        }
        if !paths.cache_db.exists() {
            return Err(ReadError::NoData);
        }
        let cache = Cache::open_read_only(&paths.cache_db)?;
        let last_sync = cache.last_successful_sync()?.ok_or(ReadError::NoData)?;
        Ok(Self {
            access,
            cache,
            last_sync,
        })
    }
}
