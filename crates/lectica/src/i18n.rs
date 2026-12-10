//! Message catalogs (`rune-i18n`): every user-facing string of the app lives in one flat JSON
//! file per language under `i18n/app/`, compiled by `build.rs` into an embedded catalog with
//! `include_str!` blobs — lookups cost an index, nothing parses at launch.
//!
//! - **Keys resolve at compile time.** [`k`] and [`p`] hold the constants; a key name that is
//!   not in the catalog fails the build (generated from the source catalog by `build.rs`).
//! - **The app name is never spelled in a catalog messages.** Messages say `{{app}}`; [`fmt`]
//!   fills in [`APP_NAME`], so renaming the product touches exactly one constant here.
//! - **Plurals** use CLDR categories: `count.lesson.one` / `count.lesson.other` (Danish adds
//!   no more categories), picked through [`count`].
//! - **Locale choice**: [`locale_for`] turns a [`LanguagePref`] into a catalog locale —
//!   `System` negotiates the OS's preferred languages (Danish in, Danish out; everything else
//!   falls back to English).
//!
//! **Adding a language** is one more `<id>.json` in `i18n/app/` plus one entry in
//! `i18n/locales.json`. The key constants, the language picker and locale negotiation pick it
//! up from the generated locale list; nothing in the code is language-specific.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/i18n.rs"));
}

use core::fmt::Display;

use jiff::civil::Date;
pub use rune_i18n::{I18n, Key, PluralKey};

use crate::settings::LanguagePref;

/// The product name. Catalog messages say `{{app}}`, never "Lectica".
pub const APP_NAME: &str = "Lectica";

/// Message keys (generated from `i18n/app/en.json`).
pub mod k {
    #![allow(dead_code, missing_docs)]
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

/// CLDR plural bases (generated from `i18n/app/en.json`).
pub mod p {
    #![allow(dead_code, missing_docs)]
    include!(concat!(env!("OUT_DIR"), "/plurals.rs"));
}

/// A fresh translator over the embedded catalog. Each `App` keeps its own instance, so tests
/// render any locale in parallel without touching global state.
pub fn translator() -> I18n {
    I18n::new(&generated::CATALOG)
}

/// A translator at the OS's preferred languages: for OS surfaces built before the app state
/// exists (the tray's first menu).
pub fn system_translator() -> I18n {
    let tr = translator();
    tr.set_locale(locale_for(LanguagePref::System, &tr));
    tr
}

/// The catalog locale `pref` resolves to on `tr`. `System` negotiates the OS's preferred
/// languages; an unknown or unmatched preference falls back to the source locale (English).
pub fn locale_for(pref: LanguagePref, tr: &I18n) -> usize {
    match pref {
        LanguagePref::System => {
            let preferred = rune_i18n::system_languages();
            tr.negotiate(preferred.iter().map(String::as_str))
        }
        LanguagePref::Danish => tr.find_locale("da").unwrap_or(0),
        LanguagePref::English => tr.find_locale("en").unwrap_or(0),
    }
}

/// Most call sites pass at most this many placeholders besides `{{app}}`; the argument list for
/// those lives on the stack, which spares one heap allocation per formatted string (the view
/// formats hundreds per rebuild).
const INLINE_ARGS: usize = 8;

/// `key`'s message with `{{app}}` (and any `args`) filled in.
pub fn fmt(tr: &I18n, key: Key, args: &[(&str, &dyn Display)]) -> String {
    with_app(args, |all| tr.format(key, all))
}

/// Calls `f` with `args` followed by the `{{app}}` placeholder.
fn with_app<R>(args: &[(&str, &dyn Display)], f: impl FnOnce(&[(&str, &dyn Display)]) -> R) -> R {
    if args.len() < INLINE_ARGS {
        let mut all: [(&str, &dyn Display); INLINE_ARGS] = [("app", &APP_NAME); INLINE_ARGS];
        all[..args.len()].copy_from_slice(args);
        f(&all[..=args.len()])
    } else {
        let mut all: Vec<(&str, &dyn Display)> = Vec::with_capacity(args.len() + 1);
        all.extend_from_slice(args);
        all.push(("app", &APP_NAME));
        f(&all)
    }
}

/// `key`'s message with `{{app}}` filled in.
pub fn t(tr: &I18n, key: Key) -> String {
    fmt(tr, key, &[])
}

/// The plural message of `key` for `n` (its CLDR category), with `{{count}}` and `args` filled
/// in.
pub fn count(tr: &I18n, key: PluralKey, n: u64, args: &[(&str, &dyn Display)]) -> String {
    with_app(args, |all| tr.plural_format(key, n, all))
}

/// The name a language picker shows for locale `id` ("Dansk", "English"), in its own language.
pub fn locale_label(tr: &I18n, id: &str) -> &'static str {
    tr.find_locale(id)
        .and_then(|index| tr.locales().get(index))
        .map_or("", |info| info.label())
}

