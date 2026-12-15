//! Headless tests of the Assignments and Homework views and the Microsoft connect sheet:
//! grouping and sorting on screen, the hide-done switch, keyboard roving, the empty states and
//! their buttons, every error category, the copy/open/cancel actions, the render-thread
//! countdown, and the homework in the lesson slide-over. Names, roles and states are read from
//! Rune's accessibility tree.

use super::a11y_tests::{
    can_focus, description, focused_key, has_state, key_of, name, node, node_by_key, nodes, press,
    role, runtime_for, runtime_in, runtime_sized, settle, tab, tab_order,
};
use super::view;
use crate::app::{self, App, MicrosoftStatus, View};
use crate::demo;
use crate::i18n;
use crate::microsoft::MicrosoftSignInError;
use crate::scenes;
use crate::settings::LanguagePref;
use crate::ui::ms_connect::{self, Phase};
use rune::{Cx, El, ElementInfo, Env, Key, KeyEvent, Mods, Runtime};
use std::sync::atomic::{AtomicUsize, Ordering};

fn element(rt: &Runtime<App>, key: &str) -> Option<ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn has(rt: &Runtime<App>, key: &str) -> bool {
    element(rt, key).is_some()
}

/// Keys of every list row (hand-in and homework), top to bottom.
fn row_keys(rt: &Runtime<App>) -> Vec<String> {
    let mut rows: Vec<ElementInfo> = rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("assignment/") || k.starts_with("homework/"))
        })
        .collect();
    rows.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
    rows.into_iter().filter_map(|e| e.key).collect()
}

fn arrow(rt: &mut Runtime<App>, key: Key) {
    press(rt, key);
}

// --- the list ---------------------------------------------------------------------------------

fn headings(rt: &Runtime<App>, prefix: &str) -> Vec<String> {
    let t = rt.accessibility_json();
    nodes(&t)
        .into_iter()
        .filter(|n| role(n) == "heading" && key_of(n).starts_with(&format!("{prefix}/heading/")))
        .map(|n| name(n).to_owned())
        .collect()
}

#[test]
fn groups_and_rows_follow_urgency_then_due_date() {
    let rt = runtime_sized(scenes::assignments, (1100.0, 1500.0));
    // The demo has no hand-in due later this week, so that group is left out.
    assert_eq!(
        headings(&rt, "assignments"),
        ["Overdue", "Due today", "Upcoming", "Done"]
    );
    // Overdue Monday 16:00; today 14:00; upcoming by date; done newest first.
    let expected = [
        "assignment/demo-a-1",
        "assignment/demo-a-2",
        "assignment/demo-a-4",
        "assignment/demo-a-5",
        "assignment/demo-a-3",
        "assignment/demo-a-6",
        "assignment/demo-a-7",
    ];
    assert_eq!(row_keys(&rt), expected);

    let rt = runtime_sized(scenes::homework, (1100.0, 1500.0));
    assert_eq!(
        headings(&rt, "homework-view"),
        ["Due today", "This week", "Upcoming", "Earlier", "Done"]
    );
    // Today 12:10; the week: Thursday; upcoming with the undated one last; Monday 10:05's lesson
    // has passed, so Earlier rather than overdue; done newest first.
    let expected = [
        "homework/demo-h-3",
        "homework/demo-h-4",
        "homework/demo-h-5",
        "homework/demo-h-7",
        "homework/demo-h-1",
        "homework/demo-h-2",
        "homework/demo-h-6",
    ];
    assert_eq!(row_keys(&rt), expected);
}

#[test]
fn rows_say_kind_title_class_due_and_status_in_words() {
    let rt = runtime_for(scenes::assignments);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "assignment/demo-a-1")),
        "Hand-in: Novelleanalyse: tema og virkemidler. Dansk A. Due Mon Dec 7, 16:00, 2 days ago. \
         Not handed in. Has attachments"
    );
    assert_eq!(
        name(node(&t, "assignment/demo-a-6")),
        "Hand-in: Essay: the climate debate. Engelsk B. Due Fri Dec 4, 12:00, 5 days ago. Graded: 10"
    );
    assert!(name(node(&t, "assignment/demo-a-7")).contains("Handed in late"));
    assert!(name(node(&t, "assignment/demo-a-3")).ends_with("Handed in"));
    let rt = runtime_for(scenes::homework);
    let t = rt.accessibility_json();
    // Homework: "To do" / "Done"; one linked to a lesson says it opens it.
    let todo = name(node(&t, "homework/demo-h-3"));
    assert!(todo.starts_with("Homework: Læs side 112–118"), "{todo}");
    assert!(todo.contains("Today 12:10"), "{todo}");
    assert!(todo.contains("To do"), "{todo}");
    assert!(todo.ends_with("Press Enter to open the lesson"), "{todo}");
    assert!(name(node(&t, "homework/demo-h-2")).contains("Done"));
    // No due date is said as such.
    assert!(name(node(&t, "homework/demo-h-7")).contains("No due date"));
}

