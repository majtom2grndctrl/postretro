//! Target slices follow the clock (owner ruling): the controller sizes each
//! play slice as the slice allotment over its estimate of the renderer's
//! cost a target unit, which starts at the slower target's measured cost so
//! a slice carries 256 until a cost is measured, and the renderer applies
//! every unit it is sent (streaming-frame-bounds--lightmap-and-probes AC 24,
//! 25, as amended).
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool: Hold, Reset)

use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome};

use super::target_slice_fixtures::*;
use super::*;
use crate::lightmap_streaming::test_fixtures::*;

/// The slower target's measured cost a unit, which buys 256 a slice.
const SLOWER: u64 = SLOWER_TARGET_NS_PER_TARGET_UNIT;

/// The slice the controller's current cost estimate buys.
fn bought(rig: &Rig) -> usize {
    let cost = rig.controller.target_unit_cost_ps();
    usize::try_from(TARGET_SLICE_ALLOTMENT_NS * 1_000 / cost)
        .unwrap()
        .max(1)
}

/// Play frames of the teleport from A to B until every unit is sent, each
/// batch's unit count beside the size in force when it was built.
fn teleport_slices(slices: &mut Slices) -> Vec<(usize, usize)> {
    let mut lens = Vec::new();
    while lens.is_empty() || !nothing_outstanding(&slices.rig) {
        assert!(lens.len() < 32, "the slices never end");
        let size = slices.size();
        let units = slices.frame(B, &drawn_at_b()).0;
        lens.push((units.len(), size));
    }
    lens
}

// Before any measurement a play slice carries 256: the estimate starts at
// the slower target's measured cost, so a fresh controller's first play
// batch over 600 targets carries 256 of them as its reset.
#[test]
fn before_any_measurement_a_play_slice_carries_256() {
    let mut slices = Slices::new();
    assert_eq!(slices.rig.controller.target_unit_cost_ps(), SLOWER * 1_000);
    assert_eq!(slices.size(), TARGET_UNITS_PER_DRAIN);
    assert_eq!(TARGET_UNITS_PER_DRAIN, 256);
    let units = slices.frame(A, &[]).0;
    assert_eq!(units.len(), 256);
}

// The allotment is what 256 units take at the slower target's measured
// cost, so the slower target's cost keeps the slice at 256.
#[test]
fn the_slower_targets_measured_cost_buys_256_a_slice() {
    assert_eq!(
        TARGET_SLICE_ALLOTMENT_NS,
        256 * SLOWER_TARGET_NS_PER_TARGET_UNIT
    );
    let mut slices = Slices::settled_at_a();
    assert_eq!(
        slices.rig.controller.target_unit_cost_ps(),
        SLOWER * 1_000,
        "the entry's reset read the same cost"
    );
    let lens = teleport_slices(&mut slices);
    assert!(lens.iter().all(|&(_, size)| size == 256), "{lens:?}");
    assert_eq!(lens.iter().map(|&(units, _)| units).sum::<usize>(), 1200);
}

// A measured cost sizes the next slice: each outcome's units and time move
// the estimate, and the batch built after it carries what the estimate
// buys, never more. The model's targets equal sent after every outcome.
#[test]
fn a_measured_cost_sizes_the_next_slice() {
    let mut slices = Slices::settled_at_a();
    slices.unit_ns = Some(SLOWER * 3);
    let (first, size) = (slices.frame(B, &drawn_at_b()).0, 256);
    assert_eq!(first.len(), size, "built before the dearer reading");
    let after = bought(&slices.rig);
    assert_eq!(after, 128, "one reading rises at most twice over");
    let second = slices.frame(B, &drawn_at_b()).0;
    assert_eq!(second.len(), after);
    let third_size = bought(&slices.rig);
    assert_eq!(third_size, 85, "the second reading reaches the cost");
    slices.unit_ns = Some(SLOWER / 2);
    let third = slices.frame(B, &drawn_at_b()).0;
    assert_eq!(third.len(), third_size);
    let fourth_size = bought(&slices.rig);
    assert!(
        fourth_size > third_size && fourth_size < 256,
        "a cheaper reading falls slowly: {fourth_size}"
    );
    assert_eq!(slices.frame(B, &drawn_at_b()).0.len(), fourth_size);
}

