use crate::android_foreground::Foreground;
use crate::android_widget_cache::{expired_marker, read_cache};
use crate::backend::AppPaths;
use crate::{demo, i18n, widget};
use jiff::civil::date;
use studica_core::Cache;

#[test]
fn foreground_clears_after_the_last_ui_run() {
    let foreground = Foreground::new();
    assert!(!foreground.running());
    let first = foreground.enter();
    assert!(foreground.running());
    let replacement = foreground.enter();
    drop(first);
    assert!(foreground.running());
    drop(replacement);
    assert!(!foreground.running());
}

#[test]
fn widget_distinguishes_a_missing_cache_from_session_markers() {
    use widget::Account;

    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::in_dir(directory.path(), directory.path());
    let today = date(2026, 3, 10).at(8, 0, 0, 0);
    assert_eq!(read_cache(&paths, false, today, false).0, Account::NoData);
    assert!(!paths.cache_path(false).exists());

    std::fs::write(expired_marker(&paths.signed_out_marker), b"").unwrap();
    assert_eq!(read_cache(&paths, false, today, false).0, Account::Expired);
    std::fs::write(&paths.signed_out_marker, b"").unwrap();
    assert_eq!(
        read_cache(&paths, false, today, false).0,
        Account::SignedOut
    );
}

#[test]
fn biometric_lock_hides_the_cached_schedule_in_the_widget() {
    use widget::{Account, Content, Input};

    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::in_dir(directory.path(), directory.path());
    let monday = date(2026, 3, 9);
    let now = monday.at(7, 0, 0, 0);
    let cache = Cache::open(paths.cache_path(true)).unwrap();
    cache
        .save_snapshot(&demo::build(monday, now).snapshot)
        .unwrap();
    cache.set_last_successful_sync(now).unwrap();

    let (account, lessons, events) = read_cache(&paths, true, now, false);
    assert_eq!(account, Account::Ready);
    let translator = i18n::translator();
    let mut input = Input {
        account,
        lessons: &lessons,
        events: &events,
        now,
    };
    assert!(widget::build(&translator, &input).headline.is_some());

    let (account, locked_lessons, locked_events) = read_cache(&paths, true, now, true);
    assert_eq!(account, Account::Locked);
    assert!(locked_lessons.is_empty() && locked_events.is_empty());
    // The renderer also suppresses schedule details even if callers supply them.
    input.account = account;
    let model = widget::build(&translator, &input);
    assert_eq!(model.content, Content::Prompt);
    assert_eq!(model.message, i18n::t(&translator, i18n::k::LOCK_TITLE));
    assert!(model.headline.is_none() && model.rest.is_empty() && model.changes.is_empty());
    assert_eq!(model.rest_total, 0);
    assert_eq!(model.next_update, None);
}
