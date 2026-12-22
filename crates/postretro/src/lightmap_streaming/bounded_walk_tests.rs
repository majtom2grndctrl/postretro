//! AC 27's controller half (P43): a rolled-back batch costs its own deltas, not a
//! reset of every target, and a refusal lift costs the thresholds an outcome
//! crossed, not a walk of every block; each at N and 2N blocks.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_loader::LightmapDrainBatch;
use postretro_render_cpu::lightmap_pool::LightmapPoolModel;

use super::refusal_lift::lift_work;
use super::target_slice::target_walk;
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
    // The rest of the reset's slices.
    while rig.controller.reset.unsent() > 0 {
        let batch = rig.portal(0, &all).unwrap();
        rig.install_all(&batch, headroom(u64::from(n)));
    }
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

/// Blocks for the reset slices at N and 2N: several slices each.
const RESET_SIZES: [u32; 2] = [640, 1280];

// AC 27's from-empty piece (P43): a generation's targets reach its renderer
// a slice a batch, at the size in force (here the starting 256: no cost is
// measured), the first as the reset and the rest as deltas against it. Each
// batch walks its own slice, never every block; the batches the reset takes
// grow with the targets.
#[test]
fn a_reset_sends_its_targets_a_slice_a_batch_at_both_sizes() {
    for n in RESET_SIZES {
        let mut rig = line(n);
        let all: Vec<u32> = (0..n).collect();
        let (mut sent, mut batches, mut most) = (Vec::new(), 0, 0);
        let size = rig.controller.play_slice_size();
        assert_eq!(size, TARGET_UNITS_PER_DRAIN, "no cost measured");
        loop {
            assert_eq!(rig.controller.play_slice_size(), size);
            let walked = target_walk();
            let batch = rig.portal(0, &all).unwrap();
            let walked = target_walk() - walked;
            let slice = match batches {
                0 => batch
                    .target_reset
                    .clone()
                    .expect("the generation's first batch"),
                _ => {
                    assert!(batch.target_reset.is_none(), "{n}: one reset");
                    batch.target_set.clone()
                }
            };
            batches += 1;
            most = most.max(walked);
            assert!(slice.len() <= size, "{n}: a slice of {}", slice.len());
            assert!(walked <= size as u64, "{n}: {walked} walked");
            assert!(slice.windows(2).all(|pair| pair[0].block < pair[1].block));
            sent.extend(slice.iter().map(|target| target.block));
            rig.install_all(&batch, headroom(u64::from(n)));
            if rig.controller.reset.unsent() == 0 {
                break;
            }
        }
        eprintln!("AC 27 reset slices at {n} blocks: {batches} batches, at most {most} walked");
        sent.sort_unstable();
        assert_eq!(sent, all, "{n}: every target once");
        assert_eq!(batches, n.div_ceil(size as u32) as usize);
    }
}

// A level entry's reset goes out whole on a settling drain, at both sizes:
// Settling presents no world frame, and the renderer reserves room for every
// target in one tallest-first pass. In slices it packs worse, and the level
// repacks early on its first cell change.
#[test]
fn a_settling_reset_sends_every_target_in_one_batch_at_both_sizes() {
    for n in RESET_SIZES {
        let mut rig = line(n);
        let all: Vec<u32> = (0..n).collect();
        let batch = rig.settling_portal(0, &all).unwrap();
        let sent: Vec<u32> = batch
            .target_reset
            .expect("the generation's first batch")
            .iter()
            .map(|target| target.block)
            .collect();
        assert_eq!(sent, all, "{n}: every target in the reset");
        assert_eq!(rig.controller.reset.unsent(), 0, "{n}: nothing left unsent");
    }
}

/// The model's applied targets equal what the controller sent.
fn assert_applied_equals_sent(rig: &Rig, model: &LightmapPoolModel, when: &str) {
    for block in 0..rig.controller.slots.len() as u32 {
        assert_eq!(
            model.applied_target(block),
            rig.controller.slots[block as usize].sent,
            "{when}: block {block}"
        );
    }
}

