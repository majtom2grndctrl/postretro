// Compactions applied in slices against the replayed target, and the downward pass's copy prefixes.
//
// The history suites drive one history on several models in lockstep: the
// replayed reference (`commit_target`), production's one slice, and checked
// slices at each bound, whose every slice is recorded and replayed on rects
// (and, in the small pools, on texels). Every drain must leave every model in
// the reference's state, so a later allocation sequence that differed would
// show as a later drain that differs.

use std::cell::Cell;
use std::collections::HashMap;

use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use super::compaction_proptests::{History, extents_of, history, packs};
use super::compaction_scale_tests::{
    BLOCKS_PER_LAYER, Rng, SCALE_ALIGN, SCALE_EDGE, hallway_mix, hallway_tour_model,
    scratch_layers as hallway_scratch_layers,
};
use super::gpu_mirror::GpuMirror;
use super::parked_checks::{CheckedSlices, SliceRecord, Slicing};
use super::pool_test_fixtures::*;
use super::*;

/// Copies per slice the checked models apply: one, a few, and all of them.
const BOUNDS: [usize; 4] = [1, 2, 7, usize::MAX];

/// A rect as the mirrors compare it: place and slot extent, owner aside.
fn rect_of(slot: Slot) -> (BlockPlacement, u32, u32) {
    (placement_of(slot), slot.width, slot.height)
}

/// `item`'s true extent in the pool under test, as its upload writes it.
fn true_extent(model: &LightmapPoolModel, item: u32) -> (u32, u32) {
    let block = POOL.block_of(item);
    match POOL {
        PoolKind::Lightmap => model.extent(block),
        PoolKind::Mask => model.demand.mask_extents(block)[plane_of(block)],
    }
}

/// The pool under test's resident rects as the GPU holds them. A copy moves
/// a block's rect, and the texels it leaves behind count as gone.
#[derive(Default)]
struct Rects {
    at: HashMap<u32, Slot>,
    by_layer: HashMap<u32, Vec<u32>>,
}

impl Rects {
    fn of(residents: &[(u32, Slot)]) -> Self {
        let mut rects = Self::default();
        for &(item, slot) in residents {
            rects.land(item, slot);
        }
        rects
    }

    fn rect(&self, item: u32) -> Option<(BlockPlacement, u32, u32)> {
        self.at.get(&item).map(|&slot| rect_of(slot))
    }

    fn remove(&mut self, item: u32) {
        if let Some(slot) = self.at.remove(&item) {
            let layer = self.by_layer.get_mut(&slot.layer).expect("a rect sits in its layer");
            layer.retain(|&other| other != item);
        }
    }

    /// Put `item` at `slot`, which must overlap no other resident rect.
    fn land(&mut self, item: u32, slot: Slot) {
        self.remove(item);
        let layer = self.by_layer.entry(slot.layer).or_default();
        for &other in layer.iter() {
            let o = self.at[&other];
            let apart = o.x + o.width <= slot.x
                || slot.x + slot.width <= o.x
                || o.y + o.height <= slot.y
                || slot.y + slot.height <= o.y;
            assert!(apart, "item {item} lands on item {other} at {slot:?}");
        }
        layer.push(item);
        self.at.insert(item, slot);
    }

    /// Run `copy`: it must read one resident block's whole rect, in another
    /// layer than it writes, and land on room no other resident holds.
    /// Returns the item it moved.
    fn copy(&mut self, copy: &PoolCopy) -> u32 {
        assert_ne!(copy.src.layer, copy.dst.layer, "a copy within one layer: {copy:?}");
        let item = self
            .by_layer
            .get(&copy.src.layer)
            .and_then(|layer| {
                layer.iter().copied().find(|item| {
                    rect_of(self.at[item]) == (copy.src, copy.width, copy.height)
                })
            })
            .unwrap_or_else(|| panic!("no whole block to read at {copy:?}"));
        let slot = Slot {
            layer: copy.dst.layer,
            x: copy.dst.x,
            y: copy.dst.y,
            ..self.at[&item]
        };
        self.land(item, slot);
        item
    }

