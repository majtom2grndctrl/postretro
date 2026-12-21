//! Target slices at the controller: target changes in counted slices, removes
//! first, then sets by class, and pairs held for their block's change
//! (streaming-frame-bounds--lightmap-and-probes AC 24, 25).
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool: Hold, Reset)

use std::collections::BTreeMap;
use std::ops::Range;

use postretro_level_loader::{LightmapBlockClass, LightmapDrainBatch, LightmapDrainOutcome};
use postretro_render_cpu::lightmap_pool::LightmapPoolModel;
use postretro_renderer::LightmapMissBuckets;

use super::*;
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::*;

use LightmapBlockClass::{Band, Mandatory, Visible};

/// Blocks in the level: one per cell, cell c owning block c.
const BLOCKS: u32 = 2048;
/// Camera cells, each baking its own sets below.
const A: u32 = 0;
const B: u32 = 600;
const C: u32 = 1;
const D: u32 = 2;
/// D with block 621 out of its band.
const D_LESS: u32 = 3;
/// Baked leads, metres: within L (16 m), and in the band past it.
const NEAR: u32 = 0;
const FAR_LEAD: u32 = 20;
const COUNT: usize = TARGET_UNITS_PER_DRAIN;

/// One camera cell's baked rows: block ranges and their lead.
type CameraRows = (u32, Vec<(Range<u32>, u32)>);

/// Every camera's baked rows.
fn cameras() -> Vec<CameraRows> {
    vec![
        (A, vec![(0..300, NEAR), (300..600, FAR_LEAD)]),
        (B, vec![(600..900, NEAR), (900..1200, FAR_LEAD)]),
        (
            C,
            vec![
                (0..50, NEAR),
                (270..300, NEAR),
                (1000..1050, NEAR),
                (300..600, FAR_LEAD),
                (2000..2010, FAR_LEAD),
            ],
        ),
        (D, vec![(1300..1600, NEAR), (600..622, FAR_LEAD)]),
        (D_LESS, vec![(1300..1600, NEAR), (600..621, FAR_LEAD)]),
    ]
}

/// The level above, before any frame.
fn level() -> Rig {
    let rows: Vec<(u32, u32, u32)> = cameras()
        .into_iter()
        .flat_map(|(camera, ranges)| {
            ranges
                .into_iter()
                .flat_map(move |(cells, lead)| cells.map(move |cell| (camera, cell, lead)))
        })
        .collect();
    let blocks = (0..BLOCKS)
        .map(|block| BlockSpec::standard(block, block, 64, true))
        .collect();
    Rig::new(blocks, residency_set(BLOCKS, &rows, 32), None)
}

/// A unit's slice key: removes 0, then sets 1 + class.
type Unit = (u8, u32);

fn removes(blocks: impl IntoIterator<Item = u32>) -> Vec<Unit> {
    blocks.into_iter().map(|block| (0, block)).collect()
}

fn sets(class: LightmapBlockClass, blocks: impl IntoIterator<Item = u32>) -> Vec<Unit> {
    blocks
        .into_iter()
        .map(|block| (1 + class as u8, block))
        .collect()
}

/// A batch's units in slice order. The wire lists sort by block id; the
/// order across a batch's units is removes, then sets by class.
fn units(batch: &LightmapDrainBatch) -> Vec<Unit> {
    let mut units = removes(batch.target_remove.iter().copied());
    let mut set: Vec<Unit> = batch
        .target_set
        .iter()
        .chain(batch.target_reset.iter().flatten())
        .map(|target| (1 + target.class as u8, target.block))
        .collect();
    set.sort_unstable();
    units.extend(set);
    units
}

fn ready_blocks(batch: &LightmapDrainBatch) -> Vec<u32> {
    let mut blocks: Vec<u32> = batch.ready.iter().map(|pair| pair.block).collect();
    blocks.sort_unstable();
    blocks
}

/// The controller's in-hand bytes are its pairs' in hand, each once: none
/// released twice or kept after its release.
fn assert_in_hand_agrees(rig: &Rig, when: &str) {
    let controller = &rig.controller;
    let bytes: u64 = (0..BLOCKS)
        .filter(|&block| {
            matches!(
                controller.phase(block),
                BlockPhase::InFlight | BlockPhase::Ready | BlockPhase::InDrain | BlockPhase::Placed
            )
        })
        .map(|block| controller.map.facts(block).pair_bytes())
        .sum();
    assert_eq!(controller.in_hand_bytes, bytes, "{when}");
}

