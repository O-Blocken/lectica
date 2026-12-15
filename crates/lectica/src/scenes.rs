//! Named headless scenes (`--scene <name>`): each starts from the deterministic demo state and
//! applies one UI state, so snapshots and element-tree dumps are reproducible.

use crate::app::{App, MicrosoftStatus, Mode, Session, View};
use crate::demo;
use crate::microsoft::MicrosoftSignInError;
use crate::real::SchoolChoice;
use crate::settings::{LanguagePref, ThemePref};
use crate::timeline;
use crate::ui::login_flow::{DemoStep, LoginError};
use jiff::civil::Date;
use studica_core::model::{Lesson, LessonId, LessonStatus, TimeRange};

fn base(s: &mut App) {
    *s = App::fixed_demo();
    // Headless renders can force the language deterministically:
    // `LECTICA_LANG=da cargo run -p lectica -- --snap out.png --scene week`. Without it every
    // scene stays English, so existing snapshot comparisons keep their meaning.
    if let Some(pref) = std::env::var("LECTICA_LANG")
        .ok()
        .and_then(|id| LanguagePref::from_id(&id))
    {
        s.set_language(pref);
    }
    // The app starts on the dashboard; most scenes show the schedule, so they start there and
    // the other views' scenes switch away from it.
    s.view = View::Schedule;
}

/// A scene in Arabic (right to left), whatever `LECTICA_LANG` says.
fn arabic(s: &mut App, scene: fn(&mut App)) {
    scene(s);
    s.set_language(LanguagePref::Arabic);
}

pub fn week(s: &mut App) {
    base(s);
}

/// The dashboard as the app starts, with the school Microsoft account connected: the lesson
/// running now and the next one, the rest of today, open hand-ins, recent changes, the two
/// published exams and the sync state.
pub fn dashboard(s: &mut App) {
    base(s);
    connected_with_work(s);
    connected_with_statistics(s);
    s.set_view(View::Dashboard);
}

/// The dashboard without the school Microsoft account: the deadline card says how to get them.
pub fn dashboard_disconnected(s: &mut App) {
    base(s);
    s.set_view(View::Dashboard);
}

/// The dashboard after the last lesson of the week: nothing more today, the next lesson after
/// the weekend, no changes and no exams.
pub fn dashboard_quiet(s: &mut App) {
    dashboard(s);
    s.now = timeline::week_start(s.anchor)
        .at(0, 0, 0, 0)
        .checked_add(jiff::Span::new().days(4).hours(17))
        .unwrap_or(s.now);
    s.changes.clear();
    s.snapshot.exams.clear();
}

/// The "Log out?" confirmation over the dashboard.
pub fn logout(s: &mut App) {
    dashboard(s);
    s.ask_logout();
}

pub fn day(s: &mut App) {
    base(s);
    s.set_mode(Mode::Day);
}

/// The calendar popover open over the week view (Week mode: the shown week is the selection).
pub fn picker(s: &mut App) {
    base(s);
    s.toggle_picker();
}

/// The calendar popover over the day view (Day mode: exactly one day is selected).
pub fn picker_day(s: &mut App) {
    base(s);
    s.set_mode(Mode::Day);
    s.toggle_picker();
}

/// The calendar a month on, with the keyboard on the 31st (a six-row month that starts late).
pub fn picker_month_end(s: &mut App) {
    base(s);
    s.toggle_picker();
    s.picker_show_month(1);
    s.picker.focus = jiff::civil::date(2027, 1, 31);
}

/// The command palette over the schedule with the school Microsoft account connected (so
/// assignments, homework, grades and exams are all findable), before anything is typed: the
/// views and everyday actions.
pub fn palette(s: &mut App) {
    base(s);
    connected_with_work(s);
    connected_with_statistics(s);
    s.open_palette();
}

/// The palette after typing a subject's first letters: lessons, work and grades of it.
pub fn palette_query(s: &mut App) {
    palette(s);
    s.palette.query = rune::TextEdit::new("mat");
}

/// A short query that hits rooms, with the second result highlighted.
pub fn palette_room(s: &mut App) {
    palette(s);
    s.palette.query = rune::TextEdit::new("2");
    s.palette.active = 1;
}

/// A query nothing matches.
pub fn palette_empty(s: &mut App) {
    palette(s);
    s.palette.query = rune::TextEdit::new("xqzv");
}