const WD_SHORT: [Key; 7] = [
    k::WD_MON_SHORT,
    k::WD_TUE_SHORT,
    k::WD_WED_SHORT,
    k::WD_THU_SHORT,
    k::WD_FRI_SHORT,
    k::WD_SAT_SHORT,
    k::WD_SUN_SHORT,
];
const WD_LONG: [Key; 7] = [
    k::WD_MON_LONG,
    k::WD_TUE_LONG,
    k::WD_WED_LONG,
    k::WD_THU_LONG,
    k::WD_FRI_LONG,
    k::WD_SAT_LONG,
    k::WD_SUN_LONG,
];
const MO_SHORT: [Key; 12] = [
    k::MO_JAN_SHORT,
    k::MO_FEB_SHORT,
    k::MO_MAR_SHORT,
    k::MO_APR_SHORT,
    k::MO_MAY_SHORT,
    k::MO_JUN_SHORT,
    k::MO_JUL_SHORT,
    k::MO_AUG_SHORT,
    k::MO_SEP_SHORT,
    k::MO_OCT_SHORT,
    k::MO_NOV_SHORT,
    k::MO_DEC_SHORT,
];

/// `Mon` / `man.`: the weekday of `date`, Monday first.
pub fn weekday_short(tr: &I18n, date: Date) -> String {
    t(tr, WD_SHORT[weekday_index(date)])
}

/// `Monday` / `mandag`.
pub fn weekday_long(tr: &I18n, date: Date) -> String {
    t(tr, WD_LONG[weekday_index(date)])
}

/// `Dec` / `dec.`.
pub fn month_short(tr: &I18n, date: Date) -> String {
    let index = usize::try_from(date.month() - 1).unwrap_or(0);
    t(tr, MO_SHORT[index.min(11)])
}