    fn in_layer(&self, layer: u32) -> usize {
        self.by_layer.get(&layer).map_or(0, Vec::len)
    }

    /// Every resident of the pool under test sits where the mirror holds it.
    fn assert_matches(&self, model: &LightmapPoolModel) {
        let residents = model.residents_of(POOL);
        assert_eq!(self.at.len(), residents.len(), "resident count");
        for (item, slot) in residents {
            assert_eq!(self.rect(item), Some(rect_of(slot)), "item {item}");
        }
    }
}

#[derive(Debug, Default)]
struct SliceTally {
    compactions: Cell<u64>,
    /// Compactions that applied over more than one slice.
    sliced: Cell<u64>,
    slices: Cell<u64>,
    copies: Cell<u64>,
    /// Slices after which a block sat in the spare with slices still to come.
    spare_held: Cell<u64>,
    /// Blocks a slice left neither where they started nor at their seat: a
    /// parked layout no shelf of either allocator describes.
    parked_between_slices: Cell<u64>,
    downward_repacks: Cell<u64>,
    downward_copies: Cell<u64>,
    /// Downward copies into the spare, each staging a block there.
    downward_staged: Cell<u64>,
}

fn add(cell: &Cell<u64>, by: u64) {
    cell.set(cell.get() + by);
}

/// Replay `records`, the slices one drain recorded, on rects and, given one,
/// on `texels`, the texel mirror as the drain found it. After every slice:
/// each copy read one resident block whole and landed on room no other holds,
/// so resident rects stay disjoint; each block a slice moved sits where its
/// copy put it, and the model names every block a copy moved; in full
/// records every resident block holds its own texels. The last slice leaves
/// the spare empty. A slice between the first and last makes one model write
/// per copy plus its progress, and the first adds only its band drops.
fn check_slices(
    records: &[SliceRecord],
    bound: usize,
    mut texels: Option<GpuMirror>,
    model: &LightmapPoolModel,
    tally: &SliceTally,
) {
    let mut rects = Rects::default();
    let mut sources: HashMap<u32, BlockPlacement> = HashMap::new();
    let mut between: Vec<(u32, BlockPlacement)> = Vec::new();
    let mut slices = 0;
    for record in records.iter().filter(|record| record.kind == POOL) {
        if record.began {
            let before = record.before.as_deref().expect("a first slice records residents");
            rects = Rects::of(before);
            sources = before.iter().map(|&(item, slot)| (item, placement_of(slot))).collect();
            between.clear();
            slices = 0;
            add(&tally.compactions, 1);
        }
        slices += 1;
        let copies = record.copies.len();
        assert!(copies <= bound, "a slice of {copies} copies past a bound of {bound}");
        for &(item, slot) in &record.changed {
            if slot.is_none() {
                rects.remove(item);
            }
        }
        let moved: Vec<u32> = record.copies.iter().map(|copy| rects.copy(copy)).collect();
        if let Some(texels) = texels.as_mut() {
            for copy in &record.copies {
                texels.copy(POOL, copy);
            }
        }
        for &(item, slot) in &record.changed {
            assert_eq!(rects.rect(item), slot.map(rect_of), "item {item} after a slice");
        }
        for item in moved {
            assert!(
                record.changed.iter().any(|&(changed, slot)| changed == item && slot.is_some()),
                "a copy moved item {item} and the model did not follow it"
            );
            if !record.ended {
                between.push((item, rects.rect(item).unwrap().0));
            }
        }
        if let Some(residents) = &record.residents {
            assert_eq!(rects.at.len(), residents.len(), "resident count after a slice");
            for &(item, slot) in residents {
                assert_eq!(rects.rect(item), Some(rect_of(slot)), "item {item}");
                if let Some(texels) = &texels {
                    let (width, height) = true_extent(model, item);
                    texels.assert_holds(POOL, item, placement_of(slot), width, height);
                }
            }
        }
        if !record.ended {
            let progress = copies + 1 + record.frees;
            assert_eq!(record.writes, progress, "a slice's model writes");
            assert!(record.began || record.frees == 0, "only a first slice frees");
            add(&tally.spare_held, u64::from(rects.in_layer(record.spare) > 0));
        } else {
            assert_eq!(rects.in_layer(record.spare), 0, "the spare ends empty");
            let seats: HashMap<u32, BlockPlacement> = record
                .residents
                .as_deref()
                .expect("a last slice records residents")
                .iter()
                .map(|&(item, slot)| (item, placement_of(slot)))
                .collect();
            let parked = between.iter().filter(|&&(item, at)| {
                sources.get(&item) != Some(&at) && seats.get(&item) != Some(&at)
            });
            add(&tally.parked_between_slices, parked.count() as u64);
            add(&tally.sliced, u64::from(slices > 1));
        }
        add(&tally.slices, 1);
        add(&tally.copies, copies as u64);
    }
}