fn nothing_outstanding(rig: &Rig) -> bool {
    rig.controller.pending_delta.is_empty() && rig.controller.reset.unsent() == 0
}

/// The controller beside the renderer's pool model: every batch the model
/// plans, its outcome applied, and the model's targets checked against what
/// the controller counts sent after every outcome and every rollback.
struct Slices {
    rig: Rig,
    model: LightmapPoolModel,
    generation: u64,
}

impl Slices {
    fn new() -> Self {
        let rig = level();
        let model = pool_model(&rig.source);
        Self {
            rig,
            model,
            generation: 0,
        }
    }

    /// Camera A settled: its targets sent whole while settling, its reads
    /// dropped so the camera's next reads are the test's.
    fn settled_at_a() -> Self {
        let mut slices = Self::new();
        let batch = slices.rig.settling_portal(A, &[]).unwrap();
        assert_eq!(units(&batch).len(), 600, "the entry's reset goes whole");
        slices.land(batch);
        slices.rig.controller.cancel_in_flight();
        slices.rig.requests.clear();
        slices
    }

    fn land(&mut self, batch: LightmapDrainBatch) {
        batch
            .validate_contract(BLOCKS, self.rig.source.content_tag())
            .unwrap();
        let outcome = renderer_drain(&mut self.model, batch, &mut self.generation);
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
        self.rig.controller.apply_outcome(outcome).unwrap();
        self.assert_applied_equals_sent("after an outcome");
    }

    /// One play frame: its batch's units, after the model applied them.
    fn frame(&mut self, camera: u32, drawn: &[u32]) -> (Vec<Unit>, Vec<u32>) {
        let batch = self
            .rig
            .portal(camera, drawn)
            .expect("no outcome outstanding");
        let (units, ready) = (units(&batch), ready_blocks(&batch));
        assert!(units.len() <= COUNT, "a slice of {}", units.len());
        self.land(batch);
        (units, ready)
    }

    /// Play frames at `camera` until nothing is outstanding: each batch's
    /// units.
    fn frames_until_sent(&mut self, camera: u32, drawn: &[u32]) -> Vec<Vec<Unit>> {
        let mut batches = Vec::new();
        while batches.is_empty() || !nothing_outstanding(&self.rig) {
            assert!(batches.len() < 16, "the slices never end");
            batches.push(self.frame(camera, drawn).0);
        }
        batches
    }

    fn assert_applied_equals_sent(&self, when: &str) {
        for block in 0..BLOCKS {
            assert_eq!(
                self.model.applied_target(block),
                self.rig.controller.slots[block as usize].sent,
                "{when}: block {block}"
            );
        }
    }
}

/// The teleport from A to B with 380..390 drawn: A's targets B does not hold
/// leave, B's mandatory and band targets arrive, and the drawn blocks turn
/// visible.
fn teleport_units() -> Vec<Unit> {
    let mut units = removes((0..380).chain(390..600));
    units.extend(sets(Mandatory, 600..900));
    units.extend(sets(Visible, 380..390));
    units.extend(sets(Band, 900..1200));
    units
}

fn drawn_at_b() -> Vec<u32> {
    (380..390).collect()
}