/// A busy, awkward week of synthetic data in the shape real Studica data takes: an all-day
/// writing period (08:00-16:00) overlapping the lessons of one day and an extra overlapping
/// lesson, a long Danish title, a lesson with no room and no teacher, and a lesson with
/// several rooms and teachers. Wednesday (today) carries the overlap.
fn busy(s: &mut App) {
    let monday = crate::timeline::week_start(s.anchor);
    let day = |n: i32| -> Date { crate::timeline::add_days(monday, n) };
    let lesson = |id: &str, subject: &str, d: Date, from: (i8, i8), to: (i8, i8)| Lesson {
        id: LessonId(id.to_owned()),
        subject: subject.to_owned(),
        time: TimeRange::new(d.at(from.0, from.1, 0, 0), d.at(to.0, to.1, 0, 0)),
        rooms: Vec::new(),
        teachers: Vec::new(),
        status: LessonStatus::Normal,
        note: None,
        has_homework: false,
    };
    for l in &mut s.snapshot.lessons {
        match l.id.0.as_str() {
            // A long title that has to wrap or truncate cleanly.
            "demo-1-1" => {
                l.subject = "Studieområdeprojekt: samfundsfag og historie".to_owned();
            }
            // No room and no teacher.
            "demo-3-2" => {
                l.rooms.clear();
                l.teachers.clear();
            }
            // Several rooms and teachers.
            "demo-4-0" => {
                l.rooms = vec!["Lab 2".to_owned(), "Lab 3".to_owned(), "Hal 1".to_owned()];
                l.teachers = vec!["DEF".to_owned(), "GHI".to_owned()];
            }
            _ => {}
        }
    }
    let mut writing = lesson("busy-sop", "SOP skriveperiode", day(2), (8, 0), (16, 0));
    writing.teachers = vec!["ABC".to_owned()];
    writing.note = Some("Aflevering af opgaven senest kl. 16.".to_owned());
    let mut extra = lesson("busy-extra", "Vejledning", day(2), (10, 30), (12, 0));
    extra.rooms = vec!["Mødelokale".to_owned()];
    extra.teachers = vec!["KLM".to_owned()];
    s.snapshot.lessons.push(writing);
    s.snapshot.lessons.push(extra);
    s.snapshot
        .lessons
        .sort_by(|a, b| a.time.start.cmp(&b.time.start).then(a.id.cmp(&b.id)));
}

/// The week with the awkward real-world shapes of [`busy`].
pub fn week_busy(s: &mut App) {
    base(s);
    busy(s);
}

/// The day view of the same data.
pub fn day_busy(s: &mut App) {
    base(s);
    s.set_mode(Mode::Day);
    busy(s);
}

/// Slide-over open on the lesson whose room changed.
pub fn detail(s: &mut App) {
    base(s);
    s.select(demo::lesson_id(2, 2));
}

/// Slide-over open on a lesson whose synced homework has attached files.
pub fn homework_detail(s: &mut App) {
    base(s);
    connected_with_work(s);
    s.select(demo::lesson_id(2, 2));
}

pub fn changes(s: &mut App) {
    base(s);
    s.set_view(View::Changes);
}

/// The school Microsoft account connected, with the synthetic demo absence and grades.
fn connected_with_statistics(s: &mut App) {
    let stats = demo::statistics(timeline::week_start(s.anchor));
    s.absence = Some(stats.absence);
    s.grades = stats.grades;
    s.microsoft = MicrosoftStatus::SignedIn;
}

/// The school Microsoft account connected, with the synthetic demo hand-ins and homework.
fn connected_with_work(s: &mut App) {
    let work = demo::work(timeline::week_start(s.anchor), s.now);
    s.assignments = work.assignments;
    s.homework = work.homework;
    s.microsoft = MicrosoftStatus::SignedIn;
}

/// Assignments (hand-ins only) with every group and status (overdue, today, week, upcoming,
/// done).
pub fn assignments(s: &mut App) {
    base(s);
    connected_with_work(s);
    s.set_view(View::Assignments);
}

/// Hand-ins with finished work hidden.
pub fn assignments_open(s: &mut App) {
    assignments(s);
    s.hide_done = true;
}

/// Homework only (reading for lessons), every group.
pub fn homework(s: &mut App) {
    base(s);
    connected_with_work(s);
    s.set_view(View::Homework);
}