/// One history driven on every way a compaction can apply. Every drain must
/// leave them all in the replayed reference's state, plan included.
struct Lockstep {
    reference: LightmapPoolModel,
    whole: LightmapPoolModel,
    sliced: Vec<(usize, LightmapPoolModel)>,
}

impl Lockstep {
    fn new(make: impl Fn() -> LightmapPoolModel, undo_every: usize, full: bool) -> Self {
        let mut reference = make();
        reference.slicing = Slicing::Reference;
        let sliced = BOUNDS
            .iter()
            .map(|&bound| {
                let mut model = make();
                model.slicing = Slicing::Checked(CheckedSlices::new(bound, undo_every, full));
                (bound, model)
            })
            .collect();
        Self {
            reference,
            whole: make(),
            sliced,
        }
    }

    /// Plan one drain on every model, check they agree, and return each
    /// bound's slice records.
    fn drain(&mut self, request: DrainRequest<'_>) -> Vec<(usize, Vec<SliceRecord>)> {
        self.reference.plan_drain(request);
        let plan = format!("{:?}", self.reference.plan());
        let state = self.reference.snapshot();
        let agree = |label: &str, model: &LightmapPoolModel| {
            assert_eq!(format!("{:?}", model.plan()), plan, "{label}: plan");
            assert_eq!(model.snapshot(), state, "{label}: model state");
        };
        self.whole.plan_drain(request);
        agree("one slice", &self.whole);
        self.sliced
            .iter_mut()
            .map(|(bound, model)| {
                model.plan_drain(request);
                agree(&format!("slices of {bound}"), model);
                let Slicing::Checked(checks) = &mut model.slicing else {
                    unreachable!("a sliced model checks its slices");
                };
                (*bound, std::mem::take(&mut checks.records))
            })
            .collect()
    }
}

