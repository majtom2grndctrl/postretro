// A repack spread across drains: bounded slices, valid entries after each, held drains, undo and reset.
//
// The crossed-layers pool runs on the texel mirror at small bounds; the capped
// synthetic pool runs at the production bound on rects, at about 900 blocks
// and twice that, and counts each slice drain's work.

use postretro_level_format::lightmap::LightmapBlockPayload;
use postretro_level_loader::{LightmapDrainBatch, PreparedLightmapBlock};

use crate::streaming_gpu_limits::streaming_gpu_limits;
use super::capped_pool_fixtures::{CappedPool, CappedSize};
use super::parked_checks::ModelSnapshot;
use super::parked_test_fixtures::Rects;
use super::pool_test_fixtures::*;
use super::*;

/// Copies a drain recorded across both pools.
pub(super) fn copies(plan: &DrainPlan) -> usize {
    PoolKind::ALL
        .iter()
        .map(|&kind| plan.pools[kind].copies.len())
        .sum()
}

/// Two full layers no arrival fits, as `compaction_tests`' crossed layers:
/// a band block (5) in a gap the repack cannot keep, the arrival (4)
/// targeted with no pair yet, and two small blocks (6, 7) nothing targets.
/// The arrival's pair forces a repack of several copies.
pub(super) fn crossed_layers(bound: usize) -> Harness {
    let extents = [
        (32, 64),
        (20, 64),
        (32, 64),
        (20, 64),
        (24, 64),
        (12, 64),
        (8, 8),
        (8, 8),
    ];
    let mut h = Harness::new(&extents, 2);
    h.model.set_repack_copies_per_drain(bound);
    h.drain(&[mandatory(0), mandatory(1)], &[], &[0, 1]);
    h.drain(&[mandatory(2), mandatory(3)], &[], &[2, 3]);
    h.drain(&[band(5, 3)], &[], &[5]);
    h.drain(&[mandatory(4)], &[], &[]);
    assert!(h.model.is_resident(5));
    h
}

/// The arrival's repack applied whole: its copies, and the model once the
/// arrival landed.
fn whole() -> (usize, ModelSnapshot) {
    let mut h = crossed_layers(usize::MAX);
    let plan = h.drain(&[], &[], &[4]);
    assert!(plan.pools[POOL].repack.is_some());
    assert_eq!(plan.installed, vec![4]);
    let total = copies(plan);
    assert!(total >= 3, "{total} copies leave nothing to spread");
    (total, h.model.snapshot())
}

/// Drain with nothing new while the repack spreads, each plan on the texel
/// mirror: every slice records at most `bound` copies across both pools, no
/// pair lands and no block leaves, and every entry samples its own texels
/// after it. The last slice leaves no block in the spare. Returns each
/// slice's copies.
pub(super) fn drain_slices(h: &mut Harness, bound: usize) -> Vec<usize> {
    let mut slices = Vec::new();
    while h.model.repack_spreading() {
        let plan = h.plan(&[], &[], &[]);
        assert!(plan.uploads.is_empty() && plan.evicted.is_empty());
        let slice = copies(plan);
        assert!(slice > 0 && slice <= bound, "a slice of {slice} copies");
        slices.push(slice);
        h.gpu.execute(h.model.plan());
        h.gpu.assert_matches_mid_repack(&h.model);
    }
    h.gpu.assert_matches(&h.model);
    slices
}

/// Plan the arrival's drain at `bound`, which spreads: the repack runs, its
/// first slice applies, and the arrival waits.
pub(super) fn begin_spread(h: &mut Harness, bound: usize) -> usize {
    let plan = h.plan(&[], &[], &[4]);
    assert!(plan.pools[POOL].repack.is_some());
    assert_eq!(plan.deferred, vec![4]);
    assert!(plan.installed.is_empty() && plan.uploads.is_empty());
    let first = copies(plan);
    assert!(
        first > 0 && first <= bound,
        "a first slice of {first} copies"
    );
    assert!(h.model.repack_spreading());
    h.gpu.execute(h.model.plan());
    h.gpu.assert_matches_mid_repack(&h.model);
    first
}

