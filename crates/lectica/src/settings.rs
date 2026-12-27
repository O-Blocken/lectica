//! User preferences. Persisted as `settings.toml` in the OS config directory
//! (`%APPDATA%\lectica\` on Windows, `~/.config/lectica/` on Linux and macOS).
//!
//! This struct is the shared contract between the settings UI and the platform/backend layer:
//! the UI flips fields, the backend persists them and applies side effects (autostart
//! registration, notification muting). Unknown or missing keys fall back to defaults.

use crate::ui::theme::ThemeMode;
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

/// Preferences and non-secret session identity shared with the real backend source.
pub type SharedSettings = Arc<Mutex<Settings>>;

pub fn shared(settings: Settings) -> SharedSettings {
    Arc::new(Mutex::new(settings))
}

/// The settings, locked. `parking_lot`'s mutex does not poison, so a backend component that
/// panicked while holding it never locks the others out.
pub fn lock(settings: &SharedSettings) -> MutexGuard<'_, Settings> {
    settings.lock()
}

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
    /// Remind about open hand-ins and homework the evening before and a few hours before.
    pub notify_deadlines: bool,
    /// Notify when a new grade is published.
    pub notify_grades: bool,
    /// Spell the grade out in its notification. Off by default so a lock screen never shows it.
    pub notify_grade_values: bool,
    /// Sunday-evening summary of the coming week.
    pub notify_weekly: bool,
    /// Start Lectica when the user logs in. Opt-in: off until the user turns it on.
    pub start_with_os: bool,
    /// Draw the window with Rune's CPU renderer instead of the GPU (desktop only; the setting is
    /// hidden on Android). Read once at launch, so a change applies on the next start.
    pub software_renderer: bool,
    /// Sidebar collapsed to the 56 px icon rail.
    pub sidebar_collapsed: bool,
    /// Schedule opens in week view (`true`) or day view (`false`); remembered between launches.
    pub week_view: bool,
    /// Interface language: follow the OS, or one of the catalog locales. Older settings files
    /// without this key load as [`LanguagePref::System`].
    pub language: LanguagePref,
    /// Light or dark palette, or follow the OS appearance. Older settings files without this key
    /// load as [`ThemePref::System`].
    pub theme: ThemePref,
    /// Ask for the fingerprint, face or device credential before showing a saved session
    /// (Android only; the setting is hidden elsewhere). Off until the user turns it on.
    pub biometric_lock: bool,
    /// Let an AI assistant on this computer read the cached schedule, assignments and homework
    /// through `lectica-mcp` (desktop only). Off until the user turns it on. `lectica-mcp` reads
    /// the three `ai_*` keys from the settings file by name.
    pub ai_access: bool,
    /// Also let it read absence. Only counts together with `ai_access`.
    pub ai_absence: bool,
    /// Also let it read grades. Only counts together with `ai_access`.
    pub ai_grades: bool,
    /// Non-secret Studica school selection. Refresh tokens never belong in this file.
    pub school_code: Option<String>,
    /// Non-secret student schedule entity ID, verified through StudentProfileForStudent.
    pub student_entity_id: Option<String>,
}

/// The colour scheme (DESIGN §2). `System` follows the OS's light/dark setting, which on Android
/// follows the device's dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePref {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "light")]
    Light,
}

impl ThemePref {
    pub const ALL: [ThemePref; 3] = [ThemePref::System, ThemePref::Dark, ThemePref::Light];

    /// The palette to draw, given whether the OS currently prefers dark.
    pub fn resolve(self, system_dark: bool) -> ThemeMode {
        match self {
            ThemePref::System if system_dark => ThemeMode::Dark,
            ThemePref::System => ThemeMode::Light,
            ThemePref::Dark => ThemeMode::Dark,
            ThemePref::Light => ThemeMode::Light,
        }
    }