// P40: a teleport whose target changes pass the count goes in slices of the
// count, the rest in later drains: removes first, then sets mandatory,
// visible and band, each by block id. A rolled-back slice is sent again
// unchanged, and the model's targets equal sent after every outcome.
#[test]
fn a_teleports_target_changes_go_in_counted_slices_removes_first_then_by_class() {
    let mut slices = Slices::settled_at_a();
    let drawn = drawn_at_b();
    let deltas = slices.rig.controller.counters().target_deltas;
    let first = slices.frame(B, &drawn).0;

    // The second slice rolls back: the renderer's targets are back where
    // they stood, and the next batch resends exactly its units.
    let batch = slices.rig.portal(B, &drawn).unwrap();
    let failed = units(&batch);
    let before = slices.generation;
    renderer_drain(&mut slices.model, batch, &mut slices.generation);
    slices.model.abort_drain();
    slices.generation = before;
    slices.rig.controller.abort_drain();
    slices.assert_applied_equals_sent("after a rollback");

    let mut batches = vec![first];
    batches.extend(slices.frames_until_sent(B, &drawn));
    assert_eq!(batches[1], failed, "the rolled-back slice goes again whole");
    let lens: Vec<usize> = batches.iter().map(Vec::len).collect();
    assert_eq!(lens, vec![COUNT, COUNT, COUNT, COUNT, 1200 - 4 * COUNT]);
    assert_eq!(batches.concat(), teleport_units());
    assert_eq!(
        slices.rig.controller.counters().target_deltas - deltas,
        1200 + COUNT as u64,
        "every unit counted once a send, the rolled-back slice twice"
    );
}

// P40: a target change undone before it is sent never goes and spends no
// unit. Back at A after the teleport's first slice, B's unsent changes net
// away; only the sent removes come back, as sets, filling one slice.
#[test]
fn a_target_change_undone_before_it_is_sent_never_goes_and_spends_no_unit() {
    let mut slices = Slices::settled_at_a();
    let first = slices.frame(B, &drawn_at_b()).0;
    assert_eq!(first, removes(0..COUNT as u32));
    assert!(!nothing_outstanding(&slices.rig));

    let deltas = slices.rig.controller.counters().target_deltas;
    let back = slices.frame(A, &[]).0;
    assert_eq!(back, sets(Mandatory, 0..COUNT as u32));
    assert!(nothing_outstanding(&slices.rig), "the rest netted away");
    assert_eq!(
        slices.rig.controller.counters().target_deltas - deltas,
        COUNT as u64
    );
    assert!(slices.frame(A, &[]).0.is_empty(), "nothing went later");
}

/// An outcome reporting no pair, the level `held` or not.
fn empty_outcome(held: bool) -> LightmapDrainOutcome {
    LightmapDrainOutcome {
        pool: headroom(8),
        held,
        ..LightmapDrainOutcome::default()
    }
}

// P40: a hold's target changes net while it holds, and the first batch
// after it carries no more than the count, in slice order; the rest follow
// a slice a drain.
#[test]
fn a_holds_netted_changes_go_at_most_the_count_in_the_first_batch_after() {
    let mut rig = level();
    let batch = rig.settling_portal(A, &[]).unwrap();
    rig.install_all(&batch, headroom(8));
    rig.controller.cancel_in_flight();
    rig.requests.clear();
    let batch = rig.portal(A, &[]).unwrap();
    assert!(units(&batch).is_empty());
    rig.controller.apply_outcome(empty_outcome(true)).unwrap();
    let deltas = rig.controller.counters().target_deltas;

    // Held: B, then C, then B again. Each batch is empty.
    for (camera, last) in [(B, false), (C, false), (B, true)] {
        let batch = rig.portal(camera, &drawn_at_b()).unwrap();
        assert!(!batch.carries_work(), "a held batch carries nothing");
        rig.controller.apply_outcome(empty_outcome(!last)).unwrap();
    }
    assert_eq!(rig.controller.counters().target_deltas, deltas);

    let mut batches = Vec::new();
    while batches.is_empty() || !nothing_outstanding(&rig) {
        assert!(batches.len() < 16);
        let batch = rig.portal(B, &drawn_at_b()).unwrap();
        batches.push(units(&batch));
        rig.controller.apply_outcome(empty_outcome(false)).unwrap();
    }
    assert_eq!(batches[0].len(), COUNT, "the first batch after the hold");
    assert_eq!(
        batches.concat(),
        teleport_units(),
        "C's changes netted away"
    );
}

