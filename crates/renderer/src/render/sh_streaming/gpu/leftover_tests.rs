//! An SH drain on what the running level's drain left of the frame: its time
//! and the rest of the one landing bound.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::time::Duration;

use postretro_level_loader::{DrainBounds, ShLeft};

use super::*;
use crate::render::sh_streaming::drain_limits::{DrainLimits, LimitedStep, SH_DRAIN_TIME_BUDGET};

fn beside(left: ShLeft) -> ShDrainBatch {
    ShDrainBatch {
        bounds: DrainBounds::Left(left),
        ..ShDrainBatch::default()
    }
}

// The running level's landing comes out of the frame's one bound: beside it a
// drain lands the slices that fit the rest, none with none left, where a drain
// of its own would always land one.
#[test]
fn a_drain_lands_no_slice_past_what_the_running_level_left_of_the_bound() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH leftover landing") else {
        return;
    };
    let bound = SliceBound {
        bytes: 1024,
        copies: 2,
    };
    let map = eight_clusters();
    let mut rig = Rig::new(&device, raw, map, LandingPolicy::Bounded, bound);
    rig.drain(&[0, 1, 2, 3]).unwrap();
    rig.wait_idle();
    let mut land = |landed_bytes, landed_copies| {
        let before = rig.log().len();
        let left = ShLeft {
            time: SH_DRAIN_TIME_BUDGET,
            landed_bytes,
            landed_copies,
            zeroes: true,
        };
        rig.drain_batch(beside(left), &[]).unwrap();
        let landed = &rig.log()[before..];
        let copies: u64 = landed.iter().map(|slice| u64::from(slice.copies)).sum();
        assert!(landed_copies + copies <= u64::from(bound.copies) || landed_copies == 0);
        landed.len()
    };
    assert_eq!(land(bound.bytes, u64::from(bound.copies)), 0);
    assert_eq!(
        land(4 * bound.bytes, 0),
        0,
        "past the bound, a raised drain's"
    );
    assert!(land(0, 0) > 0, "all of it left");
    rig.land_everything();
}

// With no time left no step takes a record: the ready cluster waits placed
// nowhere and the departure stays, and the running level's own drain on the
// same clock still takes its first of each.
#[test]
fn a_drain_on_a_spent_clock_takes_no_record_of_any_step() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH leftover clock") else {
        return;
    };
    let mut rig = Rig::new(&device, raw, eight_clusters(), LandingPolicy::Bounded, WIDE);
    rig.install_and_promote(&[0]);
    rig.f.state.limits = DrainLimits::play();
    rig.f.state.targets.remove(&0);
    let departing = |bounds| ShDrainBatch {
        bounds,
        evictions: vec![0],
        ..ShDrainBatch::default()
    };
    let none = ShLeft {
        time: Duration::ZERO,
        landed_bytes: 0,
        landed_copies: 0,
        zeroes: true,
    };
    let outcome = rig
        .drain_batch(departing(DrainBounds::Left(none)), &[1])
        .unwrap();
    assert_eq!(rig.f.state.last_drain_work.records, [0; LimitedStep::COUNT]);
    assert!(outcome.placed.is_empty() && outcome.evicted.is_empty());
    assert_eq!(outcome.waiting.len(), 1, "back with the controller, owned");

    let limits = DrainLimits {
        time: Some(Duration::ZERO),
        ..DrainLimits::play()
    };
    rig.f.state.limits = limits;
    rig.drain_batch(departing(DrainBounds::Play), &[1]).unwrap();
    let records = rig.f.state.last_drain_work.records;
    assert!(records[LimitedStep::Eviction as usize] > 0, "{records:?}");
    assert!(records[LimitedStep::Placement as usize] > 0, "{records:?}");
}
