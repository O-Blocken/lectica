//! Allocation budgets for the Schedule view, measured with `dhat`.
//!
//! `dhat` replaces the global allocator for this test binary, and its counters are process wide,
//! so a measurement is only exact while no other test runs. The budget test therefore re-runs
//! itself in a child process that executes only `measure_week_view` on one thread. Run
//! `cargo test -p lectica alloc_tests -- --nocapture` to print the measured numbers.

use super::view;
use crate::app::{self, App};
use crate::scenes;
use rune::{Env, Runtime};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

const CHILD_ENV: &str = "LECTICA_ALLOC_BUDGET_CHILD";
const MEASURE: &str = "ui::alloc_tests::measure_week_view";

fn week_runtime() -> Runtime<App> {
    let mut app = App::fixed_demo();
    scenes::week(&mut app);
    let env = Env {
        system_dark: true,
        scale: 1.0,
    };
    let mut rt = Runtime::new(app, view, (1536.0, 864.0), env);
    rt.poll = Some(app::poll);
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

fn allocations_of(f: impl FnOnce()) -> (u64, u64) {
    let before = dhat::HeapStats::get();
    f();
    let after = dhat::HeapStats::get();
    (
        after.total_blocks - before.total_blocks,
        after.total_bytes - before.total_bytes,
    )
}

#[test]
fn measure_week_view() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let mut rt = week_runtime();
    let _profiler = dhat::Profiler::builder().testing().build();
    // One more warm rebuild so memo tables and glyph caches are populated.
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let (rebuild_blocks, rebuild_bytes) = allocations_of(|| {
        rt.invalidate();
        rt.frame(1.0 / 60.0);
    });
    let (idle_blocks, idle_bytes) = allocations_of(|| {
        rt.frame(1.0 / 60.0);
    });
    println!("week view rebuild: {rebuild_blocks} allocations, {rebuild_bytes} bytes");
    println!("week view idle frame: {idle_blocks} allocations, {idle_bytes} bytes");
    dhat::assert!(
        rebuild_blocks <= REBUILD_BLOCKS,
        "{rebuild_blocks} allocations"
    );
    dhat::assert!(idle_blocks <= IDLE_BLOCKS, "{idle_blocks} allocations");
}

/// Re-runs `measure_week_view` alone so other tests cannot add to the counters.
#[test]
fn week_view_allocations_stay_within_budget() {
    let exe = std::env::current_exe().expect("test executable");
    let output = std::process::Command::new(exe)
        .args([MEASURE, "--exact", "--test-threads=1", "--nocapture"])
        .env(CHILD_ENV, "1")
        .output()
        .expect("child test run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for line in stdout.lines().filter(|line| line.starts_with("week view")) {
        println!("{line}");
    }
}

/// Measured 2,845 allocations per rebuild before `i18n::fmt` stopped building a `Vec` per call,
/// 2,647 after; most of the rest are Rune's own element nodes. An idle frame re-runs nothing.
const REBUILD_BLOCKS: u64 = 3_000;
const IDLE_BLOCKS: u64 = 16;