/// Frames at `camera_cell` through `model` as the renderer, every read
/// delivered, checking applied against sent after each outcome; every
/// `abort_every`th batch rolls back instead.
fn frames_through(
    rig: &mut Rig,
    model: &mut LightmapPoolModel,
    generation: &mut u64,
    drawn: &[u32],
    frames: usize,
    abort_every: usize,
) {
    for frame in 1..=frames {
        let Some(batch) = rig.portal(0, drawn) else {
            continue;
        };
        if frame % abort_every == 0 {
            let before = *generation;
            renderer_drain(model, batch, generation);
            model.abort_drain();
            *generation = before;
            rig.controller.abort_drain();
            // A rolled-back reset leaves the renderer on the old generation.
            if !rig.controller.reset.owed() {
                assert_applied_equals_sent(rig, model, "after a rollback");
            }
        } else {
            let outcome = renderer_drain(model, batch, generation);
            rig.controller.apply_outcome(outcome).unwrap();
            assert_applied_equals_sent(rig, model, "after an outcome");
        }
        rig.complete_all();
    }
}

// AC 26 (P52): a block of a reset batch's slice that leaves its targets while
// the batch is out has left the reset's list, yet the batch counted it sent.
// The batch's rollback restores it with the rest of its slice, so the model's
// targets equal sent after the rollback and after every outcome that follows.
#[test]
fn a_rolled_back_reset_restores_a_sliced_block_untargeted_while_it_was_out() {
    let n = RESET_SIZES[0];
    let mut rig = line(n);
    let mut model = pool_model(&rig.source);
    let mut generation = 0;
    let all: Vec<u32> = (0..n).collect();
    let batch = rig.portal(0, &all).unwrap();
    let slice = batch
        .target_reset
        .clone()
        .expect("the generation's first batch");
    // Cell 0's own block stays targeted; the slice's last is drawn only.
    let dropped = slice.last().expect("a non-empty slice").block;
    assert_ne!(dropped, 0);

    let before = generation;
    renderer_drain(&mut model, batch, &mut generation);
    model.abort_drain();
    generation = before;
    let drawn: Vec<u32> = all.iter().copied().filter(|&b| b != dropped).collect();
    assert!(rig.portal(0, &drawn).is_none(), "the batch is outstanding");
    assert_eq!(rig.controller.target(dropped), None);
    rig.controller.abort_drain();
    assert!(rig.controller.reset.owed());
    assert_applied_equals_sent(&rig, &model, "a rolled-back reset");

    // Drawn again, it rides a later slice like any unsent target.
    frames_through(&mut rig, &mut model, &mut generation, &all, 8, usize::MAX);
    assert_eq!(rig.controller.reset.unsent(), 0, "every slice sent");
    assert!(rig.controller.slots[dropped as usize].sent.is_some());
}

// AC 26 and AC 27 (P52, P43): a controller replaced mid-level sends its
// targets in slices to a renderer still holding the old one's residency.
// After every outcome, and after every rollback, reset batch included, the
// model holds exactly the targets the controller counts sent.
#[test]
fn applied_targets_equal_sent_after_every_outcome_across_a_mid_level_reset() {
    let n = RESET_SIZES[0];
    let mut first = line(n);
    let mut model = pool_model(&first.source);
    let mut generation = 0;
    let all: Vec<u32> = (0..n).collect();
    frames_through(&mut first, &mut model, &mut generation, &all, 12, 5);
    assert!(
        model.resident_blocks().len() > 100,
        "the first generation installed"
    );

    // The replacement: a new generation over the same pool.
    let mut second = line(n);
    assert_ne!(second.controller.generation, first.controller.generation);
    let half: Vec<u32> = (0..n / 2).collect();
    // Its first batch rolls back once and is sent again as a reset.
    frames_through(&mut second, &mut model, &mut generation, &half, 1, 1);
    assert!(second.controller.reset.owed());
    assert_applied_equals_sent(&first, &model, "a rolled-back reset");
    frames_through(&mut second, &mut model, &mut generation, &half, 16, 3);
    assert_eq!(second.controller.reset.unsent(), 0, "every slice sent");
    assert_eq!(model.reset_entries_left(), 0, "every old entry cleared");
}
