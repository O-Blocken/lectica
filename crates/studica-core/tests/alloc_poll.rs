//! Allocation budget for one background poll cycle (fetch -> diff -> persist) over unchanged data.
//!
//! `dhat` replaces the global allocator, so this lives in its own test binary with exactly one
//! `#[test]`: a second profiler or a parallel test would pollute the counters. The bounds are
//! deliberately above the measured numbers so only a real regression trips them. Run with
//! `cargo test -p studica-core --test alloc_poll -- --nocapture` to print the measured values.

mod common;

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;

use common::{datetime, lesson};
use jiff::civil::Date;
use rand::SeedableRng;
use rand::rngs::StdRng;
use studica_core::{
    Cache, Lesson, PollMessage, PollOutcome, Poller, ScheduleSnapshot, ScheduleSource, SourceError,
    fetch_window,
};
use tokio::sync::mpsc;

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Hands out pre-built snapshots so cloning them never counts against the poll under test.
struct QueueSource(Mutex<VecDeque<ScheduleSnapshot>>);

impl ScheduleSource for QueueSource {
    fn fetch(
        &self,
        _from: Date,
        _to: Date,
    ) -> impl Future<Output = Result<ScheduleSnapshot, SourceError>> + Send {
        let next = self
            .0
            .lock()
            .map(|mut queue| queue.pop_front())
            .unwrap_or(None)
            .ok_or(SourceError::Unauthorized);
        async move { next }
    }
}

/// Ten school days over two weeks, five lessons a day, like a busy gymnasium schedule.
fn fortnight(from: Date, to: Date) -> ScheduleSnapshot {
    let mut lessons: Vec<Lesson> = Vec::new();
    let mut day = from;
    while day <= to {
        if day.weekday().to_monday_zero_offset() < 5 {
            for slot in 0..5 {
                let start = format!("{day}T{:02}:00:00", 8 + slot * 2);
                let end = format!("{day}T{:02}:45:00", 8 + slot * 2);
                let id = format!("lesson-{}", lessons.len());
                lessons.push(lesson(&id, &start, &end));
            }
        }
        let Ok(next) = day.tomorrow() else { break };
        day = next;
    }
    ScheduleSnapshot {
        from,
        to,
        lessons,
        calendar_events: Vec::new(),
        exams: Vec::new(),
    }
}

#[test]
fn unchanged_poll_cycle_stays_within_its_allocation_budget() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let now = datetime("2026-12-09T10:00:00");
    let (from, to) = fetch_window(now).expect("window");
    let responses: VecDeque<ScheduleSnapshot> = (0..4).map(|_| fortnight(from, to)).collect();
    let (sender, _receiver) = mpsc::channel::<PollMessage>(16);
    let cache = Cache::open_in_memory().expect("cache");
    let mut poller = Poller::new(QueueSource(Mutex::new(responses)), cache, sender);
    let mut rng = StdRng::seed_from_u64(7);

    let _profiler = dhat::Profiler::builder().testing().build();

    // The first sync stores the baseline; the next ones see the same schedule again.
    let baseline = runtime
        .block_on(poller.sync(now, &mut rng))
        .expect("baseline");
    assert!(matches!(baseline, PollOutcome::Baseline { .. }));
    // One extra unchanged cycle warms prepared statements and SQLite's page cache.
    let warm = runtime.block_on(poller.sync(now, &mut rng)).expect("warm");
    assert!(matches!(warm, PollOutcome::Synced { events: 0, .. }));

    let before = dhat::HeapStats::get();
    let outcome = runtime
        .block_on(poller.sync(now, &mut rng))
        .expect("unchanged");
    let after = dhat::HeapStats::get();
    assert!(matches!(outcome, PollOutcome::Synced { events: 0, .. }));

    let blocks = after.total_blocks - before.total_blocks;
    let bytes = after.total_bytes - before.total_bytes;
    println!("unchanged poll cycle: {blocks} allocations, {bytes} bytes");

    // For reference only: what a poll that did find changes pays to load the previous window
    // and what cloning that snapshot (as every snapshot handed to the UI is) costs.
    let before = dhat::HeapStats::get();
    let loaded = poller.cache().load_snapshot(from, to).expect("load");
    let mid = dhat::HeapStats::get();
    let copy = loaded.clone();
    let end = dhat::HeapStats::get();
    println!(
        "load_snapshot of {} lessons: {} allocations; clone: {} allocations",
        copy.lessons.len(),
        mid.total_blocks - before.total_blocks,
        end.total_blocks - mid.total_blocks
    );
    dhat::assert!(blocks <= BUDGET_BLOCKS, "{blocks} allocations");
    dhat::assert!(bytes <= BUDGET_BYTES, "{bytes} bytes allocated");
}

/// Measured 866 allocations and 78,253 bytes before unchanged polls skipped the diff and the
/// rewrite; 9 and 406 after. The budgets leave room for a few more but fail on any per-lesson work.
const BUDGET_BLOCKS: u64 = 40;
const BUDGET_BYTES: u64 = 4096;