#[test]
fn the_list_reads_in_danish() {
    let rt = runtime_in(LanguagePref::Danish, scenes::assignments);
    assert_eq!(
        headings(&rt, "assignments"),
        ["Overskredet", "I dag", "Kommende", "Færdige"]
    );
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "assignment/demo-a-1")),
        "Aflevering: Novelleanalyse: tema og virkemidler. Dansk A. Frist man. 7. dec., 16:00, \
         for 2 dage siden. Ikke afleveret. Har bilag"
    );
    assert!(name(node(&t, "assignment/demo-a-6")).ends_with("Bedømt: 10"));
    assert!(name(node(&t, "assignment/demo-a-7")).contains("Afleveret for sent"));
    assert_eq!(
        name(node(&t, "assignments/hide-done")),
        "Skjul færdigt arbejde"
    );
    let rt = runtime_in(LanguagePref::Danish, scenes::homework);
    assert_eq!(
        headings(&rt, "homework-view"),
        ["I dag", "I denne uge", "Kommende", "Tidligere", "Færdige"]
    );
    let t = rt.accessibility_json();
    assert!(name(node(&t, "homework/demo-h-3")).contains("Skal laves"));
    assert!(name(node(&t, "homework/demo-h-2")).contains("Lavet"));
    assert_eq!(name(node(&t, "nav/homework")), "Lektier (tryk 4)");
}

#[test]
fn hand_ins_and_homework_are_separate_views_and_hide_done_filters_each() {
    let mut rt = runtime_sized(scenes::assignments, (1100.0, 1500.0));
    let rows = row_keys(&rt);
    assert!(
        rows.iter().all(|k| k.starts_with("assignment/")),
        "{rows:?}"
    );
    assert_eq!(rows.len(), 7);
    assert!(!has(&rt, "assignments/filter"), "the mixed filter is gone");
    super::a11y_tests::click(&mut rt, "nav/homework");
    assert_eq!(rt.state.view, View::Homework);
    let rows = row_keys(&rt);
    assert!(rows.iter().all(|k| k.starts_with("homework/")), "{rows:?}");
    assert_eq!(rows.len(), 7);
    super::a11y_tests::click(&mut rt, "homework-view/hide-done");
    assert!(!has(&rt, "homework-view/group/done"));
    assert!(row_keys(&rt).len() < 7, "finished homework is hidden");
    let t = rt.accessibility_json();
    assert!(has_state(node(&t, "homework-view/hide-done"), "checked"));
    assert_eq!(role(node(&t, "homework-view/hide-done")), "switch");
    // The switch is shared: the hand-ins hide their finished work too.
    super::a11y_tests::click(&mut rt, "nav/assignments");
    assert!(!has(&rt, "assignments/group/done"));
    let t = rt.accessibility_json();
    assert!(has_state(node(&t, "assignments/hide-done"), "checked"));
}

#[test]
fn hiding_everything_offers_show_all() {
    let mut rt = runtime_for(scenes::assignments_open);
    // Finished work hidden, and every hand-in is finished.
    rt.update(|s, _| {
        s.assignments = demo::work(demo::fixed_monday(), demo::fixed_now())
            .assignments
            .into_iter()
            .filter(|a| a.status != studica_core::model::AssignmentStatus::NotHandedIn)
            .collect();
    });
    settle(&mut rt);
    assert!(
        has(&rt, "assignments/empty"),
        "all hand-ins are done and hidden"
    );
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "assignments/empty-title")), "Nothing to show");
    super::a11y_tests::click(&mut rt, "assignments/show-all");
    assert!(!has(&rt, "assignments/empty"));
    assert!(!rt.state.hide_done);
}