fn weekday_index(date: Date) -> usize {
    usize::try_from(date.weekday().to_monday_zero_offset()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn danish() -> I18n {
        let tr = translator();
        tr.set_locale(tr.find_locale("da").expect("da is a catalog locale"));
        tr
    }

    fn key_names(json: &str) -> BTreeSet<String> {
        let value: serde_json::Value = serde_json::from_str(json).expect("valid catalog JSON");
        value
            .as_object()
            .expect("catalog is a JSON object")
            .keys()
            .cloned()
            .collect()
    }

    /// Fails when `json`'s key set differs from the source catalog's: a language that misses (or
    /// invents) a key breaks here. Called once per non-source catalog.
    fn assert_catalog_matches_source(source: &BTreeSet<String>, id: &str, json: &str) {
        let keys = key_names(json);
        let missing: Vec<_> = source.difference(&keys).collect();
        assert!(missing.is_empty(), "{id}.json misses keys: {missing:?}");
        let extra: Vec<_> = keys.difference(source).collect();
        assert!(
            extra.is_empty(),
            "{id}.json has keys en.json lacks: {extra:?}"
        );
    }

    #[test]
    fn every_catalog_has_every_key_of_the_source_catalog() {
        let source = key_names(include_str!("../i18n/app/en.json"));
        assert_catalog_matches_source(&source, "da", include_str!("../i18n/app/da.json"));
        // Add further languages here.
    }

    #[test]
    fn catalog_messages_are_strings_without_a_spelled_app_name() {
        for (id, json) in [
            ("en", include_str!("../i18n/app/en.json")),
            ("da", include_str!("../i18n/app/da.json")),
        ] {
            let value: serde_json::Value = serde_json::from_str(json).expect("valid catalog JSON");
            for (key, message) in value.as_object().expect("catalog is a JSON object") {
                let message = message
                    .as_str()
                    .unwrap_or_else(|| panic!("{id}: {key} is not a string"));
                assert!(!message.trim().is_empty(), "{id}: {key} is empty");
                assert!(
                    !message.contains(APP_NAME),
                    "{id}: {key} hard-codes the app name; use {{{{app}}}}"
                );
            }
        }
    }

    #[test]
    fn templates_fill_the_app_name_and_their_placeholders() {
        let tr = translator();
        assert_eq!(
            t(&tr, k::SETTINGS_START_WITH_OS),
            "Start Lectica when I log in"
        );
        assert_eq!(
            fmt(&tr, k::NAV_ITEM, &[("view", &"Schedule"), ("key", &"2")]),
            "Schedule (press 2)"
        );
        assert_eq!(
            t(&danish(), k::SETTINGS_START_WITH_OS),
            "Start Lectica, når jeg logger ind"
        );
    }

    #[test]
    fn plural_messages_follow_the_cldr_category_of_the_count() {
        let en = translator();
        assert_eq!(count(&en, p::COUNT_LESSON, 1, &[]), "1 lesson");
        assert_eq!(count(&en, p::COUNT_LESSON, 3, &[]), "3 lessons");
        let da = danish();
        assert_eq!(count(&da, p::COUNT_LESSON, 1, &[]), "1 lektion");
        assert_eq!(count(&da, p::COUNT_LESSON, 3, &[]), "3 lektioner");
        assert_eq!(
            count(&da, p::NOTIFY_COUNT_CANCELLED, 1, &[]),
            "1 lektion aflyst"
        );
        assert_eq!(
            count(&da, p::NOTIFY_COUNT_CANCELLED, 2, &[]),
            "2 lektioner aflyst"
        );
    }

    #[test]
    fn system_languages_negotiate_to_danish_or_english() {
        let tr = translator();
        let (en, da) = (
            tr.find_locale("en").expect("en"),
            tr.find_locale("da").expect("da"),
        );
        assert_eq!(
            tr.negotiate(["da-DK", "en-US"]),
            da,
            "Danish systems get Danish"
        );
        assert_eq!(tr.negotiate(["en-GB"]), en);
        assert_eq!(
            tr.negotiate(["fr-FR"]),
            0,
            "unmatched falls back to English"
        );
        assert_eq!(tr.negotiate(Vec::<&str>::new()), 0);
        assert_eq!(locale_for(LanguagePref::Danish, &tr), da);
        assert_eq!(locale_for(LanguagePref::English, &tr), en);
    }

    #[test]
    fn weekday_and_month_names_are_localized() {
        let date = Date::new(2026, 12, 9).expect("valid date");
        let en = translator();
        assert_eq!(weekday_short(&en, date), "Wed");
        assert_eq!(weekday_long(&en, date), "Wednesday");
        assert_eq!(month_short(&en, date), "Dec");
        let da = danish();
        assert_eq!(weekday_short(&da, date), "ons.");
        assert_eq!(weekday_long(&da, date), "onsdag");
        assert_eq!(month_short(&da, date), "dec.");
    }
}