// A slower cost gives smaller slices and a faster one larger, every unit
// sent once in slice order whatever the size. A slower cost arrives whole
// within the rise cap; a faster one is approached an eighth of the gap a
// reading, so its slices grow drain by drain.
#[test]
fn a_slower_cost_gives_smaller_slices_and_a_faster_one_larger() {
    let lens_at = |unit_ns| {
        let mut slices = Slices::settled_at_a_costing(Some(unit_ns));
        let lens = teleport_slices(&mut slices);
        assert!(lens.iter().all(|&(units, size)| units <= size), "{lens:?}");
        lens.into_iter().map(|(units, _)| units).collect::<Vec<_>>()
    };
    // The teleport's 1200 units in slices of `size`.
    let chunks = |size: usize| {
        let mut lens = vec![size; 1200 / size];
        lens.extend(Some(1200 % size).filter(|&rest| rest > 0));
        lens
    };
    assert_eq!(lens_at(SLOWER), chunks(256));
    assert_eq!(lens_at(SLOWER * 2), chunks(128));
    let faster = lens_at(SLOWER / 2);
    assert_eq!(faster.iter().sum::<usize>(), 1200);
    let full = &faster[..faster.len() - 1];
    assert!(full[0] > 256, "{faster:?}");
    assert!(full.windows(2).all(|pair| pair[0] < pair[1]), "{faster:?}");
}

// The first batch after a hold carries no more than that drain's size:
// with a cost that buys 128, the hold's netted teleport goes 128 first.
#[test]
fn the_first_batch_after_a_hold_carries_no_more_than_that_drains_size() {
    let mut rig = level();
    let batch = rig.settling_portal(A, &[]).unwrap();
    let units = batch.target_units();
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            installed: batch.ready.iter().map(|pair| pair.block).collect(),
            pool: headroom(8),
            target_units_applied: units,
            target_apply_ns: units as u64 * SLOWER * 2,
            ..LightmapDrainOutcome::default()
        })
        .unwrap();
    rig.controller.cancel_in_flight();
    rig.requests.clear();
    let quiet = |batch: &LightmapDrainBatch, held| LightmapDrainOutcome {
        pool: headroom(8),
        held,
        target_units_applied: batch.target_units(),
        ..LightmapDrainOutcome::default()
    };
    let batch = rig.portal(A, &[]).unwrap();
    rig.controller.apply_outcome(quiet(&batch, true)).unwrap();
    for (camera, last) in [(B, false), (C, false), (B, true)] {
        let batch = rig.portal(camera, &drawn_at_b()).unwrap();
        assert!(!batch.carries_work(), "a held batch carries nothing");
        rig.controller.apply_outcome(quiet(&batch, !last)).unwrap();
    }
    let size = rig.controller.play_slice_size();
    assert_eq!(size, 128);
    let batch = rig.portal(B, &drawn_at_b()).unwrap();
    assert_eq!(batch.target_units(), size, "the first batch after the hold");
}

// Applied equals sent: an outcome that applied fewer or more target units
// than its batch carried is a contract error, and changes nothing.
#[test]
fn an_outcome_that_applied_other_than_it_was_sent_is_refused() {
    let mut slices = Slices::settled_at_a();
    let batch = slices.rig.portal(B, &drawn_at_b()).unwrap();
    let sent = batch.target_units();
    assert_eq!(sent, 256);
    for applied in [sent - 1, sent + 1] {
        let error = slices
            .rig
            .controller
            .apply_outcome(LightmapDrainOutcome {
                pool: headroom(8),
                target_units_applied: applied,
                target_apply_ns: 1,
                ..LightmapDrainOutcome::default()
            })
            .unwrap_err();
        assert!(
            matches!(error, LightmapResidencyError::InvalidDrainOutcome(_)),
            "{error:?}"
        );
    }
    assert_eq!(
        slices.rig.controller.target_unit_cost_ps(),
        SLOWER * 1_000,
        "a refused outcome prices nothing"
    );
}