#[test]
fn done_is_capped_with_a_show_earlier_button() {
    let mut rt = runtime_sized(scenes::assignments, (1100.0, 3000.0));
    // Twelve more finished hand-ins push Done past the cap.
    rt.update(|s, _| {
        for i in 0..12 {
            let mut a = s.assignments[0].clone();
            a.id = studica_core::model::AssignmentId(format!("old-{i}"));
            a.status = studica_core::model::AssignmentStatus::HandedIn;
            a.due = jiff::civil::datetime(2026, 11, 1 + i, 12, 0, 0, 0);
            s.assignments.push(a);
        }
    });
    settle(&mut rt);
    let done = row_keys(&rt)
        .iter()
        .filter(|k| k.starts_with("assignment/old-"))
        .count();
    assert!(has(&rt, "assignments/done-more"));
    assert!(done < 12, "only the newest finished items show: {done}");
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "assignments/done-more")),
        "Show 7 earlier items"
    );
    super::a11y_tests::click(&mut rt, "assignments/done-more");
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "assignments/done-more")), "Show fewer");
    assert_eq!(row_keys(&rt).len(), 7 + 12);
    let _ = done;
}

// --- keyboard -----------------------------------------------------------------------------------

#[test]
fn the_list_is_one_tab_stop_and_the_arrows_rove_the_rows() {
    let mut rt = runtime_sized(scenes::assignments, (1100.0, 1500.0));
    let shell = [
        "nav/dashboard",
        "nav/schedule",
        "nav/assignments",
        "nav/homework",
        "nav/changes",
        "nav/absence",
        "nav/grades",
        "settings",
        "sync/refresh",
        "logout",
        "sidebar/toggle",
    ];
    let mut expected: Vec<String> = shell.iter().map(|s| (*s).to_owned()).collect();
    // The switch, then the list as one stop.
    expected.push("assignments/hide-done".to_owned());
    expected.push("assignment/demo-a-1".to_owned());
    assert_eq!(tab_order(&mut rt, expected.len()), expected);
    // Arrows walk the rows in visual order, across the group boundaries.
    let rows = row_keys(&rt);
    for next in &rows[1..] {
        arrow(&mut rt, Key::Down);
        assert_eq!(focused_key(&rt).as_deref(), Some(next.as_str()));
    }
    // Back up again.
    arrow(&mut rt, Key::Up);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some(rows[rows.len() - 2].as_str())
    );
}

#[test]
fn enter_on_a_linked_homework_row_opens_its_lesson_and_focus_returns() {
    let mut rt = runtime_for(scenes::homework);
    super::a11y_tests::click(&mut rt, "homework/demo-h-3");
    assert_eq!(rt.state.selected, Some(demo::lesson_id(2, 2)));
    assert!(has(&rt, "detail"));
    // The slide-over lists that lesson's homework text.
    let t = rt.accessibility_json();
    let item = node(&t, "detail/homework/0");
    assert!(name(item).starts_with("Læs side 112–118 og forbered forsøget med pendulet."));
    assert!(name(item).contains("To do"));
    press(&mut rt, Key::Escape);
    assert!(!has(&rt, "detail"));
    assert_eq!(focused_key(&rt).as_deref(), Some("homework/demo-h-3"));
}

#[test]
fn lessons_without_synced_homework_keep_the_attached_notice() {
    let mut rt = runtime_for(scenes::detail);
    // The detail scene has no Microsoft work: the lesson still says homework is attached and
    // where to connect.
    assert!(rt.state.selected_lesson().is_some_and(|l| l.has_homework));
    let t = rt.accessibility_json();
    assert!(
        nodes(&t)
            .iter()
            .all(|n| !key_of(n).starts_with("detail/homework/"))
    );
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("Connect your school Microsoft account"))
    }));
    // With the work synced, the lesson lists its homework instead.
    rt.update(|s, _| {
        s.homework = demo::work(demo::fixed_monday(), demo::fixed_now()).homework;
    });
    settle(&mut rt);
    let t = rt.accessibility_json();
    assert!(node_by_key(&t, "detail/homework/0").is_some());
}

// --- the empty states ---------------------------------------------------------------------------

