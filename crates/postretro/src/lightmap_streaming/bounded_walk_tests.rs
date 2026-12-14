//! AC 27's controller half (P43): a rolled-back batch costs its own deltas, not a
//! reset of every target, and a refusal lift costs the thresholds an outcome
//! crossed, not a walk of every block; each at N and 2N blocks.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_loader::LightmapDrainBatch;

use super::drain::target_walk;
use super::refusal_lift::lift_work;
use super::*;
use crate::lightmap_streaming::test_fixtures::*;

/// Blocks per size: N, then 2N.
const SIZES: [u32; 2] = [256, 512];

/// `n` cells in a row, cell c owning block c and baking only itself.
fn line(n: u32) -> Rig {
    let rows: Vec<(u32, u32, u32)> = (0..n).map(|cell| (cell, cell, 0)).collect();
    let blocks = (0..n)
        .map(|block| BlockSpec::standard(block, block, 64, true))
        .collect();
    Rig::new(blocks, residency_set(n, &rows, 32), None)
}

/// Every cell drawn from cell 0, so every block is targeted, the targets
/// sent, and then a batch that drops `dropped` of them.
fn rig_with_a_delta_batch(n: u32, dropped: u32) -> (Rig, LightmapDrainBatch, Vec<u32>) {
    let mut rig = line(n);
    let all: Vec<u32> = (0..n).collect();
    let first = rig.portal(0, &all).unwrap();
    assert!(first.target_reset.is_some(), "the generation's first batch");
    rig.install_all(&first, headroom(u64::from(n)));
    let kept: Vec<u32> = (dropped + 1..n).collect();
    let batch = rig.portal(0, &kept).unwrap();
    (rig, batch, kept)
}

// A rolled-back batch's target changes go back to what was sent before it
// and ride the next batch as deltas: the same changes, no reset, and no walk
// of every target.
#[test]
fn a_rolled_back_batch_resends_its_own_deltas_at_both_sizes() {
    const DROPPED: u32 = 6;
    for n in SIZES {
        let (mut rig, failed, kept) = rig_with_a_delta_batch(n, DROPPED);
        assert!(failed.target_reset.is_none());
        assert_eq!(failed.target_remove, (1..=DROPPED).collect::<Vec<_>>());
        rig.controller.abort_drain();

        let walked = target_walk();
        let batch = rig.portal(0, &kept).expect("no outcome is outstanding");
        let walked = target_walk() - walked;
        eprintln!("AC 27 target reset at {n} blocks: the batch after a rollback walked {walked}");
        assert!(batch.target_reset.is_none(), "{n}: no reset");
        assert_eq!(
            batch.target_remove, failed.target_remove,
            "{n}: the same removals"
        );
        assert_eq!(batch.target_set, failed.target_set, "{n}: the same sets");
        assert!(
            walked <= u64::from(DROPPED) * 2,
            "{n}: {walked} targets walked"
        );
    }
}

// A change made after the failed batch nets against what the renderer holds
// once that batch rolls back: a removal the controller takes back before the
// next batch sends nothing.
#[test]
fn a_change_after_a_rolled_back_batch_nets_against_the_renderers_targets() {
    let (mut rig, failed, _) = rig_with_a_delta_batch(SIZES[0], 2);
    assert_eq!(failed.target_remove, vec![1, 2]);
    rig.controller.abort_drain();
    // Block 1 is drawn again: the renderer still targets it, as before.
    let kept: Vec<u32> = std::iter::once(1).chain(3..SIZES[0]).collect();
    let batch = rig.portal(0, &kept).unwrap();
    assert!(batch.target_reset.is_none());
    assert_eq!(batch.target_remove, vec![2]);
    assert!(batch.target_set.is_empty());
}

// A failed reset batch is sent again as a reset: the renderer's generation
// never took it.
#[test]
fn a_rolled_back_reset_batch_is_sent_again_as_a_reset() {
    let mut rig = line(SIZES[0]);
    let first = rig.portal(0, &[]).unwrap();
    assert!(first.target_reset.is_some());
    rig.controller.abort_drain();
    let again = rig.portal(0, &[]).unwrap();
    assert_eq!(again.target_reset, first.target_reset);
}

/// `n` blocks all refused by both pools, each at its own headroom, then one
/// outcome's rise that crosses `crossed` of their thresholds. Returns index
/// entries examined and blocks lifted.
fn lift_of(n: u32, crossed: u32) -> (u64, usize) {
    let mut rig = line(n);
    let controller = &mut rig.controller;
    let slot_texels = controller.map.facts(0).texels;
    for block in 0..n {
        let slot = &mut controller.slots[block as usize];
        slot.phase = BlockPhase::Refused;
        slot.refused_by = PerPool::both(true);
        slot.refused_headroom = PerPool::from_fn(|kind| u64::from(block) * slot_texels[kind]);
        controller.refused_blocks += 1;
        controller.file_refusal(block);
    }
    // Block b lifts once each pool holds (b + 1) slots: a rise to `crossed`
    // slots lifts blocks 0 .. crossed.
    let before = PerPool::both(0);
    let after = PerPool::from_fn(|kind: PoolKind| u64::from(crossed) * slot_texels[kind]);
    let work = lift_work();
    controller.unrefuse_with_room(before, after);
    let lifted = (0..n)
        .filter(|&block| controller.phase(block) == BlockPhase::Absent)
        .count();
    (lift_work() - work, lifted)
}

#[test]
fn a_refusal_lift_examines_the_crossed_thresholds_alone_at_both_sizes() {
    const CROSSED: u32 = 5;
    for n in SIZES {
        let (examined, lifted) = lift_of(n, CROSSED);
        eprintln!("AC 27 refusal lift at {n} blocks: {examined} entries examined, {lifted} lifted");
        assert_eq!(lifted, CROSSED as usize, "{n}");
        // Each crossed block is found once per pool that rose.
        assert!(
            examined <= 2 * u64::from(CROSSED),
            "{n}: {examined} examined"
        );
    }
}
