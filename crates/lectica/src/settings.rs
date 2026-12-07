//! User preferences. Persisted as `settings.toml` in the OS config directory
//! (`%APPDATA%\lectica\` on Windows, `~/.config/lectica/` on Linux and macOS).
//!
//! This struct is the shared contract between the settings UI and the platform/backend layer:
//! the UI flips fields, the backend persists them and applies side effects (autostart
//! registration, notification muting). Unknown or missing keys fall back to defaults.

use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::Path;

/// Load preferences without letting a missing or damaged file prevent startup.
pub fn load(path: &Path) -> Settings {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Settings::default(),
        Err(error) => {
            tracing::warn!(kind = ?error.kind(), "settings could not be read; using defaults");
            return Settings::default();
        }
    };
    match toml::from_str(&text) {
        Ok(settings) => settings,
        Err(error) => {
            tracing::warn!(%error, "settings could not be parsed; using defaults");
            Settings::default()
        }
    }
}

/// Atomically replace the settings file through a same-directory temporary file.
pub fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    let text = toml::to_string_pretty(settings).map_err(io::Error::other)?;
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "settings path has no parent")
    })?;
    std::fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(text.as_bytes())?;
    temporary.as_file().sync_all()?;
    let _file = temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Suppress OS notifications. Changes are still recorded in the change log.
    pub notifications_paused: bool,
    /// Start Lectica when the user logs in. Opt-in: off until the user turns it on.
    pub start_with_os: bool,
    /// Sidebar collapsed to the 56 px icon rail.
    pub sidebar_collapsed: bool,
    /// Schedule opens in week view (`true`) or day view (`false`); remembered between launches.
    pub week_view: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notifications_paused: false,
            start_with_os: false,
            sidebar_collapsed: false,
            week_view: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lectica-settings-test-{}-{sequence}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn settings(&self) -> PathBuf {
            self.0.join("settings.toml")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let dir = TestDir::new();
        let path = dir.settings();
        assert_eq!(load(&path), Settings::default());
        std::fs::write(&path, "notifications_paused = definitely-not-a-bool").unwrap();
        assert_eq!(load(&path), Settings::default());
    }

    #[test]
    fn save_is_a_toml_roundtrip_and_replaces_an_existing_file() {
        let dir = TestDir::new();
        let path = dir.settings();
        let settings = Settings {
            notifications_paused: true,
            start_with_os: true,
            sidebar_collapsed: true,
            week_view: false,
        };
        save(&path, &settings).unwrap();
        assert_eq!(load(&path), settings);
        save(&path, &Settings::default()).unwrap();
        assert_eq!(load(&path), Settings::default());
        assert!(std::fs::read_dir(Path::new(&dir.0)).unwrap().all(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("settings.toml")
        }));
    }

    #[test]
    fn missing_keys_use_defaults_and_unknown_keys_are_ignored() {
        let dir = TestDir::new();
        let path = dir.settings();
        std::fs::write(&path, "week_view = false\nfuture_setting = 42\n").unwrap();
        let loaded = load(&path);
        assert!(!loaded.week_view);
        assert!(!loaded.notifications_paused);
        assert!(!loaded.start_with_os);
    }
}
