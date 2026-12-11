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
#[cfg_attr(target_os = "android", allow(dead_code))] // tray-only; Android has no tray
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
        language => language.id().and_then(|id| tr.find_locale(id)).unwrap_or(0),
    }
}

/// Whether the current locale reads right to left (Arabic, Urdu, Persian): the whole window
/// then lays out mirrored.
pub fn is_rtl(tr: &I18n) -> bool {
    tr.info().rtl()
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

    /// Every catalog, source first, as `(locale id, JSON)`. A new language adds its line here.
    const CATALOGS: [(&str, &str); 11] = [
        ("en", include_str!("../i18n/app/en.json")),
        ("da", include_str!("../i18n/app/da.json")),
        ("ar", include_str!("../i18n/app/ar.json")),
        ("uk", include_str!("../i18n/app/uk.json")),
        ("tr", include_str!("../i18n/app/tr.json")),
        ("pl", include_str!("../i18n/app/pl.json")),
        ("so", include_str!("../i18n/app/so.json")),
        ("ur", include_str!("../i18n/app/ur.json")),
        ("fa", include_str!("../i18n/app/fa.json")),
        ("kl", include_str!("../i18n/app/kl.json")),
        ("fo", include_str!("../i18n/app/fo.json")),
    ];

    /// The CLDR plural categories locale `id` uses, as catalog key suffixes.
    fn plural_suffixes(id: &str) -> BTreeSet<&'static str> {
        let formats = rune_i18n::LocaleFormats::new(id);
        (0..=1000)
            .map(|n| formats.plural(n).suffix())
            .chain(["other"])
            .collect()
    }

    /// The keys locale `id` must have: the source's messages, with each plural base (a
    /// `base.one` + `base.other` pair in `en.json`) in exactly that locale's CLDR categories.
    fn expected_keys(source: &BTreeSet<String>, id: &str) -> BTreeSet<String> {
        let bases: BTreeSet<&str> = source
            .iter()
            .filter_map(|key| key.strip_suffix(".other"))
            .filter(|base| source.contains(&format!("{base}.one")))
            .collect();
        let plural = |key: &str| {
            key.rsplit_once('.')
                .is_some_and(|(base, _)| bases.contains(base))
        };
        let mut keys: BTreeSet<String> = source.iter().filter(|k| !plural(k)).cloned().collect();
        for base in &bases {
            for suffix in plural_suffixes(id) {
                keys.insert(format!("{base}.{suffix}"));
            }
        }
        keys
    }

    #[test]
    fn every_catalog_has_every_key_of_the_source_catalog() {
        let source = key_names(CATALOGS[0].1);
        for (id, json) in CATALOGS {
            let keys = key_names(json);
            let expected = expected_keys(&source, id);
            let missing: Vec<_> = expected.difference(&keys).collect();
            assert!(missing.is_empty(), "{id}.json misses keys: {missing:?}");
            let extra: Vec<_> = keys.difference(&expected).collect();
            assert!(
                extra.is_empty(),
                "{id}.json has keys it should not: {extra:?}"
            );
        }
    }

    #[test]
    fn every_catalog_locale_has_a_language_setting() {
        let tr = translator();
        let ids: Vec<&str> = tr.locales().iter().map(|info| info.id()).collect();
        assert_eq!(ids.len(), CATALOGS.len(), "locales.json and CATALOGS agree");
        for (id, _) in CATALOGS {
            assert!(ids.contains(&id), "{id} is in locales.json");
            let pref = LanguagePref::from_id(id).unwrap_or_else(|| panic!("no setting for {id}"));
            assert_eq!(tr.find_locale(id), Some(locale_for(pref, &tr)));
        }
        assert_eq!(LanguagePref::LANGUAGES.len(), CATALOGS.len());
    }

    #[test]
    fn catalog_messages_keep_their_placeholders() {
        let source: serde_json::Value = serde_json::from_str(CATALOGS[0].1).expect("valid JSON");
        let source = source.as_object().expect("catalog is a JSON object");
        let names = |message: &str| -> BTreeSet<String> {
            message
                .split("{{")
                .skip(1)
                .filter_map(|rest| rest.split_once("}}").map(|(name, _)| name.to_owned()))
                .collect()
        };
        for (id, json) in CATALOGS {
            let value: serde_json::Value = serde_json::from_str(json).expect("valid JSON");
            for (key, message) in value.as_object().expect("catalog is a JSON object") {
                let Some(message) = message.as_str() else {
                    continue;
                };
                // A plural form compares with the source's `other`; it may spell the count out.
                let base_other = key
                    .rsplit_once('.')
                    .map(|(base, _)| format!("{base}.other"));
                let plural = base_other.as_ref().is_some_and(|k| source.contains_key(k))
                    && source.contains_key(&format!(
                        "{}.one",
                        key.rsplit_once('.').map_or("", |(base, _)| base)
                    ));
                let reference = if plural {
                    base_other.as_ref().and_then(|k| source.get(k))
                } else {
                    source.get(key)
                };
                let Some(reference) = reference.and_then(|r| r.as_str()) else {
                    continue;
                };
                let mut want = names(reference);
                let mut got = names(message);
                if plural {
                    want.remove("count");
                    got.remove("count");
                }
                assert_eq!(got, want, "{id}: {key} changes its placeholders");
            }
        }
    }

    #[test]
    fn catalog_messages_are_strings_without_a_spelled_app_name() {
        for (id, json) in CATALOGS {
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
    fn system_languages_negotiate_to_every_catalog_language() {
        let tr = translator();
        for (system, id) in [
            ("ar-EG", "ar"),
            ("uk-UA", "uk"),
            ("tr-TR", "tr"),
            ("pl-PL", "pl"),
            ("so-SO", "so"),
            ("ur-PK", "ur"),
            ("fa-IR", "fa"),
            ("fa-AF", "fa"),
            ("kl-GL", "kl"),
            ("fo-FO", "fo"),
        ] {
            assert_eq!(
                tr.negotiate([system]),
                tr.find_locale(id).expect(id),
                "{system}"
            );
        }
    }

    #[test]
    fn arabic_urdu_and_persian_read_right_to_left() {
        let tr = translator();
        for (id, _) in CATALOGS {
            tr.set_locale(tr.find_locale(id).expect(id));
            assert_eq!(is_rtl(&tr), ["ar", "ur", "fa"].contains(&id), "{id}");
        }
    }

    #[test]
    fn plurals_use_each_language_s_categories() {
        let tr = translator();
        let lessons = |id: &str, n: u64| {
            tr.set_locale(tr.find_locale(id).expect(id));
            count(&tr, p::COUNT_LESSON, n, &[]).replace(&n.to_string(), "#")
        };
        // Polish and Ukrainian say 2–4 and 5+ differently; Arabic has a 3–10 and an 11+ form.
        assert_ne!(lessons("pl", 2), lessons("pl", 5));
        assert_ne!(lessons("uk", 2), lessons("uk", 5));
        assert_ne!(lessons("ar", 3), lessons("ar", 11));
        assert_eq!(lessons("tr", 2), lessons("tr", 5));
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
