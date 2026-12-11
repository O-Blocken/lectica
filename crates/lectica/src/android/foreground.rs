use std::sync::atomic::{AtomicUsize, Ordering};

/// Keeps the sync job out of the way of UI backend workers.
/// A count keeps a departing worker from clearing the state of a replacement worker.
pub(crate) struct Foreground {
    runs: AtomicUsize,
}

impl Foreground {
    pub(crate) const fn new() -> Self {
        Self {
            runs: AtomicUsize::new(0),
        }
    }

    pub(crate) fn enter(&self) -> ForegroundGuard<'_> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        ForegroundGuard(self)
    }

    pub(crate) fn running(&self) -> bool {
        self.runs.load(Ordering::SeqCst) != 0
    }
}

pub(crate) struct ForegroundGuard<'a>(&'a Foreground);

impl Drop for ForegroundGuard<'_> {
    fn drop(&mut self) {
        self.0.runs.fetch_sub(1, Ordering::SeqCst);
    }
}