/// Connected, no homework at all.
pub fn homework_empty_connected(s: &mut App) {
    base(s);
    s.microsoft = MicrosoftStatus::SignedIn;
    s.set_view(View::Homework);
}

/// Never connected to Microsoft: explains why and offers to connect.
pub fn assignments_empty_disconnected(s: &mut App) {
    base(s);
    s.set_view(View::Assignments);
}

/// Connected, nothing due.
pub fn assignments_empty_connected(s: &mut App) {
    base(s);
    s.microsoft = MicrosoftStatus::SignedIn;
    s.set_view(View::Assignments);
}

/// The Microsoft session ran out: reconnect.
pub fn assignments_expired(s: &mut App) {
    base(s);
    s.microsoft_expired = true;
    s.set_view(View::Assignments);
}

/// The session ran out while earlier work is still on screen.
pub fn assignments_expired_with_work(s: &mut App) {
    assignments(s);
    s.microsoft = MicrosoftStatus::SignedOut;
    s.microsoft_expired = true;
}

/// A sign-in code is waiting while the sheet is closed.
pub fn assignments_pending(s: &mut App) {
    microsoft_code(s);
    s.ms.open = false;
}

/// The Microsoft sheet while the code is requested.
pub fn microsoft_starting(s: &mut App) {
    assignments_empty_disconnected(s);
    s.ms.open = true;
}

/// The Microsoft sheet showing the device code: `HK4PXQ7NB` with 14:32 left of its lifetime.
pub fn microsoft_code(s: &mut App) {
    assignments_empty_disconnected(s);
    s.microsoft = MicrosoftStatus::AwaitingCode {
        user_code: "HK4PXQ7NB".to_owned(),
        verification_uri: "https://login.microsoft.com/device".to_owned(),
        expires_at: timeline::add_minutes(s.now, 15).unwrap_or(s.now)
            - jiff::Span::new().seconds(28),
    };
    s.ms.open = true;
    s.restart_countdown();
}

/// The Microsoft sheet after a failed sign-in of the given category.
fn microsoft_failed(s: &mut App, error: MicrosoftSignInError) {
    assignments_empty_disconnected(s);
    s.microsoft_error = Some(error);
    s.ms.open = true;
}

/// The school's policy blocks device sign-in.
pub fn microsoft_error(s: &mut App) {
    microsoft_failed(s, MicrosoftSignInError::Blocked);
}

/// Studica changed its Teams app.
pub fn microsoft_error_update(s: &mut App) {
    microsoft_failed(s, MicrosoftSignInError::FunctionKey);
}

/// The code expired before it was entered.
pub fn microsoft_error_expired(s: &mut App) {
    microsoft_failed(s, MicrosoftSignInError::Expired);
}

/// The Microsoft sheet after a successful sign-in.
pub fn microsoft_connected(s: &mut App) {
    assignments_empty_disconnected(s);
    s.microsoft = MicrosoftStatus::SignedIn;
    s.ms.open = true;
}

/// Absence with everything: the total below the marked line with two subjects above it and a
/// subject with no figures, the chart, the table and the calculator.
pub fn absence(s: &mut App) {
    base(s);
    connected_with_statistics(s);
    s.set_view(View::Absence);
}

/// Grades with everything: the two upcoming tests and exams, a grade history and a trend per
/// subject, the average and the calculator.
pub fn grades(s: &mut App) {
    base(s);
    connected_with_statistics(s);
    s.set_view(View::Grades);
}

/// The what-if calculator with a few coming lessons marked as missed: the estimate beside the
/// current figures.
pub fn absence_whatif(s: &mut App) {
    absence(s);
    let marks = [(2, 2), (2, 3), (3, 0), (4, 0)];
    for (day, slot) in marks {
        s.toggle_whatif(demo::lesson_id(day, slot));
    }
}

/// The grade calculator with three hypothetical grades added: the new average, overall and per
/// subject, beside the current one, and the answer to "what do I need?".
pub fn grades_whatif(s: &mut App) {
    grades(s);
    for (subject, value) in [("Matematik A", 12), ("Fysik B", 10), ("Historie B", 7)] {
        s.grade_whatif.add(subject.to_owned(), value);
    }
    s.grade_whatif.target_tenths = 85;
    s.grade_whatif.count = 3;
}