/// What a history drives: one model, or several in lockstep.
pub(super) trait Driven {
    fn is_resident(&self, block: u32) -> bool;
    fn drain(&mut self, request: DrainRequest<'_>);
}

/// Drive `history` as `compaction_proptests` does, every pair in the drain
/// its target arrives.
pub(super) fn drive_packing_history(history: &History, extents: &[(u32, u32)], layers: u32, driven: &mut dyn Driven) {
    let count = extents.len();
    let all = if count == 64 { u64::MAX } else { (1 << count) - 1 };
    let (mut mandatory_set, mut band_set) = (0u64, 0u64);
    for step in &history.steps {
        let leaving = step.leave & all & (mandatory_set | band_set);
        let mut arriving = step.arrive & all & !leaving & !mandatory_set;
        while arriving != 0 && !packs(extents, (mandatory_set & !leaving) | arriving, layers) {
            arriving &= !(1 << (63 - arriving.leading_zeros()));
        }
        let next = (mandatory_set & !leaving) | arriving;
        if !packs(extents, next, layers) {
            continue;
        }
        let banded = step.band & all & !next & !band_set & !leaving;
        let set: Vec<_> = (0..count as u32)
            .filter_map(|b| {
                if arriving >> b & 1 != 0 {
                    Some(mandatory(b))
                } else if banded >> b & 1 != 0 {
                    Some(band(b, b % 7))
                } else {
                    None
                }
            })
            .collect();
        let remove: Vec<u32> = (0..count as u32).filter(|&b| leaving >> b & 1 != 0).collect();
        let ready: Vec<u32> = (0..count as u32)
            .filter(|&b| (arriving | banded) >> b & 1 != 0 && !driven.is_resident(b))
            .collect();
        driven.drain(DrainRequest {
            target_reset: None,
            target_set: &set,
            target_remove: &remove,
            ready: &ready,
        });
        mandatory_set = next;
        let resident = (0..count as u32).fold(0, |bits, b| bits | u64::from(driven.is_resident(b)) << b);
        band_set = (band_set | banded) & !leaving & !arriving & resident;
    }
}

/// A hallway history's blocks, drawn from the mix, and the generator that
/// goes on to draw its steps.
pub(super) fn hallway_blocks(seed: u64, layers: u32) -> (Vec<(u32, u32)>, Rng) {
    let mix = hallway_mix();
    let mut rng = Rng::new(seed);
    let extents = (0..BLOCKS_PER_LAYER * layers as usize)
        .map(|_| mix[rng.below(mix.len())])
        .collect();
    (extents, rng)
}

/// Drive a hallway history as `compaction_scale_tests` does: departures a
/// few at a time, arrivals while the demand packs into all but `spare`
/// layers, and band blocks in whatever gaps they find.
pub(super) fn drive_hallway_history(
    extents: &[(u32, u32)],
    mut rng: Rng,
    layers: u32,
    steps: usize,
    spare: u32,
    driven: &mut dyn Driven,
) {
    let pack_limit = layers - spare;
    let mut demand: Vec<u32> = Vec::new();
    for _ in 0..steps {
        let mut remove = Vec::new();
        let (leaving, trying) = if spare == 0 {
            (rng.below(8), 1 + rng.below(12))
        } else {
            (rng.below(5), 4 + rng.below(30))
        };
        for _ in 0..leaving {
            if !demand.is_empty() {
                remove.push(demand.swap_remove(rng.below(demand.len())));
            }
        }
        let mut set = Vec::new();
        let mut ready = Vec::new();
        for _ in 0..trying {
            let block = rng.below(extents.len()) as u32;
            let free = !demand.contains(&block) && !remove.contains(&block);
            if free && !set.iter().any(|t: &LightmapTarget| t.block == block) {
                demand.push(block);
                if hallway_scratch_layers(extents, &demand) <= pack_limit {
                    set.push(mandatory(block));
                    if !driven.is_resident(block) {
                        ready.push(block);
                    }
                } else {
                    demand.pop();
                }
            }
        }
        for _ in 0..rng.below(3) {
            let block = rng.below(extents.len()) as u32;
            let free = !demand.contains(&block) && !remove.contains(&block);
            if free && !set.iter().any(|t: &LightmapTarget| t.block == block) {
                set.push(band(block, rng.below(8) as u32));
                if !driven.is_resident(block) {
                    ready.push(block);
                }
            }
        }
        driven.drain(DrainRequest {
            target_reset: None,
            target_set: &set,
            target_remove: &remove,
            ready: &ready,
        });
    }
}

/// A lockstep run whose slices replay on rects, and on texels when the pool
/// is small enough to mirror.
struct LockstepRun<'a> {
    models: Lockstep,
    texels: Option<GpuMirror>,
    tally: &'a SliceTally,
}