#[test]
fn not_connected_explains_in_one_sentence_and_offers_the_connect_button() {
    let mut rt = runtime_for(scenes::assignments_empty_disconnected);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "assignments/empty-title")),
        "Connect your school Microsoft account"
    );
    let button = node(&t, "assignments/connect");
    assert_eq!(role(button), "button");
    assert_eq!(name(button), "Connect school Microsoft account");
    assert!(
        rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t
            == "Your assignments and homework live in Studica's Microsoft Teams app, so Lectica needs a second sign-in there."))
    );
    // No switch before there is anything to hide.
    assert!(!has(&rt, "assignments/hide-done"));
    super::a11y_tests::click(&mut rt, "assignments/connect");
    assert!(rt.state.ms.open);
    assert_eq!(rt.state.ms_phase(), Some(Phase::Starting));
    assert!(has(&rt, "ms"));
}

#[test]
fn connected_and_nothing_due_says_so_without_a_button() {
    let rt = runtime_for(scenes::assignments_empty_connected);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "assignments/empty-title")), "Nothing due");
    assert!(node_by_key(&t, "assignments/connect").is_none());
}

#[test]
fn an_expired_session_asks_to_reconnect_with_or_without_old_work() {
    let rt = runtime_for(scenes::assignments_expired);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "assignments/empty-title")),
        "Your Microsoft session expired"
    );
    assert_eq!(name(node(&t, "assignments/connect")), "Reconnect");

    // Earlier work stays readable under a banner with its own Reconnect.
    let mut rt = runtime_for(scenes::assignments_expired_with_work);
    assert!(has(&rt, "assignments/expired-banner"));
    assert!(has(&rt, "assignments/list"));
    super::a11y_tests::click(&mut rt, "assignments/reconnect");
    assert!(rt.state.ms.open);
}

#[test]
fn a_waiting_sign_in_offers_to_show_the_code_again() {
    let mut rt = runtime_for(scenes::assignments_pending);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "assignments/empty-title")),
        "Finish signing in with Microsoft"
    );
    assert_eq!(name(node(&t, "assignments/connect")), "Show code");
    super::a11y_tests::click(&mut rt, "assignments/connect");
    assert_eq!(rt.state.ms_phase(), Some(Phase::Code));
    assert!(has(&rt, "ms/code"));
}

// --- the Microsoft sheet ----------------------------------------------------------------------

#[test]
fn the_sheet_is_a_modal_dialog_with_the_code_spelled_out() {
    let rt = runtime_for(scenes::microsoft_code);
    let t = rt.accessibility_json();
    let dialog = node(&t, "ms");
    assert_eq!(role(dialog), "dialog");
    assert!(has_state(dialog, "modal"));
    assert_eq!(name(dialog), "Connect your school Microsoft account");
    assert_eq!(
        description(dialog),
        "Your assignments, homework, absence and grades live in Studica's Microsoft Teams app, so Lectica needs a second sign-in there."
    );
    // Everything behind it leaves the accessibility tree.
    assert!(node_by_key(&t, "nav/schedule").is_none());
    assert_eq!(name(node(&t, "ms/code")), "Sign-in code: H K 4 P X Q 7 N B");
    assert_eq!(name(node(&t, "ms/open")), "Open sign-in page");
    assert_eq!(name(node(&t, "ms/copy")), "Copy the sign-in code");
    assert_eq!(name(node(&t, "ms/cancel")), "Cancel");
    assert_eq!(name(node(&t, "ms/close")), "Close (Esc)");
    let steps: Vec<&str> = nodes(&t)
        .into_iter()
        .filter(|n| role(n) == "heading" && level_is(n, 3))
        .map(name)
        .collect();
    assert_eq!(
        steps,
        [
            "Open Microsoft's sign-in page",
            "Enter this code",
            "Sign in with your school account"
        ]
    );
    // There is never a password (or any text) field: the code is typed on Microsoft's page.
    assert!(
        nodes(&t)
            .iter()
            .all(|n| !matches!(role(n), "textbox" | "searchbox" | "password")),
        "no input fields"
    );
    assert!(rt.elements().iter().all(|e| e.caret.is_none()));
}

fn level_is(node: &serde_json::Value, level: u64) -> bool {
    node.get("level").and_then(serde_json::Value::as_u64) == Some(level)
}

#[test]
fn the_code_is_large_and_the_url_is_whole() {
    let rt = runtime_for(scenes::microsoft_code);
    let code = element(&rt, "ms/code").expect("code");
    let size = code.text_style.as_ref().map_or(0.0, |style| style.size);
    assert!(size >= 30.0, "{size}");
    assert!(!code.text_cut);
    let url = element(&rt, "ms/url").expect("url");
    assert_eq!(
        url.text.as_deref(),
        Some("https://login.microsoft.com/device")
    );
    assert!(!url.text_cut, "the address is never ellipsized");
}