/// Never connected to Microsoft and no exams published: explains why and offers to connect.
pub fn absence_empty_disconnected(s: &mut App) {
    base(s);
    s.snapshot.exams.clear();
    s.set_view(View::Absence);
}

/// Connected, but the first statistics sync has not delivered anything.
pub fn absence_empty_connected(s: &mut App) {
    base(s);
    s.snapshot.exams.clear();
    s.microsoft = MicrosoftStatus::SignedIn;
    s.set_view(View::Absence);
}

/// The Microsoft session ran out while earlier absence and grades are still on screen.
pub fn absence_expired(s: &mut App) {
    absence(s);
    s.microsoft = MicrosoftStatus::SignedOut;
    s.microsoft_expired = true;
}

/// The session ran out and nothing was ever synced.
pub fn absence_expired_empty(s: &mut App) {
    absence_empty_disconnected(s);
    s.microsoft_expired = true;
}

/// A sign-in code is waiting while the sheet is closed.
pub fn absence_pending(s: &mut App) {
    microsoft_code(s);
    s.set_view(View::Absence);
    s.ms.open = false;
}

/// The grades with their histories: no exams and no absence figures, so the page opens on the
/// grades.
pub fn grades_history(s: &mut App) {
    base(s);
    connected_with_statistics(s);
    s.snapshot.exams.clear();
    s.absence = None;
    s.set_view(View::Grades);
}

/// Published tests and exams without the Microsoft account: they come from the schedule, so
/// they show above the connect prompt of the Grades view.
pub fn exams(s: &mut App) {
    base(s);
    s.set_view(View::Grades);
}

pub fn expired(s: &mut App) {
    base(s);
    s.session = Session::Expired;
}

/// The schedule with the sidebar collapsed to the 56 px icon rail.
pub fn week_rail(s: &mut App) {
    base(s);
    s.settings.sidebar_collapsed = true;
}

pub fn settings(s: &mut App) {
    base(s);
    s.open_settings();
}

/// Settings after a successful calendar export.
pub fn settings_calendar(s: &mut App) {
    base(s);
    s.calendar_export = crate::app::CalendarExport::Saved(42);
    s.open_settings();
}

/// Settings with the school Microsoft account connected.
pub fn settings_microsoft(s: &mut App) {
    base(s);
    s.microsoft = MicrosoftStatus::SignedIn;
    s.open_settings();
}

pub fn login_username(s: &mut App) {
    base(s);
    s.open_login();
}

/// A pinned challenge: the scripted flow stays on it, so the snapshot is stable.
fn login_challenge(s: &mut App, step: DemoStep) {
    login_username(s);
    s.login.username = rune::TextEdit::new("demo.student");
    s.login_demo(step);
}

pub fn login_openapp(s: &mut App) {
    login_challenge(s, DemoStep::OpenApp);
}

pub fn login_codeapp(s: &mut App) {
    login_challenge(s, DemoStep::Code);
}

/// QR frame 1 of 2, held.
pub fn login_qr(s: &mut App) {
    login_challenge(s, DemoStep::Qr);
    s.login.qr.pin(0);
}

/// QR frame 2 of 2, held.
pub fn login_qr_b(s: &mut App) {
    login_challenge(s, DemoStep::Qr);
    s.login.qr.pin(1);
}

pub fn login_approving(s: &mut App) {
    login_challenge(s, DemoStep::Approving);
}

pub fn login_rejected(s: &mut App) {
    login_challenge(s, DemoStep::Rejected);
}

pub fn login_expired(s: &mut App) {
    login_challenge(s, DemoStep::Expired);
}

pub fn login_botcheck(s: &mut App) {
    login_username(s);
    s.login.error = Some(LoginError::BotCheck);
}

pub fn login_signing_in(s: &mut App) {
    login_username(s);
    s.login = crate::app::Login::real();
    s.login.signing_in();
}

pub fn login_school(s: &mut App) {
    login_username(s);
    s.login = crate::app::Login::real();
    s.login.show_schools(vec![
        SchoolChoice {
            code: "school-one".to_owned(),
            name: "School Example One".to_owned(),
        },
        SchoolChoice {
            code: "school-two".to_owned(),
            name: "School Example Two".to_owned(),
        },
    ]);
}

/// A network failure: the generic error with a retry.
pub fn login_offline(s: &mut App) {
    login_challenge(s, DemoStep::Offline);
}