// P40: a mid-level from-empty reset (a new generation) sends its targets
// by class, the count a batch. Changes that arise after its first slice
// compete in the same order: the sent targets that left go first as
// removes, an unsent mandatory target goes before a pending band delta,
// and an unsent target that left never goes.
#[test]
fn a_mid_level_reset_sends_its_targets_by_class_mixed_with_later_changes() {
    let mut slices = Slices::settled_at_a();
    let old = slices.rig.controller.generation();
    slices.rig = level();
    assert_ne!(slices.rig.controller.generation(), old);

    let batch = slices.rig.portal(A, &[]).unwrap();
    let reset = batch
        .target_reset
        .clone()
        .expect("the new generation's reset");
    assert!(batch.target_set.is_empty() && batch.target_remove.is_empty());
    assert_eq!(units(&batch), sets(Mandatory, 0..COUNT as u32));
    assert_eq!(reset.len(), COUNT);
    slices.land(batch);

    let batches = slices.frames_until_sent(C, &[]);
    let mut expected = removes(50..COUNT as u32);
    expected.extend(sets(Mandatory, (270..300).chain(1000..1050)));
    expected.extend(sets(Band, (300..600).chain(2000..2010)));
    assert_eq!(batches.concat(), expected);
    let lens: Vec<usize> = batches.iter().map(Vec::len).collect();
    assert_eq!(lens, vec![COUNT, COUNT, expected.len() - 2 * COUNT]);
    for block in COUNT as u32..270 {
        assert_eq!(slices.rig.controller.slots[block as usize].sent, None);
    }
}

// P40: Settling and capture's synchronous preload lift the count: a
// settling drain sends a teleport's every unit, and the preload's batch
// every target with every pair it read.
#[test]
fn settling_and_the_preload_send_every_unit() {
    let mut slices = Slices::settled_at_a();
    let batch = slices.rig.settling_portal(B, &drawn_at_b()).unwrap();
    assert_eq!(units(&batch), teleport_units());
    slices.land(batch);
    assert!(nothing_outstanding(&slices.rig));

    let mut rig = level();
    rig.controller.update_camera_set(&rig.set, A);
    let (batch, reads) = rig.controller.preload_batch(&[]).unwrap();
    assert_eq!(reads.pairs, 300, "every mandatory target read");
    let mut expected = sets(Mandatory, 0..300);
    expected.extend(sets(Band, 300..600));
    assert_eq!(units(&batch), expected);
    assert_eq!(ready_blocks(&batch), (0..300).collect::<Vec<_>>());
    assert!(nothing_outstanding(&rig));
}

// The walk harness's slice-count lever: a controller set to another play
// count slices a teleport's changes at that count, in the same order, and a
// settling drain still sends every unit.
#[test]
fn a_set_play_slice_count_slices_at_that_count_and_settling_still_sends_every_unit() {
    let count = std::num::NonZeroUsize::new(500).unwrap();
    let mut slices = Slices::settled_at_a();
    slices.rig.controller.set_play_slice_count(count);
    let drawn = drawn_at_b();
    let mut batches = Vec::new();
    while batches.is_empty() || !nothing_outstanding(&slices.rig) {
        assert!(batches.len() < 16, "the slices never end");
        let batch = slices
            .rig
            .portal(B, &drawn)
            .expect("no outcome outstanding");
        batches.push(units(&batch));
        slices.land(batch);
    }
    let lens: Vec<usize> = batches.iter().map(Vec::len).collect();
    assert_eq!(lens, vec![500, 500, 200]);
    assert_eq!(batches.concat(), teleport_units());

    let mut slices = Slices::settled_at_a();
    slices.rig.controller.set_play_slice_count(count);
    let batch = slices.rig.settling_portal(B, &drawn).unwrap();
    assert_eq!(units(&batch), teleport_units());
    slices.land(batch);
    assert!(nothing_outstanding(&slices.rig));
}

// The slice-count lever's setter and variable live only in test code: a
// production build slices play drains at `TARGET_UNITS_PER_DRAIN` and reads
// no environment for it.
#[test]
fn the_play_slice_count_lever_is_test_only() {
    use crate::session::level_streaming::drain_cap_tests::{TEST, ungated_mentions};
    let engine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let seams = [
        "set_play_slice_count",
        "POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT",
    ];
    let controller =
        std::fs::read_to_string(engine.join("lightmap_streaming/controller.rs")).unwrap();
    assert!(controller.contains(seams[0]));
    let ungated = ungated_mentions(&engine, &[TEST], &seams);
    assert!(ungated.is_empty(), "{ungated:#?}");
}

