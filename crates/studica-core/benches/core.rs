//! Benchmarks for the hot paths of the core: the schedule diff, notification coalescing and
//! loading a week from the SQLite cache. Run with `cargo bench -p studica-core`.
//!
//! The data is a synthetic, anonymized school week shaped like the demo schedule: five days of
//! six lessons each, with rooms and teachers, and a second snapshot of the same week in which
//! every kind of change happened to a handful of lessons.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use divan::{Bencher, black_box};
use jiff::civil::{Date, DateTime, date};
use studica_core::{
    Cache, Lesson, LessonId, LessonStatus, ScheduleSnapshot, TimeRange, coalesce, diff,
};

fn main() {
    divan::main();
}

const MONDAY: Date = date(2026, 12, 7);
const SUBJECTS: [&str; 6] = [
    "Matematik A",
    "Dansk A",
    "Engelsk B",
    "Samfundsfag B",
    "Fysik C",
    "Idraet C",
];
const STARTS: [(i8, i8); 6] = [(8, 15), (10, 0), (11, 45), (13, 0), (14, 45), (16, 0)];

fn week() -> ScheduleSnapshot {
    let mut lessons = Vec::new();
    for day in 0..5_i8 {
        let d = MONDAY
            .checked_add(jiff::Span::new().days(i64::from(day)))
            .unwrap();
        for (slot, (hour, minute)) in STARTS.iter().enumerate() {
            let start = d.at(*hour, *minute, 0, 0);
            let end = start.checked_add(jiff::Span::new().minutes(90)).unwrap();
            lessons.push(Lesson {
                id: LessonId(format!("bench-{day}-{slot}")),
                subject: SUBJECTS[(slot + day as usize) % SUBJECTS.len()].to_owned(),
                time: TimeRange::new(start, end),
                rooms: vec![format!("{}", 200 + slot * 3 + day as usize)],
                teachers: vec!["ABC".to_owned()],
                status: LessonStatus::Normal,
                note: (slot == 2).then(|| "Medbring computer".to_owned()),
                has_homework: slot % 2 == 0,
            });
        }
    }
    ScheduleSnapshot {
        from: MONDAY,
        to: MONDAY.checked_add(jiff::Span::new().days(6)).unwrap(),
        lessons,
        calendar_events: Vec::new(),
        exams: Vec::new(),
    }
}

/// The same week after a busy morning at the school office: every event kind occurs, several
/// of them on more than one lesson so coalescing has something to merge.
fn changed_week() -> ScheduleSnapshot {
    let mut next = week();
    for (index, lesson) in next.lessons.iter_mut().enumerate() {
        match index % 6 {
            0 if index < 12 => lesson.status = LessonStatus::Cancelled,
            1 if index < 12 => lesson.rooms = vec!["B204".to_owned()],
            2 if index < 12 => {
                lesson.time = TimeRange::new(
                    lesson
                        .time
                        .start
                        .checked_add(jiff::Span::new().minutes(30))
                        .unwrap(),
                    lesson
                        .time
                        .end
                        .checked_add(jiff::Span::new().minutes(30))
                        .unwrap(),
                );
            }
            3 if index < 12 => lesson.teachers = vec!["XYZ".to_owned()],
            4 if index < 12 => lesson.note = Some("Flyttet til aulaen".to_owned()),
            _ => {}
        }
    }
    let start = MONDAY.at(17, 45, 0, 0);
    next.lessons.push(Lesson {
        id: LessonId("bench-extra".to_owned()),
        subject: "Vejledning".to_owned(),
        time: TimeRange::new(
            start,
            start.checked_add(jiff::Span::new().minutes(45)).unwrap(),
        ),
        rooms: vec!["Moedelokale".to_owned()],
        teachers: vec!["KLM".to_owned()],
        status: LessonStatus::Normal,
        note: None,
        has_homework: false,
    });
    next
}

fn now() -> DateTime {
    MONDAY.at(7, 30, 0, 0)
}

#[divan::bench]
fn diff_unchanged_week(bencher: Bencher) {
    let (prev, next) = (week(), week());
    bencher.bench(|| diff(black_box(&prev), black_box(&next)));
}

#[divan::bench]
fn diff_changed_week(bencher: Bencher) {
    let (prev, next) = (week(), changed_week());
    bencher.bench(|| diff(black_box(&prev), black_box(&next)));
}

#[divan::bench]
fn coalesce_changed_week(bencher: Bencher) {
    let events = diff(&week(), &changed_week());
    assert!(events.len() > 10, "the bench week must produce many events");
    bencher.bench(|| coalesce(black_box(&events), now()));
}

#[divan::bench]
fn coalesce_single_event(bencher: Bencher) {
    let events = diff(&week(), &changed_week());
    let one = &events[..1];
    bencher.bench(|| coalesce(black_box(one), now()));
}

#[divan::bench]
fn cache_load_week(bencher: Bencher) {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path().join("bench.db")).unwrap();
    let snapshot = week();
    cache.save_snapshot(&snapshot).unwrap();
    bencher.bench_local(|| {
        cache
            .load_snapshot(black_box(snapshot.from), black_box(snapshot.to))
            .unwrap()
    });
}

#[divan::bench]
fn cache_save_week(bencher: Bencher) {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::open(dir.path().join("bench.db")).unwrap();
    let snapshot = week();
    bencher.bench_local(|| cache.save_snapshot(black_box(&snapshot)).unwrap());
}