#[test]
fn copy_puts_the_code_on_the_clipboard_and_open_asks_for_the_browser() {
    let mut rt = runtime_for(scenes::microsoft_code);
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    super::a11y_tests::click(&mut rt, "ms/copy");
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some("HK4PXQ7NB")
    );
    assert!(rt.state.ms.copied);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "ms/copy")), "Copied");
    super::a11y_tests::click(&mut rt, "ms/open");
    assert_eq!(
        rt.take_url_requests(),
        ["https://login.microsoft.com/device"]
    );
    assert!(!rt.state.ms.open_failed);
}

#[test]
fn a_page_that_is_not_https_is_never_opened() {
    let mut rt = runtime_for(scenes::microsoft_code);
    rt.update(|s, _| {
        if let MicrosoftStatus::AwaitingCode {
            verification_uri, ..
        } = &mut s.microsoft
        {
            *verification_uri = "http://login.example/device".to_owned();
        }
    });
    settle(&mut rt);
    super::a11y_tests::click(&mut rt, "ms/open");
    assert!(rt.take_url_requests().is_empty());
    assert!(rt.state.ms.open_failed);
    assert!(has(&rt, "ms/open-failed"), "the fallback hint shows");
}

#[test]
fn closing_keeps_the_sign_in_and_cancel_ends_it() {
    let mut rt = runtime_for(scenes::microsoft_code);
    press(&mut rt, Key::Escape);
    assert!(!has(&rt, "ms"));
    assert!(matches!(
        rt.state.microsoft,
        MicrosoftStatus::AwaitingCode { .. }
    ));
    // The empty state offers the code again.
    super::a11y_tests::click(&mut rt, "assignments/connect");
    assert!(has(&rt, "ms/code"));
    super::a11y_tests::click(&mut rt, "ms/cancel");
    assert!(!has(&rt, "ms"));
    assert_eq!(rt.state.microsoft, MicrosoftStatus::SignedOut);
    assert!(rt.state.microsoft_error.is_none());
}

#[test]
fn focus_lands_on_the_primary_action_and_never_on_cancel() {
    let mut rt = runtime_for(scenes::assignments_empty_disconnected);
    super::a11y_tests::click(&mut rt, "assignments/connect");
    settle(&mut rt);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("ms/close"),
        "waiting for the code"
    );
    rt.update(|s, _| {
        s.microsoft = MicrosoftStatus::AwaitingCode {
            user_code: "AB12CD34".to_owned(),
            verification_uri: "https://login.microsoft.com/device".to_owned(),
            expires_at: demo::fixed_now() + jiff::Span::new().minutes(15),
        };
    });
    settle(&mut rt);
    assert_eq!(focused_key(&rt).as_deref(), Some("ms/open"));
    // Tab stays inside the dialog: open, copy, cancel, close, and around.
    let order = tab_order(&mut rt, 4);
    assert_eq!(order, ["ms/copy", "ms/cancel", "ms/close", "ms/open"]);
}

#[test]
fn every_failure_has_its_own_message_and_next_step() {
    use MicrosoftSignInError::*;
    let en = i18n::translator();
    let da = i18n::translator();
    da.set_locale(da.find_locale("da").unwrap_or(0));
    let all = [
        Network,
        Timeout,
        Declined,
        Expired,
        Blocked,
        FunctionKey,
        TokenSave,
        Unexpected,
    ];
    let mut seen = std::collections::BTreeSet::new();
    for error in all {
        for tr in [&en, &da] {
            let (title, body) = ms_connect::error_texts(tr, error);
            assert!(
                !title.trim().is_empty() && !body.trim().is_empty(),
                "{error:?}"
            );
            assert!(
                seen.insert((title, body)),
                "{error:?} repeats another message"
            );
        }
    }
    let (_, blocked) = ms_connect::error_texts(&en, Blocked);
    assert!(
        blocked.contains("school") && blocked.contains("IT support"),
        "{blocked}"
    );
    let (_, update) = ms_connect::error_texts(&en, FunctionKey);
    assert!(update.contains("update"), "{update}");
    // Another try helps with a flaky network or a declined code; not with a policy block or a
    // changed Teams app.
    assert!(ms_connect::retryable(Network) && ms_connect::retryable(Declined));
    assert!(!ms_connect::retryable(Blocked) && !ms_connect::retryable(FunctionKey));
}