impl Driven for LockstepRun<'_> {
    fn is_resident(&self, block: u32) -> bool {
        self.models.reference.is_resident(block)
    }

    fn drain(&mut self, request: DrainRequest<'_>) {
        let records = self.models.drain(request);
        let reference = &self.models.reference;
        for (bound, records) in &records {
            if records.is_empty() {
                continue;
            }
            check_slices(records, *bound, self.texels.clone(), reference, self.tally);
        }
        if let Some(texels) = self.texels.as_mut() {
            texels.execute(reference.plan());
            texels.assert_matches(reference);
        }
    }
}

pub(super) fn run_proptest_histories(cases: u32, run: impl Fn(&History)) {
    let config = Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    };
    let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
    TestRunner::new_with_rng(config, rng)
        .run(&history(), |history| {
            run(&history);
            Ok(())
        })
        .unwrap();
}

fn print_tally(label: &str, tally: &SliceTally) {
    println!(
        "{label}: {} compactions, {} over several slices, {} slices, {} copies, {} slices \
         leaving a block in the spare, {} blocks parked between slices; {} downward repacks, \
         {} downward copies, {} staged in the spare",
        tally.compactions.get(),
        tally.sliced.get(),
        tally.slices.get(),
        tally.copies.get(),
        tally.spare_held.get(),
        tally.parked_between_slices.get(),
        tally.downward_repacks.get(),
        tally.downward_copies.get(),
        tally.downward_staged.get(),
    );
}

#[test]
fn compaction_slices_match_the_replayed_target_across_packing_histories() {
    let tally = SliceTally::default();
    run_proptest_histories(512, |history| {
        let extents = extents_of(history);
        let make = || test_model(extents.clone(), ALIGN, EDGE, history.layers, u32::MAX);
        let Some(probe) = make() else {
            return;
        };
        let layers = probe.pool(POOL).layers();
        let models = Lockstep::new(|| make().unwrap(), 1, true);
        let texels = Some(GpuMirror::new(&models.reference));
        let mut run = LockstepRun {
            models,
            texels,
            tally: &tally,
        };
        drive_packing_history(history, &extents, layers, &mut run);
    });
    print_tally("packing histories", &tally);
    // A generator that stops reaching compaction, or a parked layout, proves
    // nothing. Each compaction counts once per bound.
    assert!(tally.compactions.get() >= 4 * 100, "only {} compactions", tally.compactions.get());
    assert!(tally.sliced.get() >= 2 * 100, "only {} sliced", tally.sliced.get());
    assert!(tally.spare_held.get() > 0, "no slice left a block in the spare");
    assert!(tally.parked_between_slices.get() > 0, "no block parked between slices");
}

#[test]
fn compaction_slices_match_the_replayed_target_across_hallway_histories() {
    let tally = SliceTally::default();
    let run = |seed: u64, layers: u32, steps: usize, spare: u32| {
        let (extents, rng) = hallway_blocks(seed, layers);
        let make = || test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap();
        // Undoing every slice of a real-scale pool costs minutes; every
        // first and last slice and a spread between them still undo.
        let models = Lockstep::new(make, 97, false);
        let mut lockstep = LockstepRun {
            models,
            texels: None,
            tally: &tally,
        };
        drive_hallway_history(&extents, rng, layers, steps, spare, &mut lockstep);
    };
    run(1, 27, 160, 0);
    run(2, 27, 160, 0);
    run(1, 12, 80, 1);
    print_tally("hallway histories", &tally);
    assert!(tally.compactions.get() >= 4 * 20, "only {} compactions", tally.compactions.get());
    assert!(tally.sliced.get() >= 3 * 20, "only {} sliced", tally.sliced.get());
    assert!(tally.parked_between_slices.get() > 0, "no block parked between slices");
}

