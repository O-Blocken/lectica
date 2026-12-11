//! Snapshot tests of the accessibility tree (`insta`): text, roles, keys and states of the key
//! headless scenes in English and in Arabic (right to left), without any pixel position, so
//! moving or restyling a view never changes them.
//!
//! They do change when the structure or the wording of a view changes, when a catalog
//! language is added or removed (the `settings` trees list every language), and on a
//! release: the two `settings` trees print the version label, so a version bump has to
//! re-accept them (see `docs/RELEASING.md`).
//!
//! Review an intended change with `cargo insta review` (or accept it with
//! `cargo insta accept`) and commit the updated `.snap` files.

use super::a11y_tests::runtime_sized_in;
use crate::app::App;
use crate::scenes;
use crate::settings::LanguagePref;
use serde_json::Value;
use std::fmt::Write as _;

const DESKTOP: (f32, f32) = (1100.0, 720.0);
const PHONE: (f32, f32) = (412.0, 915.0);

/// One line per node, indented by depth: `role "name" #key = value [states]`. Bounds, actions
/// and every other layout-dependent field are left out.
fn outline(node: &Value, depth: usize, out: &mut String) {
    let text = |field: &str| node.get(field).and_then(Value::as_str).unwrap_or("");
    let _ = write!(out, "{:indent$}{}", "", text("role"), indent = depth * 2);
    if !text("name").is_empty() {
        let _ = write!(out, " {:?}", text("name"));
    }
    if !text("key").is_empty() {
        let _ = write!(out, " #{}", text("key"));
    }
    if !text("value").is_empty() {
        let _ = write!(out, " = {:?}", text("value"));
    }
    if let Some(level) = node.get("level").and_then(Value::as_u64) {
        let _ = write!(out, " level={level}");
    }
    let states: Vec<&str> = node
        .get("states")
        .and_then(Value::as_array)
        .map(|s| s.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !states.is_empty() {
        let _ = write!(out, " [{}]", states.join(", "));
    }
    out.push('\n');
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            outline(child, depth + 1, out);
        }
    }
}

fn tree(language: LanguagePref, scene: fn(&mut App), size: (f32, f32)) -> String {
    let rt = runtime_sized_in(language, scene, size);
    let mut out = String::new();
    outline(&rt.accessibility_json(), 0, &mut out);
    out
}

macro_rules! snapshot_scene {
    ($name:ident, $language:expr, $scene:path, $size:expr) => {
        #[test]
        fn $name() {
            insta::assert_snapshot!(tree($language, $scene, $size));
        }
    };
}

snapshot_scene!(week_en, LanguagePref::English, scenes::week, DESKTOP);
snapshot_scene!(week_ar, LanguagePref::Arabic, scenes::week, DESKTOP);
snapshot_scene!(day_en, LanguagePref::English, scenes::day, DESKTOP);
snapshot_scene!(day_ar, LanguagePref::Arabic, scenes::day, DESKTOP);
snapshot_scene!(changes_en, LanguagePref::English, scenes::changes, DESKTOP);
snapshot_scene!(changes_ar, LanguagePref::Arabic, scenes::changes, DESKTOP);
snapshot_scene!(
    settings_en,
    LanguagePref::English,
    scenes::settings,
    DESKTOP
);
snapshot_scene!(settings_ar, LanguagePref::Arabic, scenes::settings, DESKTOP);
snapshot_scene!(
    phone_day_en,
    LanguagePref::English,
    scenes::phone_day,
    PHONE
);
snapshot_scene!(phone_day_ar, LanguagePref::Arabic, scenes::phone_day, PHONE);
snapshot_scene!(
    dashboard_en,
    LanguagePref::English,
    scenes::dashboard,
    DESKTOP
);
snapshot_scene!(
    dashboard_ar,
    LanguagePref::Arabic,
    scenes::dashboard,
    DESKTOP
);
snapshot_scene!(logout_en, LanguagePref::English, scenes::logout, DESKTOP);
snapshot_scene!(
    phone_more_en,
    LanguagePref::English,
    scenes::phone_more,
    PHONE
);
snapshot_scene!(
    phone_more_ar,
    LanguagePref::Arabic,
    scenes::phone_more,
    PHONE
);