#[test]
fn a_failed_sign_in_shows_an_alert_and_retry_starts_over() {
    let rt = runtime_for(scenes::microsoft_error);
    let t = rt.accessibility_json();
    let alert = node(&t, "ms/error");
    assert_eq!(role(alert), "alert");
    assert!(name(alert).starts_with("Your school blocks this sign-in. "));
    // A policy block has no retry; Close is the way out and takes the focus.
    assert!(node_by_key(&t, "ms/retry").is_none());
    assert!(can_focus(node(&t, "ms/dismiss")));
    assert_eq!(focused_key(&rt).as_deref(), Some("ms/dismiss"));

    let mut rt = runtime_for(scenes::microsoft_error_expired);
    assert_eq!(focused_key(&rt).as_deref(), Some("ms/retry"));
    super::a11y_tests::click(&mut rt, "ms/retry");
    assert_eq!(rt.state.ms_phase(), Some(Phase::Starting));
    assert!(rt.state.microsoft_error.is_none());

    let mut rt = runtime_for(scenes::microsoft_error);
    super::a11y_tests::click(&mut rt, "ms/dismiss");
    assert!(!has(&rt, "ms"));
    assert!(
        rt.state.microsoft_error.is_none(),
        "reading the error clears it"
    );
}

#[test]
fn success_says_connected_and_done_closes() {
    let mut rt = runtime_for(scenes::microsoft_connected);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "ms/connected")), "Connected");
    assert_eq!(focused_key(&rt).as_deref(), Some("ms/done"));
    super::a11y_tests::click(&mut rt, "ms/done");
    assert!(!has(&rt, "ms"));
    assert_eq!(rt.state.microsoft, MicrosoftStatus::SignedIn);
}

#[test]
fn the_sheet_reads_in_danish() {
    let rt = runtime_in(LanguagePref::Danish, scenes::microsoft_code);
    let t = rt.accessibility_json();
    assert_eq!(name(node(&t, "ms")), "Forbind din skoles Microsoft-konto");
    assert_eq!(name(node(&t, "ms/copy")), "Kopiér loginkoden");
    assert_eq!(name(node(&t, "ms/code")), "Loginkode: H K 4 P X Q 7 N B");
    assert_eq!(name(node(&t, "ms/cancel")), "Annullér");
    let rt = runtime_in(LanguagePref::Danish, scenes::microsoft_error);
    let t = rt.accessibility_json();
    assert!(name(node(&t, "ms/error")).starts_with("Din skole blokerer dette login. "));
}

// --- the countdown ----------------------------------------------------------------------------

static VIEW_BUILDS: AtomicUsize = AtomicUsize::new(0);

fn counting_view(s: &App, cx: &mut Cx<App>) -> El {
    VIEW_BUILDS.fetch_add(1, Ordering::Relaxed);
    view(s, cx)
}

#[test]
fn the_countdown_ticks_on_the_render_thread_without_rebuilding_the_view() {
    let mut app = App::fixed_demo();
    scenes::microsoft_code(&mut app);
    app.ms.tick = true;
    // 12 seconds left of the code's life, so the whole run to zero is short.
    if let MicrosoftStatus::AwaitingCode { expires_at, .. } = &mut app.microsoft {
        *expires_at = demo::fixed_now() + jiff::Span::new().seconds(72);
    }
    app.restart_countdown();
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, counting_view, (1100.0, 720.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let line = |rt: &Runtime<App>| element(rt, "ms/countdown").and_then(|e| e.text);
    assert_eq!(line(&rt).as_deref(), Some("Code expires in 1:12"));
    let builds = VIEW_BUILDS.load(Ordering::Relaxed);
    // Ten seconds of frames: the line counts down and nothing is rebuilt.
    for _ in 0..600 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(line(&rt).as_deref(), Some("Code expires in 1:02"));
    assert_eq!(
        VIEW_BUILDS.load(Ordering::Relaxed),
        builds,
        "no view rebuild per tick"
    );
    // It stops at zero and says so.
    for _ in 0..(70 * 60) {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        line(&rt).as_deref(),
        Some("This code has expired. Cancel and get a new one.")
    );
}

#[test]
fn clock_formats_minutes_and_seconds() {
    assert_eq!(ms_connect::clock(872), "14:32");
    assert_eq!(ms_connect::clock(60), "1:00");
    assert_eq!(ms_connect::clock(5), "0:05");
}

// --- settings and the shell -------------------------------------------------------------------

#[test]
fn settings_shows_the_microsoft_state_with_one_action() {
    let tall = (1100.0, 1300.0);
    let t = runtime_sized(scenes::settings, tall).accessibility_json();
    assert_eq!(
        name(node(&t, "settings/microsoft")),
        "Connect school Microsoft account"
    );
    assert_eq!(role(node(&t, "settings/section/microsoft")), "group");

    let rt = runtime_sized(scenes::settings_microsoft, tall);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "settings/microsoft")),
        "Disconnect school Microsoft account"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("settings/microsoft-status")
                && e.text.as_deref() == Some("Connected"))
    );

    let mut rt = runtime_sized(scenes::settings, tall);
    super::a11y_tests::click(&mut rt, "settings/microsoft");
    assert!(rt.state.ms.open);
    assert_eq!(
        rt.state.view,
        View::Settings,
        "Settings stays behind the sheet"
    );
}

