//! The schedule at every window size: the school day fits a maximised window, the large size
//! classes keep text whole, and the now-line stays on the lesson in progress.

use super::schedule::{self, Metrics, Size};
use super::view;
use crate::app::{self, App, Mode, View};
use crate::backend::{BackendConnection, BackendEvent, WindowData, WindowState};
use crate::scenes;
use crate::settings::LanguagePref;
use crate::timeline;
use rune::{ElementInfo, Env, Runtime};

/// The windows the schedule is checked at: the default, and the logical size of a maximised
/// window on a 1080p and a 1440p display at 100% and 125%.
const SIZES: [(f32, f32); 5] = [
    (1100.0, 720.0),
    (1536.0, 864.0),
    (1920.0, 1080.0),
    (2048.0, 1152.0),
    (2560.0, 1440.0),
];

type Scene = (&'static str, fn(&mut App));

const SCENES: [Scene; 4] = [
    ("week", scenes::week),
    ("day", scenes::day),
    ("week-busy", scenes::week_busy),
    ("day-busy", scenes::day_busy),
];

const PICKER_SCENES: [Scene; 3] = [
    ("picker", scenes::picker),
    ("picker-day", scenes::picker_day),
    ("picker-month-end", scenes::picker_month_end),
];

fn runtime_at(
    scene: fn(&mut App),
    size: (f32, f32),
    scale: f32,
    language: LanguagePref,
    text_scale: f32,
) -> Runtime<App> {
    let mut app = App::fixed_demo();
    scene(&mut app);
    if language != LanguagePref::English {
        app.set_language(language);
    }
    let env = Env {
        system_dark: true,
        scale,
    };
    let mut rt = Runtime::new(app, view, size, env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    if text_scale != 1.0 {
        rt.set_system_text_scale(text_scale);
    }
    // A changed zoom springs the column widths to their new size: let them land.
    for _ in 0..if text_scale == 1.0 { 4 } else { 90 } {
        rt.frame(1.0 / 60.0);
    }
    rt
}

fn rect_of(elements: &[ElementInfo], key: &str) -> Option<[f32; 4]> {
    elements
        .iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

fn is_block(e: &ElementInfo) -> bool {
    !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("lesson/"))
}

#[test]
fn the_hour_height_fits_the_school_day_to_the_window_with_a_floor_and_a_cap() {
    let week = |w: f32, h: f32, hours: i32| Metrics::new((w, h), 200.0, 5, hours, false).hour_h;
    // The default window and the 900x600 minimum keep today's 76 points per hour.
    assert_eq!(week(1100.0, 720.0, 8), schedule::MIN_HOUR_H);
    assert_eq!(week(900.0, 600.0, 8), schedule::MIN_HOUR_H);
    // A maximised window stretches the day over its height, whole points so the grid never
    // needs a scrollbar for rounding.
    for (w, h) in [(1536.0, 864.0), (1920.0, 1080.0), (2560.0, 1440.0)] {
        let m = Metrics::new((w, h), 200.0, 5, 8, false);
        assert_eq!(m.hour_h, m.hour_h.floor());
        let used = 48.0 + m.header_h + 16.0 + 8.0 * m.hour_h;
        assert!(used <= h && h - used < 8.0, "{w}x{h}: {used} of {h}");
    }
    // A long school day (07:00-18:00) cannot fit: the floor wins and the grid scrolls.
    assert_eq!(week(1920.0, 1080.0, 14), schedule::MIN_HOUR_H);
    // A tall display is capped.
    assert_eq!(week(3840.0, 2400.0, 8), schedule::MAX_HOUR_H);
}

#[test]
fn size_classes_follow_the_window() {
    assert_eq!(Size::of(1100.0, 720.0), Size::Regular);
    assert_eq!(Size::of(900.0, 600.0), Size::Regular);
    assert_eq!(Size::of(1366.0, 768.0), Size::Regular);
    assert_eq!(Size::of(1536.0, 824.0), Size::Large);
    assert_eq!(Size::of(1920.0, 1080.0), Size::Large);
    assert_eq!(Size::of(2560.0, 1440.0), Size::Huge);
    // A wide but short window is not large.
    assert_eq!(Size::of(2560.0, 700.0), Size::Regular);
}

#[test]
fn a_day_column_and_the_week_grid_are_capped_on_very_wide_windows() {
    let day = Metrics::new((2560.0, 1440.0), 200.0, 1, 8, true);
    assert_eq!(day.col_w, 960.0);
    assert_eq!(day.grid_w, Some(960.0 + day.gutter_w));
    let week = Metrics::new((2560.0, 1440.0), 200.0, 5, 8, false);
    assert!(week.grid_w.is_none(), "5 columns of 459 fill the window");
    let wide = Metrics::new((3840.0, 2160.0), 200.0, 5, 8, false);
    assert_eq!(wide.col_w, 640.0);
    assert!(wide.grid_w.is_some());
    // The small window is never capped.
    assert!(
        Metrics::new((1100.0, 720.0), 200.0, 1, 8, true)
            .grid_w
            .is_none()
    );
}

#[test]
fn a_squeezed_lane_falls_back_to_regular_type() {
    let large = Metrics::new((1920.0, 1080.0), 200.0, 5, 8, false);
    assert_eq!(large.size, Size::Large);
    assert_eq!(large.for_lane(320.0).size, Size::Large);
    let squeezed = large.for_lane(120.0);
    assert_eq!(squeezed.size, Size::Regular);
    assert_eq!(squeezed.hour_h, large.hour_h, "the time axis is the grid's");
    assert!(large.for_lane(90.0).pad_x < squeezed.pad_x);
}

#[test]
fn the_small_window_keeps_its_hour_pitch_and_scrolls_a_long_day() {
    let rt = runtime_at(
        scenes::week,
        (1100.0, 720.0),
        1.0,
        LanguagePref::English,
        1.0,
    );
    let elements = rt.elements();
    let pitch = |a: &str, b: &str| {
        let y = |text: &str| {
            elements
                .iter()
                .find(|e| !e.exiting && e.text.as_deref() == Some(text))
                .map(|e| e.rect[1])
        };
        y(b).zip(y(a)).map(|(b, a)| b - a)
    };
    assert_eq!(pitch("08:00", "09:00"), Some(schedule::MIN_HOUR_H));
    // 900x600 is shorter than the day: the grid is taller than its viewport and scrolls.
    let rt = runtime_at(
        scenes::week,
        (900.0, 600.0),
        1.0,
        LanguagePref::English,
        1.0,
    );
    let elements = rt.elements();
    let (grid, scroll) = (
        rect_of(&elements, "grid").map(|r| r[3]),
        rect_of(&elements, "schedule/scroll").map(|r| r[3]),
    );
    assert!(grid > scroll, "{grid:?} vs {scroll:?}");
}

/// In every large window, language and scene: the whole 08:00-16:00 day is on screen without
/// scrolling and fills the height, nothing is cut but a subject in a squeezed lane, every text
/// stays inside its block and the window, no two blocks overlap, rooms are whole and a missing
/// room draws nothing.
#[test]
fn large_windows_fit_the_day_and_keep_every_block_whole() {
    for size in SIZES {
        for (scale, text_scale) in [(1.0, 1.0), (1.25, 1.0), (1.0, 1.25)] {
            for language in [LanguagePref::English, LanguagePref::Danish] {
                for (name, scene) in SCENES {
                    let rt = runtime_at(scene, size, scale, language, text_scale);
                    let what =
                        format!("{name} {size:?} dpr {scale} text {text_scale} {language:?}");
                    let elements = rt.elements();
                    check_scene(&rt, &elements, &what, size, text_scale);
                }
            }
        }
    }
}

fn check_scene(
    rt: &Runtime<App>,
    elements: &[ElementInfo],
    what: &str,
    size: (f32, f32),
    zoom: f32,
) {
    let layout = (size.0 / zoom, size.1 / zoom);
    let (Some(grid), Some(scroll)) = (
        rect_of(elements, "grid"),
        rect_of(elements, "schedule/scroll"),
    ) else {
        panic!("{what}: the grid is laid out");
    };
    // The day fits (no scrolling) and leaves no dead band under it, unless the floor or the
    // cap decides the height.
    let hour_h = (grid[3] - 16.0) / 8.0;
    if (schedule::MIN_HOUR_H + 0.5..schedule::MAX_HOUR_H).contains(&hour_h) {
        assert!(
            grid[3] <= scroll[3] + 0.5 && scroll[3] - grid[3] < 8.0,
            "{what}: grid {grid:?} in viewport {scroll:?}"
        );
    }
    let scrolls = grid[3] > scroll[3] + 0.5;
    let blocks: Vec<_> = elements.iter().filter(|e| is_block(e)).collect();
    let shown = rt
        .state
        .snapshot
        .lessons
        .iter()
        .filter(|l| rt.state.mode == Mode::Week || l.time.date() == rt.state.anchor)
        .count();
    assert_eq!(blocks.len(), shown, "{what}");
    for e in elements.iter().filter(|e| !e.exiting && e.text.is_some()) {
        let text = e.text.as_deref().unwrap_or_default();
        let block = blocks.iter().find(|b| e.path.starts_with(&b.path));
        // A subject or a note may end in an ellipsis (the whole text is the accessible name and
        // the slide-over).
        let subject = rt
            .state
            .snapshot
            .lessons
            .iter()
            .any(|l| l.subject == text || l.note.as_deref() == Some(text));
        // A lane under 120 points (a lesson sharing a small column with two others) may
        // ellipsize anything; its full text is the accessible name and the slide-over.
        let squeezed = block.is_some_and(|b| b.rect[2] < 120.0);
        assert!(
            !e.text_cut || subject || squeezed,
            "{what}: {text:?} is cut ({:?})",
            e.rect
        );
        // (Only the schedule's own text is held to the window, and to its height only when
        // the grid fits it: a scrolling grid has text below the fold.)
        assert!(
            !e.path.contains("/schedule/")
                || (e.rect[0] + e.rect[2] <= layout.0 + 0.5
                    && (scrolls || e.rect[1] + e.rect[3] <= layout.1 + 0.5)),
            "{what}: {text:?} leaves the window: {:?}",
            e.rect
        );
        if let Some(b) = block {
            let (b, r) = (b.rect, e.rect);
            assert!(
                r[0] >= b[0] - 0.5
                    && r[1] >= b[1] - 0.5
                    && r[0] + r[2] <= b[0] + b[2] + 0.5
                    && r[1] + r[3] <= b[1] + b[3] + 0.5,
                "{what}: {text:?} {r:?} escapes its block {b:?}"
            );
        }
        // A missing room is not drawn as a dash.
        assert!(
            block.is_none() || text != "—",
            "{what}: a dash for a missing room or teacher"
        );
    }
    for (i, a) in blocks.iter().enumerate() {
        for b in &blocks[i + 1..] {
            let ox = (a.rect[0] + a.rect[2]).min(b.rect[0] + b.rect[2]) - a.rect[0].max(b.rect[0]);
            let oy = (a.rect[1] + a.rect[3]).min(b.rect[1] + b.rect[3]) - a.rect[1].max(b.rect[1]);
            assert!(
                !(ox > 1.0 && oy > 1.0),
                "{what}: {:?} overlaps {:?}",
                a.key,
                b.key
            );
        }
    }
    // Rooms read whole: every lesson's room list is on screen uncut.
    for lesson in rt
        .state
        .snapshot
        .lessons
        .iter()
        .filter(|l| !l.rooms.is_empty())
        .filter(|l| rt.state.mode == Mode::Week || l.time.date() == rt.state.anchor)
    {
        let rooms = lesson.rooms.join(", ");
        let key = format!("lesson/{}", lesson.id.0);
        let Some(block) = elements.iter().find(|e| e.key.as_deref() == Some(&key)) else {
            panic!("{what}: {key} is on screen");
        };
        let found = elements
            .iter()
            .any(|e| e.path.starts_with(&block.path) && e.text.as_deref() == Some(rooms.as_str()));
        // A block too short for the room still shows it in the meta line; only blocks with room
        // for a row of their own are held to it.
        if block.rect[3] >= 66.0 && block.rect[2] >= 120.0 && !what.starts_with("day") {
            let meta = elements.iter().any(|e| {
                e.path.starts_with(&block.path)
                    && e.text.as_deref().is_some_and(|t| t.contains(&rooms))
            });
            assert!(
                found || meta,
                "{what}: rooms {rooms:?} of {key} are on screen"
            );
        }
        if found && block.rect[2] >= 120.0 {
            let cut = elements.iter().any(|e| {
                e.path.starts_with(&block.path)
                    && e.text.as_deref() == Some(rooms.as_str())
                    && e.text_cut
            });
            assert!(!cut, "{what}: rooms {rooms:?} of {key} are cut");
        }
    }
}

/// The grid draws the week the backend served for the anchor, keeps the weeks it already has
/// while it revalidates them, and ignores an answer for a week the user has left.
#[test]
fn navigating_beyond_the_scheduled_window_serves_each_week_from_its_own_window() {
    let mut app = App::fixed_demo();
    // The app starts on the dashboard; these tests browse the schedule.
    app.set_view(View::Schedule);
    let (connection, mut commands, events) = BackendConnection::test_connection();
    app.backend = Some(connection);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, (1100.0, 720.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let blocks = |rt: &Runtime<App>| -> Vec<String> {
        rt.elements()
            .iter()
            .filter(|e| is_block(e))
            .filter_map(|e| e.key.clone())
            .collect()
    };
    let window = |from: &str, to: &str, ids: &[&str]| {
        let day = |text: &str| -> jiff::civil::Date { text.parse().unwrap() };
        let lessons = ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let monday = day(from);
                let date = timeline::add_days(monday, i as i32);
                studica_core::model::Lesson {
                    id: studica_core::model::LessonId((*id).to_owned()),
                    subject: format!("Subject {id}"),
                    time: studica_core::model::TimeRange::new(
                        date.at(8, 15, 0, 0),
                        date.at(9, 45, 0, 0),
                    ),
                    rooms: Vec::new(),
                    teachers: Vec::new(),
                    status: studica_core::model::LessonStatus::Normal,
                    note: None,
                    has_homework: false,
                }
            })
            .collect();
        BackendEvent::Window(WindowData {
            snapshot: studica_core::model::ScheduleSnapshot {
                from: day(from),
                to: day(to),
                lessons,
                calendar_events: Vec::new(),
                exams: Vec::new(),
            },
            state: WindowState::Ready,
        })
    };
    let settle = |rt: &mut Runtime<App>| {
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
        }
    };
    let asked = |commands: &mut tokio::sync::mpsc::Receiver<crate::backend::BackendCommand>| {
        let mut windows = Vec::new();
        while let Ok(crate::backend::BackendCommand::LoadWindow { from, to }) = commands.try_recv()
        {
            windows.push((from.to_string(), to.to_string()));
        }
        windows
    };

    // The shown week is held by the scheduled snapshot: nothing is requested.
    assert!(!blocks(&rt).is_empty());
    assert!(asked(&mut commands).is_empty());

    // One week on: requested at once, and the grid shows nothing of the week it does not have.
    rt.click("period/next");
    settle(&mut rt);
    assert_eq!(
        asked(&mut commands),
        [("2026-12-14".to_owned(), "2026-12-20".to_owned())]
    );
    assert!(blocks(&rt).is_empty(), "{:?}", blocks(&rt));
    events
        .try_send(window("2026-12-14", "2026-12-20", &["w51-a", "w51-b"]))
        .unwrap();
    settle(&mut rt);
    assert_eq!(blocks(&rt), ["lesson/w51-a", "lesson/w51-b"]);

    // Two weeks on, then the first week's answer arrives late: it must not be drawn.
    rt.click("period/next");
    settle(&mut rt);
    assert_eq!(
        asked(&mut commands),
        [("2026-12-21".to_owned(), "2026-12-27".to_owned())]
    );
    events
        .try_send(window("2026-12-14", "2026-12-20", &["late"]))
        .unwrap();
    settle(&mut rt);
    assert!(
        blocks(&rt).is_empty(),
        "a stale answer is not drawn: {:?}",
        blocks(&rt)
    );
    events
        .try_send(window("2026-12-21", "2026-12-27", &["w52-a"]))
        .unwrap();
    settle(&mut rt);
    assert_eq!(blocks(&rt), ["lesson/w52-a"]);

    // Back one week: the answer from before is on screen at once while it is revalidated.
    rt.click("period/prev");
    settle(&mut rt);
    assert_eq!(
        blocks(&rt),
        ["lesson/late"],
        "the newest answer for that week"
    );
    assert_eq!(
        asked(&mut commands),
        [("2026-12-14".to_owned(), "2026-12-20".to_owned())]
    );

    // Back in the scheduled window the demo week is drawn again, from the scheduled snapshot.
    rt.click("period/prev");
    settle(&mut rt);
    assert_eq!(blocks(&rt).len(), rt.state.snapshot.lessons.len());
    assert!(asked(&mut commands).is_empty());
}