// P43: a ready pair whose block's change waits on a later slice is not
// offered: it waits with the controller, its permit and bytes held, and is
// admitted, charged once, in the drain whose slice carries the change. Drawn
// meanwhile, it counts as awaiting the renderer's drain. One whose block
// leaves the targets first is released once, its permit and bytes
// returned. The model raises no contract error and refuses no pair.
#[test]
fn a_pair_waits_with_the_controller_for_the_slice_that_carries_its_change() {
    let mut slices = Slices::settled_at_a();
    let drawn = drawn_at_b();
    let (units1, ready1) = slices.frame(B, &drawn);
    assert_eq!(units1, removes(0..COUNT as u32));
    assert!(ready1.is_empty());
    let mut expected_reads: Vec<u32> = (380..390).collect();
    expected_reads.extend(600..622);
    assert_eq!(slices.rig.requested_blocks(), expected_reads);
    slices.rig.complete_all();
    let mut admitted: BTreeMap<u32, usize> = BTreeMap::new();
    let mut note_admitted = |rig: &Rig| {
        for block in rig.drain.admitted_keys(StreamResource::LightmapBlock) {
            *admitted.entry(block).or_default() += 1;
        }
    };

    // The second slice is removes alone: every ready pair waits.
    let (units2, ready2) = slices.frame(B, &drawn);
    note_admitted(&slices.rig);
    assert!(units2.iter().all(|&(rank, _)| rank == 0));
    assert!(ready2.is_empty(), "{ready2:?}");
    assert_eq!(
        slices.rig.controller.permits_in_use, 32,
        "held, not released"
    );
    slices.rig.controller.count_visible_misses();
    assert_eq!(
        slices.rig.controller.counters().last_frame_miss_buckets,
        LightmapMissBuckets {
            awaiting_renderer_drain: 10,
            ..LightmapMissBuckets::default()
        }
    );

    // Block 389 leaves the targets while its pair waits: released once.
    let departed = slices.rig.controller.counters().departed_reads;
    let drawn: Vec<u32> = (380..389).collect();
    let (units3, ready3) = slices.frame(B, &drawn);
    note_admitted(&slices.rig);
    assert_eq!(slices.rig.controller.phase(389), BlockPhase::Absent);
    assert_eq!(
        slices.rig.controller.counters().departed_reads - departed,
        1
    );
    assert_in_hand_agrees(&slices.rig, "after 389 left");
    // The third slice carries the mandatory changes of 600..622, so their
    // pairs ride it; the visible ones of 380..389 wait.
    assert!(units3.contains(&(1 + Mandatory as u8, 621)));
    assert!(!units3.iter().any(|&(_, block)| (380..389).contains(&block)));
    assert_eq!(ready3, (600..622).collect::<Vec<_>>());
    for block in 600..622 {
        assert_eq!(slices.rig.controller.phase(block), BlockPhase::Installed);
    }

    let (units4, ready4) = slices.frame(B, &drawn);
    note_admitted(&slices.rig);
    assert!(units4.contains(&(1 + Visible as u8, 388)));
    assert_eq!(ready4, (380..389).collect::<Vec<_>>());
    for block in (380..389).chain(600..622) {
        assert_eq!(slices.rig.controller.phase(block), BlockPhase::Installed);
        assert_eq!(admitted.get(&block), Some(&1), "block {block} charged once");
    }
    assert_eq!(slices.rig.controller.counters().installs, 31);
    assert_in_hand_agrees(&slices.rig, "after the landings");
}

/// The renderer hands every pair of `batch` back under a hold.
fn held_outcome(batch: LightmapDrainBatch) -> LightmapDrainOutcome {
    LightmapDrainOutcome {
        deferred: batch.ready,
        ..empty_outcome(true)
    }
}