    /// The suffix of the option's UI key (`settings/theme/<id>`).
    pub fn id(self) -> &'static str {
        match self {
            ThemePref::System => "system",
            ThemePref::Dark => "dark",
            ThemePref::Light => "light",
        }
    }
}

/// The interface language (DESIGN §2a). `System` follows the OS's preferred languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LanguagePref {
    /// Negotiate the OS's preferred languages against the catalog locales.
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "da")]
    Danish,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ar")]
    Arabic,
    #[serde(rename = "uk")]
    Ukrainian,
    #[serde(rename = "tr")]
    Turkish,
    #[serde(rename = "pl")]
    Polish,
    #[serde(rename = "so")]
    Somali,
    #[serde(rename = "ur")]
    Urdu,
    #[serde(rename = "fa")]
    Persian,
    #[serde(rename = "kl")]
    Greenlandic,
    #[serde(rename = "fo")]
    Faroese,
}

impl LanguagePref {
    /// Every explicit language, in no particular order (the picker follows `locales.json`).
    pub const LANGUAGES: [LanguagePref; 11] = [
        LanguagePref::Danish,
        LanguagePref::English,
        LanguagePref::Arabic,
        LanguagePref::Ukrainian,
        LanguagePref::Turkish,
        LanguagePref::Polish,
        LanguagePref::Somali,
        LanguagePref::Urdu,
        LanguagePref::Persian,
        LanguagePref::Greenlandic,
        LanguagePref::Faroese,
    ];

    /// The catalog locale id (`locales.json`) this preference picks; `None` for `System`.
    pub fn id(self) -> Option<&'static str> {
        Some(match self {
            LanguagePref::System => return None,
            LanguagePref::Danish => "da",
            LanguagePref::English => "en",
            LanguagePref::Arabic => "ar",
            LanguagePref::Ukrainian => "uk",
            LanguagePref::Turkish => "tr",
            LanguagePref::Polish => "pl",
            LanguagePref::Somali => "so",
            LanguagePref::Urdu => "ur",
            LanguagePref::Persian => "fa",
            LanguagePref::Greenlandic => "kl",
            LanguagePref::Faroese => "fo",
        })
    }

    /// The preference for catalog locale `id`.
    pub fn from_id(id: &str) -> Option<LanguagePref> {
        LanguagePref::LANGUAGES
            .into_iter()
            .find(|pref| pref.id() == Some(id))
    }
}

impl Settings {
    pub fn clear_session_identity(&mut self) {
        self.school_code = None;
        self.student_entity_id = None;
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notifications_paused: false,
            notify_deadlines: true,
            notify_grades: true,
            notify_grade_values: false,
            notify_weekly: true,
            start_with_os: false,
            software_renderer: false,
            sidebar_collapsed: false,
            // A phone is too narrow for five day columns: Android opens in Day view.
            week_view: !cfg!(target_os = "android"),
            language: LanguagePref::System,
            theme: ThemePref::System,
            biometric_lock: false,
            ai_access: false,
            ai_absence: false,
            ai_grades: false,
            school_code: None,
            student_entity_id: None,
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
            notify_deadlines: false,
            notify_grades: false,
            notify_grade_values: true,
            notify_weekly: false,
            start_with_os: true,
            software_renderer: true,
            sidebar_collapsed: true,
            week_view: false,
            language: LanguagePref::Danish,
            theme: ThemePref::Light,
            biometric_lock: true,
            ai_access: true,
            ai_absence: true,
            ai_grades: true,
            school_code: Some("<school-code>".to_owned()),
            student_entity_id: Some("00000000-0000-4000-8000-000000000001".to_owned()),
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
        assert!(!loaded.software_renderer, "the GPU stays the default");
    }