#[test]
fn disconnect_drops_the_lists_and_the_session() {
    let mut rt = runtime_sized(scenes::settings_microsoft, (1100.0, 1300.0));
    rt.update(|s, _| {
        s.assignments = demo::work(demo::fixed_monday(), demo::fixed_now()).assignments;
    });
    super::a11y_tests::click(&mut rt, "settings/microsoft");
    assert_eq!(rt.state.microsoft, MicrosoftStatus::SignedOut);
    assert!(rt.state.assignments.is_empty() && rt.state.homework.is_empty());
    assert!(!rt.state.microsoft_expired);
    let t = rt.accessibility_json();
    assert_eq!(
        name(node(&t, "settings/microsoft")),
        "Connect school Microsoft account"
    );
}

#[test]
fn the_assignments_view_fits_every_window_without_cut_text() {
    for (scene_name, scene) in [
        ("assignments", scenes::assignments as fn(&mut App)),
        (
            "assignments-empty-disconnected",
            scenes::assignments_empty_disconnected,
        ),
        (
            "assignments-expired-with-work",
            scenes::assignments_expired_with_work,
        ),
        ("microsoft-code", scenes::microsoft_code),
        ("microsoft-error", scenes::microsoft_error),
        ("microsoft-error-update", scenes::microsoft_error_update),
        ("settings-microsoft", scenes::settings_microsoft),
    ] {
        for language in [LanguagePref::English, LanguagePref::Danish] {
            // The smallest window at 100% and 150% text, the common one at 125%, a big one.
            for (size, scale) in [
                ((900.0_f32, 600.0_f32), 1.0_f32),
                ((900.0, 600.0), 1.5),
                ((1100.0, 720.0), 1.25),
                ((1920.0, 1080.0), 1.0),
            ] {
                {
                    let mut app = App::fixed_demo();
                    scene(&mut app);
                    if language != LanguagePref::English {
                        app.set_language(language);
                    }
                    let env = Env {
                        system_dark: true,
                        scale: 1.0,
                    };
                    let mut rt = Runtime::new(app, view, size, env);
                    rt.on_key = Some(app::on_key);
                    rt.poll = Some(app::poll);
                    rt.set_system_text_scale(scale);
                    rt.frame(0.0);
                    settle(&mut rt);
                    for e in rt
                        .elements()
                        .iter()
                        .filter(|e| !e.exiting && e.text.is_some())
                    {
                        assert!(
                            !e.text_cut,
                            "{scene_name} {language:?} x{scale} {size:?}: {:?} is cut",
                            e.text
                        );
                        assert!(
                            e.rect[0] + e.rect[2] <= size.0 / scale + 0.5,
                            "{scene_name} {language:?} x{scale} {size:?}: {:?} leaves the window ({:?})",
                            e.text,
                            e.rect
                        );
                    }
                }
            }
        }
    }
}

// --- keys ----------------------------------------------------------------------------------------

#[test]
fn keys_do_not_leak_to_the_view_behind_an_open_sheet() {
    let mut rt = runtime_for(scenes::microsoft_code);
    // `3`, `4` and friends are window shortcuts; the modal takes them out of play.
    rt.key(KeyEvent {
        key: Key::Text("4".to_owned()),
        mods: Mods::default(),
    });
    settle(&mut rt);
    assert_eq!(rt.state.view, View::Assignments);
    // Tab is trapped in the dialog.
    tab(&mut rt);
    assert!(focused_key(&rt).is_some_and(|k| k.starts_with("ms/")));
}