/// A week whose fetch failed must not be described as a known-empty school week.
#[test]
fn unavailable_browsed_week_offers_retry_instead_of_claiming_no_lessons() {
    let mut app = App::fixed_demo();
    // The app starts on the dashboard; these tests browse the schedule.
    app.set_view(View::Schedule);
    let (connection, mut commands, events) = BackendConnection::test_connection();
    app.backend = Some(connection);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, (1100.0, 720.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.click("period/next");
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    while commands.try_recv().is_ok() {}

    events
        .try_send(BackendEvent::Window(WindowData {
            snapshot: studica_core::model::ScheduleSnapshot {
                from: "2026-12-14".parse().unwrap(),
                to: "2026-12-20".parse().unwrap(),
                lessons: Vec::new(),
                calendar_events: Vec::new(),
                exams: Vec::new(),
            },
            state: WindowState::Unavailable,
        }))
        .unwrap();
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("could not be loaded"), "{tree}");
    assert!(!tree.contains("no lessons"), "{tree}");
    assert!(!tree.contains("No lessons"), "{tree}");

    rt.click("schedule/window-retry");
    let retried = commands.try_recv().is_ok();
    assert!(retried, "Retry requests the same week again");
}

/// The calendar popover at the small default window, a 1080p window and the owner's 2048x1152
/// at 125%: every text whole, the dialog inside the window and beside its button, seven columns
/// of equal width, and six weeks of seven days in order.
#[test]
fn the_calendar_fits_every_window_without_cut_text() {
    for size in [(900.0, 600.0), (1100.0, 720.0), (1920.0, 1080.0), SIZES[3]] {
        for (scale, text_scale) in [(1.0, 1.0), (1.25, 1.0), (1.0, 1.25), (1.0, 1.5)] {
            for language in [LanguagePref::English, LanguagePref::Danish] {
                for (name, scene) in PICKER_SCENES {
                    let rt = runtime_at(scene, size, scale, language, text_scale);
                    let what =
                        format!("{name} {size:?} dpr {scale} text {text_scale} {language:?}");
                    let elements = rt.elements();
                    check_picker(&elements, &what, size, text_scale);
                }
            }
        }
    }
}