/// MitID did not recognise the username: the one failure shown beside the field.
pub fn login_unknown_user(s: &mut App) {
    login_username(s);
    s.login.username = rune::TextEdit::new("demo.studnet");
    s.login.error = Some(LoginError::UnknownUser);
}

/// The account has no MitID app: nothing to retry.
pub fn login_no_app(s: &mut App) {
    login_username(s);
    s.login.username = rune::TextEdit::new("demo.student");
    s.login.error = Some(LoginError::NoApp);
}

/// Real mode (no demo controls), pinned to `step`: the sign-in exactly as it ships.
fn login_real(s: &mut App, step: DemoStep) {
    login_username(s);
    s.login = crate::app::Login::real();
    s.login.username = rune::TextEdit::new("demo.student");
    s.login.show(step);
}

pub fn login_real_username(s: &mut App) {
    login_username(s);
    s.login = crate::app::Login::real();
}

pub fn login_real_openapp(s: &mut App) {
    login_real(s, DemoStep::OpenApp);
}

pub fn login_real_qr(s: &mut App) {
    login_real(s, DemoStep::Qr);
    s.login.qr.pin(0);
}

pub fn login_real_qr_b(s: &mut App) {
    login_real(s, DemoStep::Qr);
    s.login.qr.pin(1);
}

pub fn login_real_codeapp(s: &mut App) {
    login_real(s, DemoStep::Code);
}

pub fn login_real_approving(s: &mut App) {
    login_real(s, DemoStep::Approving);
}

pub fn login_real_rejected(s: &mut App) {
    login_real(s, DemoStep::Offline);
    s.login.fail(LoginError::Rejected);
}

/// The phone layout (`ui::phone`), which only the Android build turns on. Render these at a
/// phone size: `cargo run -p lectica -- --snap out.png --scene phone-day --size 412x915`.
fn phone(s: &mut App) {
    base(s);
    s.phone = true;
}

pub fn phone_day(s: &mut App) {
    phone(s);
    s.set_mode(Mode::Day);
}

pub fn phone_week(s: &mut App) {
    phone(s);
}

pub fn phone_day_busy(s: &mut App) {
    day_busy(s);
    s.phone = true;
}

pub fn phone_palette(s: &mut App) {
    phone_day(s);
    connected_with_work(s);
    connected_with_statistics(s);
    s.open_palette();
}

pub fn phone_palette_query(s: &mut App) {
    phone_palette(s);
    s.palette.query = rune::TextEdit::new("mat");
}

pub fn phone_changes(s: &mut App) {
    changes(s);
    s.phone = true;
}

pub fn phone_assignments(s: &mut App) {
    assignments(s);
    s.phone = true;
}

pub fn phone_homework(s: &mut App) {
    homework(s);
    s.phone = true;
}

pub fn phone_dashboard(s: &mut App) {
    dashboard(s);
    s.phone = true;
}

pub fn phone_grades(s: &mut App) {
    grades(s);
    s.phone = true;
}

/// The phone's More sheet open over the dashboard, with an unread change behind it.
pub fn phone_more(s: &mut App) {
    phone_dashboard(s);
    s.toggle_more();
}

/// The phone on Grades, a view behind More: the More tab reads as current.
pub fn phone_more_current(s: &mut App) {
    phone_grades(s);
    s.toggle_more();
}

pub fn phone_absence_whatif(s: &mut App) {
    absence_whatif(s);
    s.phone = true;
}

pub fn phone_grades_whatif(s: &mut App) {
    grades_whatif(s);
    s.phone = true;
}

pub fn phone_absence(s: &mut App) {
    absence(s);
    s.phone = true;
}

pub fn phone_settings(s: &mut App) {
    settings(s);
    s.phone = true;
}

pub fn phone_detail(s: &mut App) {
    detail(s);
    s.phone = true;
    s.set_mode(Mode::Day);
}

/// The phone's calendar sheet over the agenda, Day mode.
pub fn phone_picker(s: &mut App) {
    picker_day(s);
    s.phone = true;
}

/// The phone's calendar sheet in Week mode (the shown week is the selection).
pub fn phone_picker_week(s: &mut App) {
    picker(s);
    s.phone = true;
}

/// The phone's calendar on a six-row month.
pub fn phone_picker_month_end(s: &mut App) {
    picker_month_end(s);
    s.phone = true;
}