#[test]
fn compaction_slices_match_the_replayed_target_on_the_hallway_tour() {
    let tally = SliceTally::default();
    let (_, arrivals) = hallway_tour_model();
    let mut models = Lockstep::new(|| hallway_tour_model().0, 1, false);
    let set: Vec<LightmapTarget> = arrivals.iter().map(|&block| mandatory(block)).collect();
    let records = models.drain(DrainRequest {
        target_reset: None,
        target_set: &set,
        target_remove: &[],
        ready: &arrivals,
    });
    let plan = models.reference.plan();
    assert!(matches!(plan.pools[POOL].repack, Some(RepackKind::Compaction(_))));
    assert_eq!(plan.installed, arrivals);
    for (bound, records) in &records {
        check_slices(records, *bound, None, &models.reference, &tally);
    }
    print_tally("hallway tour", &tally);
    assert_eq!(tally.compactions.get(), 4);
    assert_eq!(tally.sliced.get(), 3, "every bound but the whole one slices");
}

/// Two half-full layers no arrival fits, as `compaction_tests`' crossed
/// layers, with a band block in a gap the compaction cannot keep, and the
/// arrival targeted with no room and no pair yet.
fn crossed_layers_with_band() -> Harness {
    let extents = [(32, 64), (20, 64), (32, 64), (20, 64), (24, 64), (12, 64)];
    let mut h = Harness::new(&extents, 2);
    h.drain(&[mandatory(0), mandatory(1)], &[], &[0, 1]);
    h.drain(&[mandatory(2), mandatory(3)], &[], &[2, 3]);
    h.drain(&[band(5, 3)], &[], &[5]);
    h.drain(&[mandatory(4)], &[], &[]);
    assert!(h.model.is_resident(5));
    assert!(reserved(h.model.plan()).is_empty(), "no room for the arrival");
    h
}

// Milestone 2's shape on one compaction: a landing drain applies the first
// slice, later drains one slice each, and a drain that fails undoes its slice
// alone. Each slice's table writes reach the mirror with its copies, so every
// entry addresses texels that slice or an earlier one put there.
#[test]
fn compaction_slice_drains_undo_to_the_slice_before_and_apply_again_identically() {
    let mut whole = crossed_layers_with_band();
    whole.model.drain_compaction_start(POOL, usize::MAX);
    let copies = whole.model.plan().pools[POOL].copies.len();
    assert!(copies >= 3, "{copies} copies leave nothing to slice");
    whole.execute();
    whole.drain(&[], &[], &[4]);

    for bound in [1, 2] {
        let mut h = crossed_layers_with_band();
        h.model.drain_compaction_start(POOL, bound);
        assert!(matches!(h.model.plan().pools[POOL].repack, Some(RepackKind::Compaction(_))));
        assert!(
            h.model.plan().evicted.iter().any(|e| e.block == 5),
            "the first slice drops the unseated band"
        );
        assert!(!h.model.is_resident(5));
        h.gpu.execute(h.model.plan());
        h.gpu.assert_matches_mid_repack(&h.model);
        let mut applied = h.model.plan().pools[POOL].copies.len();
        while h.model.compaction_progress(POOL) != Some((Some(copies as u32), true)) {
            let before = (h.model.snapshot(), h.model.compaction_progress(POOL));
            h.model.drain_compaction_slice(POOL, bound);
            let plan = format!("{:?}", h.model.plan());
            let after = (h.model.snapshot(), h.model.compaction_progress(POOL));
            h.model.abort_drain();
            assert!(h.model.plan().pools[POOL].copies.is_empty());
            assert_eq!((h.model.snapshot(), h.model.compaction_progress(POOL)), before);
            h.model.drain_compaction_slice(POOL, bound);
            assert_eq!(format!("{:?}", h.model.plan()), plan);
            assert_eq!((h.model.snapshot(), h.model.compaction_progress(POOL)), after);
            let slice = h.model.plan().pools[POOL].copies.len();
            assert!(slice <= bound && slice > 0, "a slice of {slice} copies");
            applied += slice;
            h.gpu.execute(h.model.plan());
            h.gpu.assert_matches_mid_repack(&h.model);
        }
        assert_eq!(applied, copies);
        h.gpu.assert_matches(&h.model);
        assert!(!h.model.is_resident(4));
        assert!(h.model.pools[POOL].room.slot(item(4)).is_some(), "room held for the arrival");
        h.drain(&[], &[], &[4]);
        assert!(h.model.is_resident(4));
        assert_eq!(h.model.snapshot(), whole.model.snapshot(), "slices of {bound}");
    }
}