// P43: a hold's waiter whose block's change waits on a later slice stays
// with the controller after the hold, uncharged and still waiting, and
// rides the batch that carries its change. One whose block leaves the
// targets first is released once, its bytes returned. No batch breaks the
// wire contract.
#[test]
fn a_waiter_rides_the_batch_that_carries_its_blocks_change() {
    let mut rig = level();
    let batch = rig.settling_portal(A, &[]).unwrap();
    rig.install_all(&batch, headroom(8));
    rig.controller.cancel_in_flight();
    rig.requests.clear();
    let drawn = drawn_at_b();
    let tag = rig.source.content_tag();
    let frame = |rig: &mut Rig, camera: u32| {
        let batch = rig.portal(camera, &drawn).expect("no outcome outstanding");
        batch.validate_contract(BLOCKS, tag).unwrap();
        batch
    };
    for _ in 0..2 {
        let batch = frame(&mut rig, B);
        assert!(batch.ready.is_empty());
        rig.controller.apply_outcome(empty_outcome(false)).unwrap();
        rig.complete_all();
    }
    // The third slice carries 600..622's mandatory changes and their pairs;
    // a hold hands the pairs back to wait it out.
    let batch = frame(&mut rig, B);
    assert_eq!(ready_blocks(&batch), (600..622).collect::<Vec<_>>());
    rig.controller.apply_outcome(held_outcome(batch)).unwrap();
    assert_eq!(rig.controller.counters().hold_deferrals, 22);

    // Held at D, where 600..622 drop to band behind 466 units: 156 removes,
    // 300 mandatory sets, and the drawn 380..390's visible sets.
    let batch = frame(&mut rig, D);
    assert!(!batch.carries_work());
    rig.controller.apply_outcome(empty_outcome(false)).unwrap();

    let batch = frame(&mut rig, D);
    let first = units(&batch);
    assert_eq!(first.len(), COUNT);
    assert!(first.iter().all(|&(rank, _)| rank <= 1 + Mandatory as u8));
    assert!(
        batch.waiters.is_empty() && batch.ready.is_empty(),
        "{batch:?}"
    );
    rig.controller.apply_outcome(empty_outcome(false)).unwrap();
    for block in 600..622 {
        let slot = &rig.controller.slots[block as usize];
        assert!(slot.waiting && slot.phase == BlockPhase::Ready, "{block}");
    }

    // 621 leaves the band while it waits: released once.
    let departed = rig.controller.counters().departed_reads;
    let batch = frame(&mut rig, D_LESS);
    assert_eq!(rig.controller.phase(621), BlockPhase::Absent);
    assert_eq!(rig.controller.counters().departed_reads - departed, 1);
    assert_in_hand_agrees(&rig, "after 621 left");
    let carried = units(&batch);
    assert!(carried.contains(&(0, 621)), "its sent target leaves");
    for block in 600..621 {
        assert!(carried.contains(&(1 + Band as u8, block)), "{block}");
    }
    assert_eq!(batch.waiters, (600..621).collect::<Vec<_>>());
    // The drawn pairs' visible changes ride this batch too: they are the
    // batch's only admitted pairs, and the waiters ride uncharged.
    let admitted: Vec<u32> = rig
        .drain
        .admitted_keys(StreamResource::LightmapBlock)
        .collect();
    assert_eq!(admitted, (380..390).collect::<Vec<_>>());
    let mut expected: Vec<u32> = (380..390).chain(600..621).collect();
    expected.sort_unstable();
    assert_eq!(ready_blocks(&batch), expected);
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            installed: expected,
            ..empty_outcome(false)
        })
        .unwrap();
    for block in (380..390).chain(600..621) {
        assert_eq!(rig.controller.phase(block), BlockPhase::Installed);
    }
    assert_in_hand_agrees(&rig, "after the landing");
}