/// The phone's Microsoft sign-in dialog while the code is requested.
pub fn phone_microsoft_starting(s: &mut App) {
    microsoft_starting(s);
    s.phone = true;
}

/// The phone's Microsoft sign-in dialog showing the device code.
pub fn phone_microsoft_code(s: &mut App) {
    microsoft_code(s);
    s.phone = true;
}

/// The phone's Microsoft sign-in dialog after a failure.
pub fn phone_microsoft_error(s: &mut App) {
    microsoft_error(s);
    s.phone = true;
}

/// The phone's Microsoft sign-in dialog after a retryable failure.
pub fn phone_microsoft_error_expired(s: &mut App) {
    microsoft_error_expired(s);
    s.phone = true;
}

/// The phone's Microsoft sign-in dialog once connected.
pub fn phone_microsoft_connected(s: &mut App) {
    microsoft_connected(s);
    s.phone = true;
}

/// A scene under the light palette (Settings > Appearance > Light), whatever the OS prefers.
fn light(s: &mut App, scene: fn(&mut App)) {
    scene(s);
    s.settings.theme = ThemePref::Light;
}

pub fn week_light(s: &mut App) {
    light(s, week);
}

pub fn week_busy_light(s: &mut App) {
    light(s, week_busy);
}

pub fn detail_light(s: &mut App) {
    light(s, detail);
}

pub fn changes_light(s: &mut App) {
    light(s, changes);
}

pub fn assignments_light(s: &mut App) {
    light(s, assignments);
}

pub fn dashboard_light(s: &mut App) {
    light(s, dashboard);
}

pub fn homework_light(s: &mut App) {
    light(s, homework);
}

pub fn grades_light(s: &mut App) {
    light(s, grades);
}

pub fn phone_dashboard_light(s: &mut App) {
    light(s, phone_dashboard);
}

pub fn phone_more_light(s: &mut App) {
    light(s, phone_more);
}

pub fn dashboard_ar(s: &mut App) {
    arabic(s, dashboard);
}

pub fn homework_ar(s: &mut App) {
    arabic(s, homework);
}

pub fn grades_ar(s: &mut App) {
    arabic(s, grades);
}

pub fn phone_more_ar(s: &mut App) {
    arabic(s, phone_more);
}

pub fn logout_ar(s: &mut App) {
    arabic(s, logout);
}

pub fn absence_light(s: &mut App) {
    light(s, absence);
}

pub fn settings_light(s: &mut App) {
    light(s, settings);
}

pub fn login_qr_light(s: &mut App) {
    light(s, login_qr);
}

pub fn microsoft_code_light(s: &mut App) {
    light(s, microsoft_code);
}

pub fn picker_light(s: &mut App) {
    light(s, picker);
}

pub fn phone_day_light(s: &mut App) {
    light(s, phone_day);
}

pub fn phone_detail_light(s: &mut App) {
    light(s, phone_detail);
}

pub fn phone_settings_light(s: &mut App) {
    light(s, phone_settings);
}

pub fn phone_picker_light(s: &mut App) {
    light(s, phone_picker);
}

pub fn phone_microsoft_code_light(s: &mut App) {
    light(s, phone_microsoft_code);
}

pub fn phone_microsoft_error_light(s: &mut App) {
    light(s, phone_microsoft_error);
}