    /// `lectica-mcp` reads the settings file and the cache on its own, by key and file name.
    #[test]
    fn the_mcp_server_reads_the_switches_and_paths_this_app_writes() {
        use lectica_mcp::access::{Access, Paths};

        let dir = TestDir::new();
        let path = dir.settings();
        assert_eq!(Access::load(&path), Access::default());
        save(&path, &Settings::default()).unwrap();
        assert_eq!(Access::load(&path), Access::default(), "off by default");
        for (ai_access, ai_absence, ai_grades) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let settings = Settings {
                ai_access,
                ai_absence,
                ai_grades,
                ..Settings::default()
            };
            save(&path, &settings).unwrap();
            let expected = Access {
                enabled: ai_access,
                absence: ai_absence,
                grades: ai_grades,
            };
            assert_eq!(Access::load(&path), expected);
        }

        let app = crate::backend::AppPaths::discover().unwrap();
        for demo in [false, true] {
            let server = Paths::discover(demo).unwrap();
            assert_eq!(server.cache_db, app.cache_path(demo));
            assert_eq!(server.settings_toml, app.settings_toml);
            let marker = (!demo).then(|| app.signed_out_marker.clone());
            assert_eq!(server.signed_out_marker, marker);
        }
    }

    #[test]
    fn new_notification_settings_default_to_on_with_grade_values_hidden() {
        let dir = TestDir::new();
        let path = dir.settings();
        std::fs::write(&path, "week_view = false\n").unwrap();
        let loaded = load(&path);
        assert!(loaded.notify_deadlines && loaded.notify_grades && loaded.notify_weekly);
        assert!(!loaded.notify_grade_values);
    }

    #[test]
    fn language_round_trips_and_older_files_still_load() {
        let dir = TestDir::new();
        let path = dir.settings();
        // A settings file from before the language field loads as System.
        std::fs::write(&path, "week_view = false\nstart_with_os = true\n").unwrap();
        assert_eq!(load(&path).language, LanguagePref::System);

        for (pref, toml_value) in [
            (LanguagePref::System, "system"),
            (LanguagePref::Danish, "da"),
            (LanguagePref::English, "en"),
            (LanguagePref::Arabic, "ar"),
            (LanguagePref::Ukrainian, "uk"),
            (LanguagePref::Turkish, "tr"),
            (LanguagePref::Polish, "pl"),
            (LanguagePref::Somali, "so"),
            (LanguagePref::Urdu, "ur"),
            (LanguagePref::Persian, "fa"),
            (LanguagePref::Greenlandic, "kl"),
            (LanguagePref::Faroese, "fo"),
        ] {
            let settings = Settings {
                language: pref,
                ..Settings::default()
            };
            save(&path, &settings).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(
                text.contains(&format!("language = \"{toml_value}\"")),
                "{pref:?} persisted as {toml_value}: {text}"
            );
            assert_eq!(load(&path), settings);
        }
    }

    #[test]
    fn theme_round_trips_and_older_files_load_as_system() {
        let dir = TestDir::new();
        let path = dir.settings();
        std::fs::write(&path, "week_view = false\nlanguage = \"da\"\n").unwrap();
        assert_eq!(load(&path).theme, ThemePref::System);
        for (pref, value) in [
            (ThemePref::System, "system"),
            (ThemePref::Dark, "dark"),
            (ThemePref::Light, "light"),
        ] {
            let settings = Settings {
                theme: pref,
                ..Settings::default()
            };
            save(&path, &settings).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains(&format!("theme = \"{value}\"")), "{text}");
            assert_eq!(load(&path), settings);
        }
        // An unknown value falls back to the defaults like any damaged file.
        std::fs::write(&path, "theme = \"sepia\"\n").unwrap();
        assert_eq!(load(&path), Settings::default());
    }

    #[test]
    fn the_preference_resolves_against_the_os() {
        assert_eq!(ThemePref::System.resolve(true), ThemeMode::Dark);
        assert_eq!(ThemePref::System.resolve(false), ThemeMode::Light);
        assert_eq!(ThemePref::Dark.resolve(false), ThemeMode::Dark);
        assert_eq!(ThemePref::Light.resolve(true), ThemeMode::Light);
    }
}
