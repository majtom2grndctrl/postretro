// Process-wide live, peak and largest-allocation byte counters, and the window
// that reads them. See: context/lib/testing_guide.md §Resource bounds
#![deny(unsafe_code)]

// Every update is `Relaxed`. All read-modify-writes on one atomic fall in a
// single total modification order whatever their ordering, so `fetch_add`
// returns the value LIVE held immediately before this grant, and adding the
// grant gives a value LIVE actually reached. The granting thread folds that
// value into PEAK with `fetch_max`, so PEAK is the maximum LIVE ever reached
// since the last reset: every rise is recorded by the thread that caused it,
// where sampling LIVE could miss a transient between two reads. No other data
// is published through these counters, so nothing stronger is needed. A
// reader that joins the measured threads before reading sees all their
// updates (coherence after happens-before).
//
// LIVE never under-counts the heap: a grant is reserved before the system call
// and a return is recorded after it. A failed grant is taken back and never
// folded into PEAK or LARGEST, so a null return counts nowhere.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// Bytes currently granted and not yet returned, process-wide.
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
/// The most `LIVE_BYTES` has reached since process start or the last window
/// open.
static PEAK_LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
/// The largest single successful grant since process start or the last window
/// open.
static LARGEST_ALLOCATION: AtomicUsize = AtomicUsize::new(0);
/// Set while a [`PeakWindow`] is open.
static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);

/// One allocation request, counted live before the system allocator answers.
#[derive(Clone, Copy)]
pub(super) struct Grant {
    bytes: usize,
    live_after: usize,
}

impl Grant {
    pub(super) fn reserve(bytes: usize) -> Self {
        let live_after = LIVE_BYTES.fetch_add(bytes, Relaxed).wrapping_add(bytes);
        Self { bytes, live_after }
    }

    /// Record the outcome: a granted request raises peak and largest; a
    /// refused one is taken back out of the live count.
    pub(super) fn settle(self, granted: bool) {
        if granted {
            PEAK_LIVE_BYTES.fetch_max(self.live_after, Relaxed);
            LARGEST_ALLOCATION.fetch_max(self.bytes, Relaxed);
        } else {
            LIVE_BYTES.fetch_sub(self.bytes, Relaxed);
        }
    }
}

/// Record `bytes` returned to the system allocator.
pub(super) fn release(bytes: usize) {
    LIVE_BYTES.fetch_sub(bytes, Relaxed);
}

/// A reading of the process-wide counters. Every thread's allocations count,
/// and opening a [`PeakWindow`] resets peak and largest, so in a shared test
/// process these are only lower bounds on this thread's own allocations.
#[derive(Clone, Copy, Debug)]
pub struct ProcessCounters {
    pub live_bytes: usize,
    pub peak_live_bytes: usize,
    pub largest_allocation: usize,
}

impl ProcessCounters {
    pub fn read() -> Self {
        Self {
            live_bytes: LIVE_BYTES.load(Relaxed),
            peak_live_bytes: PEAK_LIVE_BYTES.load(Relaxed),
            largest_allocation: LARGEST_ALLOCATION.load(Relaxed),
        }
    }
}

/// A peak-byte measurement window over the process-wide counters.
///
/// Opening it captures live bytes and resets peak to that figure and largest to
/// zero. The counters are process-wide: every thread's allocations count, so
/// only one window may be open at a time and the window opens only in a
/// process started by [`run_alone_in_process`](super::run_alone_in_process).
/// Both are checked at open. Read the figures after joining the measured
/// work's threads.
#[derive(Debug)]
pub struct PeakWindow {
    live_at_open: usize,
}

impl PeakWindow {
    /// Panics outside an alone-in-process run, while another window is open,
    /// or when [`CountingAllocator`](super::CountingAllocator) is not the
    /// global allocator. Allocates once (the allocator canary) before it
    /// captures the counters.
    pub fn open() -> Self {
        assert!(
            super::isolated::running_alone_in_process(),
            "alloc_probe: PeakWindow::open outside run_alone_in_process; the \
             process-wide counters would include other tests' threads"
        );
        assert!(
            super::counting_allocator_is_installed(),
            "alloc_probe: CountingAllocator is not the global allocator in this \
             test binary, so a PeakWindow would always read 0"
        );
        assert!(
            !WINDOW_OPEN.swap(true, Relaxed),
            "alloc_probe: a PeakWindow is already open; only one may be open at a time"
        );
        let live_at_open = LIVE_BYTES.load(Relaxed);
        PEAK_LIVE_BYTES.store(live_at_open, Relaxed);
        LARGEST_ALLOCATION.store(0, Relaxed);
        Self { live_at_open }
    }

