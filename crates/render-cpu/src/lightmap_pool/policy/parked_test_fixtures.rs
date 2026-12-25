// Shared fixtures of the slice suites: the rect mirror, the slice tallies, and the history drivers.
//
// The packing and hallway history drivers send one model, or several in
// lockstep, the drains a history makes. The rect mirror replays copies on
// resident rects alone, so it checks pools too large for the texel mirror.

use std::cell::Cell;
use std::collections::HashMap;

use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use super::compaction_proptests::{History, history, packs};
use super::compaction_scale_tests::{
    BLOCKS_PER_LAYER, Rng, hallway_mix, scratch_layers as hallway_scratch_layers,
};
use super::pool_test_fixtures::*;
use super::*;

/// A rect as the mirrors compare it: place and slot extent, owner aside.
pub(super) fn rect_of(slot: Slot) -> (BlockPlacement, u32, u32) {
    (placement_of(slot), slot.width, slot.height)
}

/// The pool under test's resident rects as the GPU holds them. A copy moves
/// a block's rect, and the texels it leaves behind count as gone.
#[derive(Default)]
pub(super) struct Rects {
    pub(super) at: HashMap<u32, Slot>,
    by_layer: HashMap<u32, Vec<u32>>,
}

impl Rects {
    pub(super) fn of(residents: &[(u32, Slot)]) -> Self {
        let mut rects = Self::default();
        for &(item, slot) in residents {
            rects.land(item, slot);
        }
        rects
    }

    pub(super) fn rect(&self, item: u32) -> Option<(BlockPlacement, u32, u32)> {
        self.at.get(&item).map(|&slot| rect_of(slot))
    }

    pub(super) fn remove(&mut self, item: u32) {
        if let Some(slot) = self.at.remove(&item) {
            let layer = self.by_layer.get_mut(&slot.layer).expect("a rect sits in its layer");
            layer.retain(|&other| other != item);
        }
    }

    /// Put `item` at `slot`, which must overlap no other resident rect.
    pub(super) fn land(&mut self, item: u32, slot: Slot) {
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
    pub(super) fn copy(&mut self, copy: &PoolCopy) -> u32 {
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

    pub(super) fn in_layer(&self, layer: u32) -> usize {
        self.by_layer.get(&layer).map_or(0, Vec::len)
    }

    /// Every resident of the pool under test sits where the mirror holds it.
    pub(super) fn assert_matches(&self, model: &LightmapPoolModel) {
        let residents = model.residents_of(POOL);
        assert_eq!(self.at.len(), residents.len(), "resident count");
        for (item, slot) in residents {
            assert_eq!(self.rect(item), Some(rect_of(slot)), "item {item}");
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct SliceTally {
    pub(super) compactions: Cell<u64>,
    /// Compactions that applied over more than one slice.
    pub(super) sliced: Cell<u64>,
    pub(super) slices: Cell<u64>,
    pub(super) copies: Cell<u64>,
    /// Slices after which a block sat in the spare with slices still to come.
    pub(super) spare_held: Cell<u64>,
    /// Blocks a slice left neither where they started nor at their seat: a
    /// parked layout no shelf of either allocator describes.
    pub(super) parked_between_slices: Cell<u64>,
    pub(super) downward_repacks: Cell<u64>,
    pub(super) downward_copies: Cell<u64>,
    /// Downward copies into the spare, each staging a block there.
    pub(super) downward_staged: Cell<u64>,
}

pub(super) fn add(cell: &Cell<u64>, by: u64) {
    cell.set(cell.get() + by);
}

pub(super) fn print_tally(label: &str, tally: &SliceTally) {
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

/// What a history drives: one model, or several in lockstep.
pub(super) trait Driven {
    /// The model a history reads targets, residency and the hold from.
    fn model(&self) -> &LightmapPoolModel;
    fn drain(&mut self, request: DrainRequest<'_>);

    fn is_resident(&self, block: u32) -> bool {
        self.model().is_resident(block)
    }
}

/// Sends one history step as the controller does. A held level takes no
/// target and no pair, so a hold drains out first, a drain a slice; the
/// pairs a held drain handed back, `waiting`, ride the step's drain as
/// waiters while still targeted and not resident. Afterwards `waiting`
/// holds the pairs this step's drain handed back, if it began a hold.
pub(super) fn send_step(
    driven: &mut dyn Driven,
    waiting: &mut Vec<u32>,
    set: &[LightmapTarget],
    remove: &[u32],
    ready: &[u32],
) {
    while driven.model().level_held() {
        driven.drain(DrainRequest::default());
    }
    let model = driven.model();
    waiting.retain(|&block| {
        let targeted = model.target(block).is_some() || set.iter().any(|t| t.block == block);
        targeted && !remove.contains(&block) && !model.is_resident(block)
    });
    waiting.sort_unstable();
    waiting.dedup();
    let mut all = ready.to_vec();
    all.extend(waiting.iter().filter(|block| !ready.contains(block)));
    driven.drain(DrainRequest {
        target_reset: None,
        target_set: set,
        target_remove: remove,
        ready: &all,
        waiters: waiting,
        cut: &[],
        bounds: DrainBounds::Play,
    });
    waiting.clear();
    let model = driven.model();
    if model.level_held() {
        waiting.extend_from_slice(&model.plan().deferred);
    }
}

/// Drive `history` as `compaction_proptests` does, every pair in the drain
/// its target arrives.
pub(super) fn drive_packing_history(history: &History, extents: &[(u32, u32)], layers: u32, driven: &mut dyn Driven) {
    let count = extents.len();
    let all = if count == 64 { u64::MAX } else { (1 << count) - 1 };
    let (mut mandatory_set, mut band_set) = (0u64, 0u64);
    let mut waiting = Vec::new();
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
        send_step(driven, &mut waiting, &set, &remove, &ready);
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
    let mut waiting = Vec::new();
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
        send_step(driven, &mut waiting, &set, &remove, &ready);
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