/// One production model whose every drain runs copy by copy on rects.
struct PrefixRun<'a> {
    model: LightmapPoolModel,
    rects: Rects,
    tally: &'a SliceTally,
}

impl Driven for PrefixRun<'_> {
    fn is_resident(&self, block: u32) -> bool {
        self.model.is_resident(block)
    }

    /// Evictions first, then each copy in order, each checked as it lands,
    /// then uploads. A failed check names the copy prefix that broke.
    fn drain(&mut self, request: DrainRequest<'_>) {
        self.model.plan_drain(request);
        let plan = self.model.plan();
        for eviction in &plan.evicted {
            self.rects.remove(item(eviction.block));
        }
        let downward = plan.pools[POOL].repack == Some(RepackKind::Downward);
        let spare = self.model.pools[POOL].spare_layer();
        for copy in &plan.pools[POOL].copies {
            self.rects.copy(copy);
            if downward {
                add(&self.tally.downward_copies, 1);
                add(&self.tally.downward_staged, u64::from(copy.dst.layer == spare));
            }
        }
        add(
            &self.tally.downward_repacks,
            u64::from(downward && !plan.pools[POOL].copies.is_empty()),
        );
        for upload in &plan.uploads {
            let at = upload_at(upload);
            let (width, height) = self.model.pools[POOL].alloc_extent(item(upload.block));
            let slot = Slot {
                layer: at.layer,
                x: at.x,
                y: at.y,
                width,
                height,
                owner: 0,
            };
            self.rects.land(item(upload.block), slot);
        }
        self.rects.assert_matches(&self.model);
    }
}

// The downward pass stages blocks through the spare: out to it, in from
// above, back from it. Its copy list is valid after every prefix when every
// copy reads a resident block whole and lands on room no resident holds.
#[test]
fn downward_repack_copies_stay_valid_after_every_prefix_across_packing_histories() {
    let tally = SliceTally::default();
    run_proptest_histories(1024, |history| {
        let extents = extents_of(history);
        let Some(model) = test_model(extents.clone(), ALIGN, EDGE, history.layers, u32::MAX) else {
            return;
        };
        let layers = model.pool(POOL).layers();
        let mut run = PrefixRun {
            model,
            rects: Rects::default(),
            tally: &tally,
        };
        drive_packing_history(history, &extents, layers, &mut run);
    });
    print_tally("packing histories, copy prefixes", &tally);
    assert!(tally.downward_repacks.get() >= 50, "only {} downward repacks", tally.downward_repacks.get());
    assert!(tally.downward_staged.get() > 0, "no downward copy staged through the spare");
}

#[test]
fn downward_repack_copies_stay_valid_after_every_prefix_across_hallway_histories() {
    let tally = SliceTally::default();
    for (seed, layers, steps, spare) in [(1, 27, 200, 0), (2, 27, 200, 0), (1, 12, 100, 1)] {
        let (extents, rng) = hallway_blocks(seed, layers);
        let mut run = PrefixRun {
            model: test_model(extents.clone(), SCALE_ALIGN, SCALE_EDGE, layers, u32::MAX).unwrap(),
            rects: Rects::default(),
            tally: &tally,
        };
        drive_hallway_history(&extents, rng, layers, steps, spare, &mut run);
    }
    print_tally("hallway histories, copy prefixes", &tally);
    assert!(tally.downward_repacks.get() >= 10, "only {} downward repacks", tally.downward_repacks.get());
}