// P43 (AC 25): a cut pair whose block's change waits on a later slice stays
// with the controller, cut and uncharged, and rides the batch whose slice
// carries the change, ahead of the drain's new pairs. No batch breaks the
// wire contract.
#[test]
fn a_cut_pair_rides_the_batch_that_carries_its_blocks_change() {
    let mut rig = level();
    let batch = rig.settling_portal(A, &[]).unwrap();
    rig.install_all(&batch, headroom(8));
    rig.controller.cancel_in_flight();
    rig.requests.clear();
    let tag = rig.source.content_tag();
    let frame = |rig: &mut Rig, camera: u32, drawn: &[u32]| {
        let batch = rig.portal(camera, drawn).expect("no outcome outstanding");
        batch.validate_contract(BLOCKS, tag).unwrap();
        batch
    };
    let drawn = drawn_at_b();
    for _ in 0..2 {
        let batch = frame(&mut rig, B, &drawn);
        assert!(batch.ready.is_empty());
        rig.controller.apply_outcome(empty_outcome(false)).unwrap();
        rig.complete_all();
    }
    // The third slice carries 600..622's mandatory changes and their pairs;
    // the renderer's budget cuts every one.
    let batch = frame(&mut rig, B, &drawn);
    let cut: Vec<u32> = (600..622).collect();
    assert_eq!(ready_blocks(&batch), cut);
    rig.controller
        .apply_outcome(LightmapDrainOutcome {
            deferred: batch.ready,
            cut: cut.clone(),
            ..empty_outcome(false)
        })
        .unwrap();

    // At D, drawn, 600..622 turn visible behind 166 removes and 300
    // mandatory sets: the first slice cannot carry their change.
    let at_d: Vec<u32> = (600..622).collect();
    let batch = frame(&mut rig, D, &at_d);
    let first = units(&batch);
    assert_eq!(first.len(), COUNT);
    assert!(first.iter().all(|&(rank, _)| rank <= 1 + Mandatory as u8));
    assert!(batch.cut.is_empty(), "{:?}", batch.cut);
    assert!(
        ready_blocks(&batch)
            .iter()
            .all(|block| !cut.contains(block))
    );
    rig.controller.apply_outcome(empty_outcome(false)).unwrap();
    for &block in &cut {
        assert_eq!(rig.controller.phase(block), BlockPhase::Ready, "{block}");
    }

    let batch = frame(&mut rig, D, &at_d);
    let carried = units(&batch);
    for &block in &cut {
        assert!(carried.contains(&(1 + Visible as u8, block)), "{block}");
    }
    assert_eq!(batch.cut, cut, "the cut pairs ride with their change");
    let admitted: Vec<u32> = rig
        .drain
        .admitted_keys(StreamResource::LightmapBlock)
        .collect();
    assert!(
        admitted.iter().all(|block| !cut.contains(block)),
        "a cut pair is not charged again: {admitted:?}"
    );
    assert!(cut.iter().all(|block| ready_blocks(&batch).contains(block)));
    assert_in_hand_agrees(&rig, "with the cut pairs carried");
}

// P40, P43: walks over teleports past the count, through the renderer's
// pool model with its stream landing batches none, one or two drains late:
// every outcome keeps the contract, the model's targets equal sent after
// each, every slice holds the count, and every pair reaches the renderer no
// earlier than its block's current target.
#[test]
fn slices_and_late_landings_never_break_the_drain_contract() {
    let mut rig = level();
    let mut renderer = LateLandings::new(pool_model(&rig.source));
    let mut random = 0x51ce_u64;
    let mut next = |below: u64| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random % below
    };
    let cameras = [A, B, C, D, D_LESS];
    let (mut camera, mut sliced) = (A, 0);
    for frame in 0..400 {
        if next(12) == 0 {
            camera = cameras[next(cameras.len() as u64) as usize];
        }
        let start = next(BLOCKS as u64 - 64) as u32;
        let drawn: Vec<u32> = (start..start + next(64) as u32).collect();
        let batch = rig.portal(camera, &drawn).expect("no outcome outstanding");
        batch
            .validate_contract(BLOCKS, rig.source.content_tag())
            .unwrap();
        let carried = units(&batch);
        assert!(carried.len() <= COUNT, "{frame}: {}", carried.len());
        sliced += usize::from(!nothing_outstanding(&rig));
        for pair in &batch.ready {
            let slot = &rig.controller.slots[pair.block as usize];
            assert_eq!(
                slot.sent,
                slot.target.map(|target| target.wire(pair.block)),
                "{frame}: pair {} ahead of its target",
                pair.block
            );
        }
        let outcome = renderer.drain(batch, next(3) as usize);
        rig.controller.apply_outcome(outcome).unwrap();
        assert_in_hand_agrees(&rig, &format!("frame {frame}"));
        for block in 0..BLOCKS {
            assert_eq!(
                renderer.model.applied_target(block),
                rig.controller.slots[block as usize].sent,
                "{frame}: block {block}"
            );
        }
        if next(2) == 0 {
            rig.complete_all();
        }
    }
    assert!(sliced > 10, "only {sliced} drains left units for later");
}