// AC 37 (P10): each drain records at most the bound, and after every slice
// every resident block samples its own texels; the spare is empty at the end,
// and the pool the spread leaves is the one a whole repack leaves.
#[test]
fn a_spread_repack_records_at_most_its_bound_a_drain_and_every_entry_samples_its_own_texels() {
    let (total, landed) = whole();
    for bound in [1, 2, total - 1] {
        let mut h = crossed_layers(bound);
        let first = begin_spread(&mut h, bound);
        let slices = drain_slices(&mut h, bound);
        assert_eq!(first + slices.iter().sum::<usize>(), total, "bound {bound}");
        assert_eq!(1 + slices.len(), total.div_ceil(bound), "bound {bound}");
        assert_eq!(h.model.spread_progress(), Some((total, total, false)));

        // The held drain handed the arrival back: it comes as a waiter.
        let plan = h.drain_waiting(&[], &[], &[4], &[4]);
        assert_eq!(
            plan.installed,
            vec![4],
            "the arrival lands after the spread"
        );
        assert_eq!(copies(plan), 0);
        assert_eq!(h.model.spread_progress(), None);
        assert_eq!(h.model.snapshot(), landed, "bound {bound}");
    }
}

// AC 38 (P11): a repack of no more copies than the bound completes, and its
// pair lands, in the drain that applies it; one copy more spreads.
#[test]
fn a_repack_within_the_bound_completes_in_the_drain_that_applies_it() {
    let (total, landed) = whole();
    assert!(total <= streaming_gpu_limits().repack_copies_per_drain);
    for bound in [total, streaming_gpu_limits().repack_copies_per_drain] {
        let mut h = crossed_layers(bound);
        let plan = h.drain(&[], &[], &[4]);
        assert_eq!(copies(plan), total);
        assert_eq!(plan.installed, vec![4]);
        assert!(!h.model.repack_spreading());
        h.gpu.assert_matches(&h.model);
        assert_eq!(h.model.snapshot(), landed);
    }
    let mut h = crossed_layers(total - 1);
    begin_spread(&mut h, total - 1);
}

// AC 39 (P12, P49), AC 12 (P22): a drain that fails is undone whole. A failed slice
// drain leaves the model, the spread's progress and every entry as the slice
// before left them, and the next drain applies that same slice: an empty one,
// as a held failure owes no target reset. A failed planning drain leaves no
// spread, and planning it again plans the same copies.
#[test]
fn a_failed_slice_drain_undoes_to_the_slice_before_and_applies_it_again() {
    let retry = DrainRequest::default();
    for bound in [1, 2] {
        let mut h = crossed_layers(bound);
        let before = h.model.snapshot();
        let plan = format!("{:?}", h.plan(&[], &[], &[4]));
        h.model.abort_drain();
        assert_eq!(h.model.snapshot().placement_difference(&before), None);
        assert_eq!(h.model.spread_progress(), None);
        assert_eq!(copies(h.model.plan()), 0);
        h.gpu.assert_matches(&h.model);
        begin_spread(&mut h, bound);
        assert_eq!(format!("{:?}", h.model.plan()), plan, "the plan again");

        while h.model.repack_spreading() {
            let before = (h.model.snapshot(), h.model.spread_progress());
            h.plan(&[], &[], &[]);
            let plan = format!("{:?}", h.model.plan());
            let after = (h.model.snapshot(), h.model.spread_progress());
            h.model.abort_drain();
            assert_eq!(copies(h.model.plan()), 0);
            assert_eq!((h.model.snapshot(), h.model.spread_progress()), before);
            // Nothing of the failed slice reached the mirror: the entries the
            // slice before left still sample their own texels.
            h.gpu.assert_matches_mid_repack(&h.model);
            h.model.plan_drain(retry);
            assert_eq!(format!("{:?}", h.model.plan()), plan, "bound {bound}");
            assert_eq!((h.model.snapshot(), h.model.spread_progress()), after);
            h.gpu.execute(h.model.plan());
            h.gpu.assert_matches_mid_repack(&h.model);
        }
        h.gpu.assert_matches(&h.model);
        assert_eq!(h.drain_waiting(&[], &[], &[4], &[4]).installed, vec![4]);
    }
}

pub(super) fn new_generation(reset: Vec<LightmapTarget>, ready: &[u32]) -> LightmapDrainBatch {
    let prepared = |block| PreparedLightmapBlock {
        generation: 2,
        content_tag: [3; 32],
        block,
        payload: LightmapBlockPayload::default(),
    };
    LightmapDrainBatch {
        generation: 2,
        content_tag: [3; 32],
        target_reset: Some(reset),
        ready: ready.iter().map(|&block| prepared(block)).collect(),
        ..Default::default()
    }
}