fn check_picker(elements: &[ElementInfo], what: &str, size: (f32, f32), zoom: f32) {
    let layout = (size.0 / zoom, size.1 / zoom);
    let Some(panel) = rect_of(elements, "picker") else {
        panic!("{what}: the calendar is laid out");
    };
    assert!(
        panel[0] >= -0.5
            && panel[1] >= -0.5
            && panel[0] + panel[2] <= layout.0 + 0.5
            && panel[1] + panel[3] <= layout.1 + 0.5,
        "{what}: the dialog {panel:?} leaves the window {layout:?}"
    );
    let Some(trigger) = rect_of(elements, "period/calendar") else {
        panic!("{what}: the calendar button is laid out");
    };
    // Right-aligned under its button; a narrow window clamps it 8 points inside instead.
    let right = (trigger[0] + trigger[2]).min(layout.0 - 8.0);
    assert!(
        (panel[1] - (trigger[1] + trigger[3])).abs() < 24.0
            && (panel[0] + panel[2] - right).abs() < 1.5,
        "{what}: the dialog {panel:?} sits under its button {trigger:?}"
    );
    for e in elements.iter().filter(|e| !e.exiting && e.text.is_some()) {
        if !e.path.contains("picker") {
            continue;
        }
        let text = e.text.as_deref().unwrap_or_default();
        assert!(!e.text_cut, "{what}: {text:?} is cut ({:?})", e.rect);
        assert!(
            e.rect[0] >= panel[0] - 0.5
                && e.rect[0] + e.rect[2] <= panel[0] + panel[2] + 0.5
                && e.rect[1] >= panel[1] - 0.5
                && e.rect[1] + e.rect[3] <= panel[1] + panel[3] + 0.5,
            "{what}: {text:?} {:?} escapes the dialog {panel:?}",
            e.rect
        );
    }
    // The grid: 42 cells of one size, in rows of seven, each number inside its cell.
    let cells: Vec<&ElementInfo> = elements
        .iter()
        .filter(|e| {
            !e.exiting
                && e.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("picker/day/"))
        })
        .collect();
    assert_eq!(cells.len(), 42, "{what}");
    for cell in &cells {
        assert!(
            (cell.rect[2] - cells[0].rect[2]).abs() < 0.5
                && (cell.rect[3] - cells[0].rect[3]).abs() < 0.5,
            "{what}: {:?} differs in size",
            cell.key
        );
        let number = elements.iter().find(|e| {
            !e.exiting && e.path.starts_with(&cell.path) && e.text.is_some() && e.path != cell.path
        });
        if let Some(number) = number {
            assert!(
                number.rect[0] >= cell.rect[0] - 0.5
                    && number.rect[0] + number.rect[2] <= cell.rect[0] + cell.rect[2] + 0.5,
                "{what}: {:?} escapes its cell",
                cell.key
            );
        }
    }
    let mut keys: Vec<&str> = cells.iter().filter_map(|c| c.key.as_deref()).collect();
    let sorted = {
        let mut copy = keys.clone();
        copy.sort_unstable();
        copy
    };
    assert_eq!(keys, sorted, "{what}: the days are in calendar order");
    keys.dedup();
    assert_eq!(keys.len(), 42, "{what}");
    for row in cells.chunks(7) {
        assert!(
            row.iter().all(|c| (c.rect[1] - row[0].rect[1]).abs() < 0.5),
            "{what}: a week is one row"
        );
        assert!(
            row.windows(2).all(|pair| pair[1].rect[0] > pair[0].rect[0]),
            "{what}: a week runs left to right"
        );
    }
}