/// Every `link` node under `node` (depth first): its url.
fn link_urls(node: &serde_json::Value) -> Vec<String> {
    let mut found = Vec::new();
    if node["role"] == "link" {
        found.extend(node["url"].as_str().map(str::to_owned));
    }
    for child in node["children"].as_array().into_iter().flatten() {
        found.extend(link_urls(child));
    }
    found
}

#[test]
fn a_web_address_in_homework_is_a_link_in_the_list_and_the_lesson() {
    let mut rt = runtime_for(scenes::homework);
    rt.update(|s, _| {
        for h in &mut s.homework {
            if h.id.0 == "demo-h-7" || h.id.0 == "demo-h-3" {
                h.text = "Read https://example.com/lorem first.".to_owned();
            }
        }
    });
    settle(&mut rt);
    let t = rt.accessibility_json();
    let row = node(&t, "homework/demo-h-7");
    assert_eq!(link_urls(row), ["https://example.com/lorem"]);
    // The text speaks for itself through its own node, so the label does not repeat it.
    assert_eq!(name(row), "Homework. Historie B. No due date. To do");
    // A title without an address stays folded into the row's label.
    let plain = node(&t, "homework/demo-h-5");
    assert!(link_urls(plain).is_empty());
    assert!(name(plain).starts_with("Homework: Read chapter 6"));

    // The homework linked to a lesson shows the same link in the lesson's slide-over.
    rt.update(|s, _| s.select(demo::lesson_id(2, 2)));
    settle(&mut rt);
    let t = rt.accessibility_json();
    assert_eq!(
        link_urls(node(&t, "detail/homework/0")),
        ["https://example.com/lorem"]
    );
}

/// Every `link` node under `node` (depth first): its name.
fn link_names(node: &serde_json::Value) -> Vec<String> {
    let mut found = Vec::new();
    if node["role"] == "link" {
        found.extend(node["name"].as_str().map(str::to_owned));
    }
    for child in node["children"].as_array().into_iter().flatten() {
        found.extend(link_names(child));
    }
    found
}

#[test]
fn homework_attachments_are_links_in_the_lesson_and_marked_in_the_list() {
    let mut rt = runtime_for(scenes::homework);
    let t = rt.accessibility_json();
    // The list marks homework with files like hand-ins.
    assert!(
        name(node(&t, "homework/demo-h-3"))
            .ends_with("Has attachments. Press Enter to open the lesson")
    );
    assert!(!name(node(&t, "homework/demo-h-2")).contains("Has attachments"));

    // The lesson's slide-over lists each file as a link named by the file, and each link is a
    // full-size target.
    rt.update(|s, _| s.select(demo::lesson_id(2, 2)));
    settle(&mut rt);
    let t = rt.accessibility_json();
    let item = node(&t, "detail/homework/0");
    assert!(name(item).ends_with("Has attachments"));
    assert_eq!(
        link_names(item),
        ["Forsøgsvejledning – pendul.pdf", "Måleskema.xlsx"]
    );
    let links: Vec<ElementInfo> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "link" && e.focusable)
        .filter(|e| {
            e.label
                .as_deref()
                .is_some_and(|l| l.ends_with(".pdf") || l.ends_with(".xlsx"))
        })
        .collect();
    assert_eq!(links.len(), 2);
    assert!(links.iter().all(|e| e.rect[3] >= 24.0));
    let shown = |rt: &Runtime<App>, wanted: &str| {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(wanted)))
    };
    assert!(!shown(&rt, "Files open after the next sync."));

    // Loaded from the cache before a sync, the files show without links, with a note; a file
    // without a name gets a placeholder.
    rt.update(|s, _| {
        for h in &mut s.homework {
            for file in &mut h.attachments {
                file.url = None;
            }
            if h.id.0 == "demo-h-3" {
                h.attachments[1].name.clear();
            }
        }
    });
    settle(&mut rt);
    let t = rt.accessibility_json();
    assert!(link_names(node(&t, "detail/homework/0")).is_empty());
    assert!(shown(&rt, "Forsøgsvejledning – pendul.pdf"));
    assert!(shown(&rt, "Unnamed file"));
    assert!(shown(&rt, "Files open after the next sync."));
}