// AC 30 (P38): a new generation's reset between slices ends the spread: it
// frees every block, so no slice is left to apply, and nothing it frees is
// reported evicted. A failed reset leaves the spread where it was.
#[test]
fn a_reset_between_slices_ends_the_spread() {
    let mut h = crossed_layers(1);
    begin_spread(&mut h, 1);
    h.plan(&[], &[], &[]);
    h.gpu.execute(h.model.plan());
    h.gpu.assert_matches_mid_repack(&h.model);
    assert!(h.model.repack_spreading() && h.model.level_held());

    let batch = new_generation(vec![mandatory(4)], &[4]);
    let before = (h.model.snapshot(), h.model.spread_progress());
    h.model.plan_batch_from_empty(&batch);
    h.model.abort_drain();
    assert_eq!(h.model.snapshot().placement_difference(&before.0), None);
    assert_eq!(h.model.spread_progress(), before.1);
    assert!(h.model.level_held(), "a failed reset leaves the hold");

    let plan = h.model.plan_batch_from_empty(&batch);
    assert_eq!(copies(plan), 0);
    assert!(plan.evicted.is_empty(), "{:?}", plan.evicted);
    assert_eq!(plan.installed, vec![4]);
    assert!(!h.model.repack_spreading() && !h.model.level_held());
    assert!(matches!(h.model.spread_progress(), Some((_, _, true))));
    h.execute();
    assert_eq!(h.model.resident_blocks(), &[4]);

    let plan = h.drain(&[mandatory(1)], &[], &[1]);
    assert_eq!(plan.installed, vec![1]);
    assert_eq!(h.model.spread_progress(), None);
}

/// Each pool's allocator and reserved room, for the proof that a drain left
/// both alone.
fn pool_room(
    model: &LightmapPoolModel,
) -> Vec<(crate::lightmap_pool::BlockPool, Vec<Option<Slot>>)> {
    PoolKind::ALL
        .iter()
        .map(|&kind| {
            let pool = &model.pools[kind];
            let held = (0..pool.slots_vec().len() as u32)
                .map(|item| pool.room.slot(item))
                .collect();
            (pool.allocator.clone(), held)
        })
        .collect()
}

// AC 40 (P13), AC 9 (P3): while a repack spreads the level is held, and
// nothing else reaches either pool: the controller sends no target and no
// pair. A held drain installs nothing, evicts nothing, frees nothing, repacks
// and grows nothing, and leaves every allocator and reservation as it was, so
// no rect a pending copy reads or writes is let again. The first drain after
// the hold carries the delta withheld during it and the arrival as a waiter.
#[test]
fn nothing_reaches_a_pool_while_a_repack_spreads() {
    let mut h = crossed_layers(1);
    begin_spread(&mut h, 1);
    assert!(h.model.level_held());
    let layers = PoolKind::ALL.map(|kind| h.model.pool(kind).layers());

    // Every held drain leaves both pools alone.
    while h.model.repack_spreading() {
        let room = pool_room(&h.model);
        let plan = h.plan(&[], &[], &[]);
        assert!(plan.installed.is_empty() && plan.uploads.is_empty());
        assert!(plan.evicted.is_empty() && plan.refused.is_empty());
        assert!(plan.deferred.is_empty());
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            assert!(pool.repack.is_none() && pool.growth.is_none());
            assert!(pool.room_reserved.is_empty() && pool.room_returned.is_empty());
        }
        assert!(plan.table_writes.len() <= copies(plan));
        assert_eq!(pool_room(&h.model), room);
        assert_eq!(
            PoolKind::ALL.map(|kind| h.model.pool(kind).layers()),
            layers
        );
        h.gpu.execute(h.model.plan());
        h.gpu.assert_matches_mid_repack(&h.model);
    }
    h.gpu.assert_matches(&h.model);
    assert!(!h.model.level_held(), "the last slice ends the hold");

    let plan = h.drain_waiting(&[mandatory(6), band(7, 1)], &[0], &[4, 6, 7], &[4]);
    assert_eq!(plan.installed, vec![4, 6, 7]);
    let evicted: Vec<_> = plan.evicted.iter().map(|e| (e.block, e.reason)).collect();
    assert_eq!(evicted, vec![(0, EvictionReason::Untargeted)]);
}

// AC 11 (P4): a target or pair reaching a held level is a contract error,
// which tests catch: the model's mid-spread deferral is gone.
#[test]
#[should_panic(expected = "a target or pair reached a held level")]
fn a_target_reaching_a_held_level_breaks_the_contract() {
    let mut h = crossed_layers(1);
    begin_spread(&mut h, 1);
    h.plan(&[mandatory(6)], &[], &[]);
}

#[test]
#[should_panic(expected = "a target or pair reached a held level")]
fn a_pair_reaching_a_held_level_breaks_the_contract() {
    let mut h = crossed_layers(1);
    begin_spread(&mut h, 1);
    h.plan(&[], &[], &[4]);
}