#[test]
fn the_now_line_stays_on_the_lesson_in_progress_at_every_size() {
    // 10:20 falls 15 of the 90 minutes into the 10:05 Matematik A lesson.
    for size in SIZES {
        for (name, scene) in [("week", scenes::week as fn(&mut App)), ("day", scenes::day)] {
            let rt = runtime_at(scene, size, 1.0, LanguagePref::English, 1.0);
            let elements = rt.elements();
            let (Some(block), Some(pill)) = (
                rect_of(&elements, "lesson/demo-2-1"),
                rect_of(&elements, "grid/now-pill"),
            ) else {
                panic!("{name} {size:?}: lesson and now pill are laid out");
            };
            let want = block[1] - 1.0 + (block[3] + 2.0) * 15.0 / 90.0;
            let at = pill[1] + pill[3] / 2.0;
            assert!(
                (at - want).abs() < 1.5,
                "{name} {size:?}: now pill at {at}, lesson says {want}"
            );
            // The line itself is the pill's row of today's cell.
            let line = rect_of(&elements, "now/2026-12-09").map(|r| r[1] + 4.0);
            assert!(
                line.is_some_and(|y| (y - at).abs() < 1.5),
                "{name} {size:?}: line {line:?} vs pill {at}"
            );
        }
    }
}