    /// Live bytes when the window opened.
    pub fn live_at_open(&self) -> usize {
        self.live_at_open
    }

    /// The most live bytes reached since open, above the live bytes at open.
    pub fn peak_above_open(&self) -> usize {
        PEAK_LIVE_BYTES
            .load(Relaxed)
            .saturating_sub(self.live_at_open)
    }

    /// The largest single allocation (or realloc target size) since open.
    pub fn largest_since_open(&self) -> usize {
        LARGEST_ALLOCATION.load(Relaxed)
    }
}

impl Drop for PeakWindow {
    fn drop(&mut self) {
        WINDOW_OPEN.store(false, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alloc_probe::{AllocSnapshot, run_alone_in_process};
    use std::hint::black_box;

    const BLOCK: usize = 3 << 20;

    /// Positive control: a real heap allocation is counted by the per-thread
    /// counter and by every process-wide counter. Lower bounds only, since
    /// other test threads share the process.
    #[test]
    fn process_counters_count_a_real_allocation() {
        let snapshot = AllocSnapshot::arm();
        let block: Vec<u8> = black_box(Vec::with_capacity(BLOCK));
        let allocs = snapshot.allocs_since();
        let counters = ProcessCounters::read();
        drop(block);
        assert!(allocs > 0, "per-thread counter must observe the allocation");
        assert!(counters.live_bytes >= BLOCK, "{counters:?}");
        assert!(counters.peak_live_bytes >= BLOCK, "{counters:?}");
        assert!(counters.largest_allocation >= BLOCK, "{counters:?}");
    }

    #[test]
    fn peak_window_measures_above_open_alone_in_process() {
        run_alone_in_process(
            module_path!(),
            "peak_window_measures_above_open_alone_in_process",
            || {
                // Two blocks in turn: a freed block leaves the live count.
                let window = PeakWindow::open();
                drop(black_box(Vec::<u8>::with_capacity(BLOCK)));
                drop(black_box(Vec::<u8>::with_capacity(BLOCK)));
                let peak = window.peak_above_open();
                assert!((BLOCK..2 * BLOCK).contains(&peak), "peak {peak}");
                assert_eq!(window.largest_since_open(), BLOCK);
                assert_eq!(ProcessCounters::read().live_bytes, window.live_at_open());
                drop(window);

                // A growing realloc holds the old and new block while it copies.
                let window = PeakWindow::open();
                let mut grown = black_box(Vec::<u8>::with_capacity(BLOCK));
                grown.reserve_exact(2 * BLOCK);
                let peak = window.peak_above_open();
                drop(grown);
                assert!((3 * BLOCK..4 * BLOCK).contains(&peak), "peak {peak}");
                assert_eq!(window.largest_since_open(), 2 * BLOCK);
                assert_eq!(ProcessCounters::read().live_bytes, window.live_at_open());
                drop(window);

                // A refused allocation counts nowhere.
                let window = PeakWindow::open();
                let mut refused = Vec::<u8>::new();
                let snapshot = AllocSnapshot::arm();
                assert!(refused.try_reserve_exact(isize::MAX as usize).is_err());
                assert!(
                    snapshot.allocs_since() > 0,
                    "the request must reach the allocator"
                );
                assert!(
                    window.peak_above_open() < BLOCK,
                    "{:?}",
                    ProcessCounters::read()
                );
                assert!(
                    window.largest_since_open() < BLOCK,
                    "{:?}",
                    ProcessCounters::read()
                );
                assert_eq!(ProcessCounters::read().live_bytes, window.live_at_open());
            },
        );
    }

    #[test]
    #[should_panic(expected = "outside run_alone_in_process")]
    fn peak_window_refuses_a_shared_process() {
        let _ = PeakWindow::open();
    }
}