/// One slice drain's counted work.
#[derive(Debug)]
struct SliceWork {
    copies: usize,
    /// Model writes: journal entries.
    writes: usize,
    /// Blocks the drain touched; its table-write and room passes walk each.
    touched: usize,
    table_writes: usize,
    micros: u128,
}

/// Run `pool`'s compaction at the production bound on rects, slice by slice:
/// the planning drain, then a drain per slice with nothing new. Returns the
/// copies in all and each slice drain's work.
fn spread_on_rects(pool: &mut CappedPool) -> (usize, Vec<SliceWork>) {
    pool.model
        .set_repack_copies_per_drain(streaming_gpu_limits().repack_copies_per_drain);
    let mut rects = Rects::of(&pool.model.residents_of(POOL));
    let plan = pool.plan_compaction();
    assert!(matches!(
        plan.pools[POOL].repack,
        Some(RepackKind::Compaction(_))
    ));
    assert!(plan.uploads.is_empty());
    assert!(copies(plan) <= streaming_gpu_limits().repack_copies_per_drain);
    for eviction in &plan.evicted {
        rects.remove(item(eviction.block));
    }
    for copy in &plan.pools[POOL].copies {
        rects.copy(copy);
    }
    rects.assert_matches(&pool.model);
    let (_, total, _) = pool
        .model
        .spread_progress()
        .expect("the compaction spreads");

    let mut slices = Vec::new();
    while pool.model.repack_spreading() {
        let start = std::time::Instant::now();
        pool.model.plan_drain(DrainRequest::default());
        let micros = start.elapsed().as_micros();
        let plan = pool.model.plan();
        assert!(plan.uploads.is_empty() && plan.evicted.is_empty());
        let (writes, touched) = pool.model.drain_work();
        for copy in &plan.pools[POOL].copies {
            rects.copy(copy);
        }
        rects.assert_matches(&pool.model);
        slices.push(SliceWork {
            copies: copies(plan),
            writes,
            touched,
            table_writes: plan.table_writes.len(),
            micros,
        });
    }
    let spare = pool.model.pool(POOL).spare_layer();
    assert_eq!(rects.in_layer(spare), 0, "a block left in the spare");
    (total, slices)
}

// AC 7 (P34): a slice drain's work follows its slice, never the pool. At about
// 900 blocks and twice that, every slice records at most the bound; each
// makes one model write per copy plus its progress, touches no more blocks
// than it copies, and writes no more table entries than it touches. Wall times
// print and are never asserted.
#[test]
fn slice_drains_on_the_capped_pool_do_work_bounded_by_the_slice_at_both_sizes() {
    let bound = streaming_gpu_limits().repack_copies_per_drain;
    let mut most = Vec::new();
    for size in [CappedSize::Base, CappedSize::Doubled] {
        let mut pool = CappedPool::build(size);
        let (total, slices) = spread_on_rects(&mut pool);
        let applied: usize = slices.iter().map(|work| work.copies).sum();
        assert!(
            total > 2 * bound,
            "{size:?}: {total} copies spread over too few slices"
        );
        assert!(
            applied < total,
            "the planning drain applied the first slice"
        );
        let (last, full) = slices.split_last().expect("a slice drain");
        for work in full.iter().chain([last]) {
            assert!(
                work.copies > 0 && work.copies <= bound,
                "{size:?}: {work:?}"
            );
            assert!(work.writes <= work.copies + 1, "{size:?}: {work:?}");
            assert!(work.touched <= work.copies, "{size:?}: {work:?}");
            assert!(work.table_writes <= work.touched, "{size:?}: {work:?}");
        }
        assert!(full.iter().all(|work| work.copies == bound), "{size:?}");
        for (at, work) in slices.iter().enumerate() {
            println!(
                "capped {size:?} slice drain {}: {} copies, {} model writes, {} blocks touched, \
                 {} table writes, {} µs",
                at + 1,
                work.copies,
                work.writes,
                work.touched,
                work.table_writes,
                work.micros,
            );
        }
        let writes = slices.iter().map(|work| work.writes).max().unwrap();
        let touched = slices.iter().map(|work| work.touched).max().unwrap();
        println!(
            "capped {size:?}: {total} copies, {} slice drains after the planning drain, at most \
             {writes} model writes and {touched} blocks touched a slice drain",
            slices.len(),
        );
        most.push((slices.len(), writes, touched));
    }
    let (base, doubled) = (most[0], most[1]);
    assert!(
        doubled.0 > base.0,
        "the doubled pool spreads over more drains"
    );
    assert!(doubled.1 <= bound + 1 && doubled.2 <= bound, "{doubled:?}");
}
