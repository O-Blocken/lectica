//! Allocation budgets for the Schedule view, measured with `dhat`.
//!
//! `dhat` replaces the global allocator of the whole `lectica` lib test binary, not only of these
//! two tests: every allocation made by any `cargo test -p lectica --lib` test goes through it. The
//! wrapper adds bookkeeping to each allocation (counter updates, plus allocation-site tracking
//! while a profiler is running), so the entire lib suite runs slower than with the system
//! allocator, including tests that never look at the numbers. Scoping the allocator to these tests
//! alone would mean moving them into their own test binary; the module is kept in the lib because
//! it needs the private `view` and `scenes` items, and the cost is paid knowingly.
//!
//! Its counters are process wide, so a measurement is only exact while no other test runs. The
//! budget test therefore re-runs itself in a child process that executes only `measure_week_view`
//! on one thread. The `Profiler` is built in `testing()` mode, which keeps the profile in memory;
//! a profiler without it writes `dhat-heap.json` into the working directory (that file is
//! git-ignored). Run `cargo test -p lectica alloc_tests -- --nocapture` to print the measured
//! numbers.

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
    // A leading newline: the harness has printed "test <name> ... " without one, so the
    // parent's line filter would otherwise only see the idle frame.
    println!("\nweek view rebuild: {rebuild_blocks} allocations, {rebuild_bytes} bytes");
    println!("\nweek view idle frame: {idle_blocks} allocations, {idle_bytes} bytes");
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

/// Measured 2,647 allocations per rebuild in this test's runtime (1536x864, scale 1.0, dark),
/// the same figure as before the assignment and absence work added its rows to the views;
/// 2,845 before `i18n::fmt` stopped building a `Vec` per call. Most of the rest are Rune's own
/// element nodes. The budget keeps about 35 % over the measured value: wide enough that another
/// machine's glyph cache or font metrics do not fail it, tight enough that one new allocation
/// per element does.
const REBUILD_BLOCKS: u64 = 3_575;

/// An idle frame measured 3 allocations (416 bytes): Rune's per-frame bookkeeping, not the view.
/// The budget stays at 16 deliberately, because an idle frame must not rebuild anything; only a
/// per-frame leak the size of a rebuild would ever approach it.
const IDLE_BLOCKS: u64 = 16;