#[allow(clippy::type_complexity)]
pub const ALL: &[(&str, fn(&mut App))] = &[
    ("dashboard", dashboard),
    ("dashboard-disconnected", dashboard_disconnected),
    ("dashboard-quiet", dashboard_quiet),
    ("dashboard-light", dashboard_light),
    ("dashboard-ar", dashboard_ar),
    ("logout", logout),
    ("logout-ar", logout_ar),
    ("homework", homework),
    ("homework-empty-connected", homework_empty_connected),
    ("homework-light", homework_light),
    ("homework-ar", homework_ar),
    ("grades", grades),
    ("grades-light", grades_light),
    ("grades-ar", grades_ar),
    ("phone-dashboard", phone_dashboard),
    ("phone-dashboard-light", phone_dashboard_light),
    ("phone-homework", phone_homework),
    ("phone-grades", phone_grades),
    ("phone-more", phone_more),
    ("phone-more-current", phone_more_current),
    ("phone-more-light", phone_more_light),
    ("phone-more-ar", phone_more_ar),
    ("week", week),
    ("day", day),
    ("week-busy", week_busy),
    ("day-busy", day_busy),
    ("picker", picker),
    ("picker-day", picker_day),
    ("picker-month-end", picker_month_end),
    ("detail", detail),
    ("homework-detail", homework_detail),
    ("week-light", week_light),
    ("week-busy-light", week_busy_light),
    ("detail-light", detail_light),
    ("changes-light", changes_light),
    ("assignments-light", assignments_light),
    ("absence-light", absence_light),
    ("settings-light", settings_light),
    ("login-qr-light", login_qr_light),
    ("microsoft-code-light", microsoft_code_light),
    ("picker-light", picker_light),
    ("phone-day-light", phone_day_light),
    ("phone-detail-light", phone_detail_light),
    ("phone-settings-light", phone_settings_light),
    ("phone-picker-light", phone_picker_light),
    ("phone-microsoft-code-light", phone_microsoft_code_light),
    ("phone-microsoft-error-light", phone_microsoft_error_light),
    ("phone-picker", phone_picker),
    ("phone-picker-week", phone_picker_week),
    ("phone-picker-month-end", phone_picker_month_end),
    ("phone-microsoft-starting", phone_microsoft_starting),
    ("phone-microsoft-code", phone_microsoft_code),
    ("phone-microsoft-error", phone_microsoft_error),
    (
        "phone-microsoft-error-expired",
        phone_microsoft_error_expired,
    ),
    ("phone-microsoft-connected", phone_microsoft_connected),
    ("palette", palette),
    ("palette-query", palette_query),
    ("palette-room", palette_room),
    ("palette-empty", palette_empty),
    ("changes", changes),
    ("assignments", assignments),
    ("assignments-open", assignments_open),
    (
        "assignments-empty-disconnected",
        assignments_empty_disconnected,
    ),
    ("assignments-empty-connected", assignments_empty_connected),
    ("assignments-expired", assignments_expired),
    (
        "assignments-expired-with-work",
        assignments_expired_with_work,
    ),
    ("assignments-pending", assignments_pending),
    ("microsoft-starting", microsoft_starting),
    ("microsoft-code", microsoft_code),
    ("microsoft-error", microsoft_error),
    ("microsoft-error-update", microsoft_error_update),
    ("microsoft-error-expired", microsoft_error_expired),
    ("microsoft-connected", microsoft_connected),
    ("absence", absence),
    ("absence-whatif", absence_whatif),
    ("grades-whatif", grades_whatif),
    ("absence-empty-disconnected", absence_empty_disconnected),
    ("absence-empty-connected", absence_empty_connected),
    ("absence-expired", absence_expired),
    ("absence-expired-empty", absence_expired_empty),
    ("absence-pending", absence_pending),
    ("grades-history", grades_history),
    ("exams", exams),
    ("expired", expired),
    ("week-rail", week_rail),
    ("settings", settings),
    ("settings-calendar", settings_calendar),
    ("settings-microsoft", settings_microsoft),
    ("login-username", login_username),
    ("login-openapp", login_openapp),
    ("login-codeapp", login_codeapp),
    ("login-qr", login_qr),
    ("login-qr-b", login_qr_b),
    ("login-approving", login_approving),
    ("login-rejected", login_rejected),
    ("login-expired", login_expired),
    ("login-botcheck", login_botcheck),
    ("login-signing-in", login_signing_in),
    ("login-school", login_school),
    ("login-offline", login_offline),
    ("login-unknown-user", login_unknown_user),
    ("login-no-app", login_no_app),
    ("login-real-username", login_real_username),
    ("login-real-openapp", login_real_openapp),
    ("login-real-qr", login_real_qr),
    ("login-real-qr-b", login_real_qr_b),
    ("login-real-codeapp", login_real_codeapp),
    ("login-real-approving", login_real_approving),
    ("login-real-rejected", login_real_rejected),
    ("phone-day", phone_day),
    ("phone-week", phone_week),
    ("phone-day-busy", phone_day_busy),
    ("phone-changes", phone_changes),
    ("phone-assignments", phone_assignments),
    ("phone-absence", phone_absence),
    ("phone-absence-whatif", phone_absence_whatif),
    ("phone-grades-whatif", phone_grades_whatif),
    ("phone-settings", phone_settings),
    ("phone-detail", phone_detail),
    ("phone-palette", phone_palette),
    ("phone-palette-query", phone_palette_query),
];
