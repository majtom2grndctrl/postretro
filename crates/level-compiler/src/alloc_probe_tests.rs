// Controls for the counting allocator installed at the `prl-build` root.
// See: context/lib/testing_guide.md §Resource bounds

use std::hint::black_box;

use postretro_sim::alloc_probe::{
    AllocSnapshot, PeakWindow, ProcessCounters, run_alone_in_process,
};

const BLOCK: usize = 3 << 20;

/// Positive control: a real heap allocation is counted by the per-thread
/// counter and by every process-wide counter, or every allocation and peak
/// assertion in this binary is dead. Lower bounds only, since other test
/// threads share the process.
#[test]
fn probe_counts_a_real_allocation() {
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

/// The peak window, through the alone-in-process helper, in this binary.
#[test]
fn peak_window_measures_above_open_alone_in_process() {
    run_alone_in_process(
        module_path!(),
        "peak_window_measures_above_open_alone_in_process",
        || {
            let window = PeakWindow::open();
            let held = black_box(Vec::<u8>::with_capacity(BLOCK));
            drop(black_box(Vec::<u8>::with_capacity(2 * BLOCK)));
            let peak = window.peak_above_open();
            drop(held);
            assert!((3 * BLOCK..4 * BLOCK).contains(&peak), "peak {peak}");
            assert_eq!(window.largest_since_open(), 2 * BLOCK);
            assert_eq!(ProcessCounters::read().live_bytes, window.live_at_open());
        },
    );
}