#[test]
fn the_day_view_is_centred_and_capped_instead_of_stretched() {
    let rt = runtime_at(
        scenes::day,
        (2560.0, 1440.0),
        1.0,
        LanguagePref::English,
        1.0,
    );
    let elements = rt.elements();
    let (Some(grid), Some(scroll)) = (
        rect_of(&elements, "grid"),
        rect_of(&elements, "schedule/scroll"),
    ) else {
        panic!("grid");
    };
    assert!(grid[2] <= 960.0 + 72.0 + 0.5, "{grid:?}");
    let left = grid[0] - scroll[0];
    let right = scroll[0] + scroll[2] - (grid[0] + grid[2]);
    assert!((left - right).abs() < 1.5, "centred: {left} vs {right}");
    // The block is as wide as the capped column, not the window.
    let block = rect_of(&elements, "lesson/demo-2-0");
    assert!(block.is_some_and(|b| b[2] < 960.0));
    // The week keeps five equal columns that fill the window.
    let rt = runtime_at(
        scenes::week,
        (2560.0, 1440.0),
        1.0,
        LanguagePref::English,
        1.0,
    );
    let elements = rt.elements();
    let widths: Vec<f32> = ["07", "08", "09", "10", "11"]
        .iter()
        .filter_map(|d| rect_of(&elements, &format!("day/2026-12-{d}")))
        .map(|r| r[2])
        .collect();
    assert_eq!(widths.len(), 5);
    assert!(widths.iter().all(|w| (w - widths[0]).abs() < 1.0));
    assert!(widths[0] > 400.0, "{widths:?}");
}
