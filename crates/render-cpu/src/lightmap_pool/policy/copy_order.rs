// Copy order for a compaction: target layers built one at a time, through one layer kept empty.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Works on one pool's blocks, wholly on the CPU, before any copy records: it
// simulates the layout hop by hop, so its copy list is valid by construction.
// The target's layers are not tied to pool layers. The spare starts empty, so
// the first target layer builds there: every block lands in one pass, with no
// cycle to break, wherever it came from. Then the least-full open layer parks
// its blocks in free space elsewhere, and that layer, now empty, takes the next
// target layer. A target layer that finds no empty layer builds over the open
// layer with the fewest texels in its way, parking only those. Each hop crosses
// layers, as WebGPU requires. A target layer left on the spare's index moves to
// the one pool layer left open, so the spare ends empty, where the texture
// keeps it. Nothing here allocates texture memory: the spare layer is the whole
// staging budget.
//
// Area never stops this. The array has a layer more than the target fills, so
// free space always adds up to a whole layer, and a layer's blocks always fit
// it by area. Fragmentation can: a block can find no hole. `Err` means that
// happened, not that no order exists.
//
// The order's steps live beside this file: `landing` builds target layers,
// `parking` finds free space and clears layers, `layout` simulates hops, and
// `grid` indexes the layout by place so no step scans a whole layer per block.
// The planner before that index is kept as `reference`, for tests, and
// `checked` runs it beside the indexed one to compare.

#[cfg(test)]
pub(super) mod checked;
mod grid;
mod landing;
mod layout;
mod parking;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::BlockPlacement;
use super::plan::PoolCopy;
use grid::Grid;

/// One block a compaction plans around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BlockMove {
    /// Where its texels are. `None` for a block still to upload: it needs its
    /// target rect clear, and no copy.
    pub src: Option<BlockPlacement>,
    /// Its rect in the target, whose `layer` numbers the target's layers, not
    /// the pool's.
    pub dst: BlockPlacement,
    pub width: u32,
    pub height: u32,
}

/// What a compaction plans over.
#[derive(Debug, Clone, Copy)]
pub(super) struct CopyOrderInput<'a> {
    /// Every surviving block. Blocks being dropped are not in it, so their
    /// rects count as free.
    pub moves: &'a [BlockMove],
    /// The pool's usable layers, and the target's. The spare is the array
    /// index past them, and must be empty.
    pub layers: u32,
    pub edge: u32,
    /// A planning worker's cancel flag. Once it is set, the order stops at
    /// its next check and finds none, undoing nothing. `None` where nothing
    /// can drop the order and nothing is checked: the in-drain planner of the
    /// level compiler's dry run, the harnesses and the equivalence reference.
    pub cancel: Option<&'a AtomicBool>,
}

/// No order through the one spare was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NoCopyOrder;

/// What one planned order took, for diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyOrderStats {
    /// Blocks with a new place, whatever it took to get them there.
    pub moved_blocks: u32,
    /// Hops into free space, out of a layer that had to clear.
    pub parked: u32,
    /// Target layers built over a layer that could not be emptied first.
    pub built_over: u32,
}

/// One simulated hop, kept so a failed step can be undone.
#[derive(Debug, Clone, Copy)]
struct Hop {
    block: u32,
    from: Option<BlockPlacement>,
    parked: bool,
}

/// Reused buffers, so repeated compactions keep their capacity.
#[derive(Debug, Default)]
pub(super) struct CopyOrderScratch {
    at: Vec<Option<BlockPlacement>>,
    /// Block indices per array layer, the spare last.
    occupants: Vec<Vec<u32>>,
    /// Each placed block's index in its layer's `occupants`.
    occupant_at: Vec<u32>,
    /// Texels held per array layer.
    used: Vec<u64>,
    /// Layers no target layer has claimed yet.
    open: Vec<bool>,
    /// Block indices per target layer.
    by_target: Vec<Vec<u32>>,
    /// Target layers not built yet, tallest first.
    todo: Vec<u32>,
    /// Blocks of the target layer being built, not yet landed.
    landing: Vec<u32>,
    /// `(sort key, tie break, layer)` of the layers a step can use.
    ranked: Vec<(u64, Reverse<u64>, u32)>,
    /// Blocks a step must clear, largest last.
    clearing: Vec<u32>,
    /// `(texels held, layer)`, the fullest first, for one park.
    fullest: Vec<(Reverse<u64>, u32)>,
    hops: Vec<Hop>,
    /// The pool layer each target layer landed on.
    pub homes: Vec<u32>,
    /// Where blocks sit and where they go, by place.
    grid: Grid,
    /// What one grid query found.
    found: Vec<u32>,
    /// The landing in progress, `(target, layer)`: while it runs, each hop
    /// updates the texels in the way of the blocks still waiting.
    landing_on: Option<(u32, u32)>,
    /// Per block: waiting to land in the landing in progress, and its texels
    /// in the way there.
    waiting: Vec<bool>,
    in_the_way: Vec<u64>,
    /// Waiting blocks by `(texels in the way, largest, block)`, least first.
    /// An entry whose count has since changed is stale and skipped.
    next_to_land: BinaryHeap<Reverse<(u64, Reverse<u64>, u32)>>,
    /// `(ordered, budget left)` after each build order the last plan tried,
    /// for the reference comparison.
    #[cfg(test)]
    attempts: Vec<(bool, usize)>,
}

impl CopyOrderScratch {
    /// The block each hop of the last planned order moved, in order. A block
    /// with texels took exactly one copy per hop.
    pub(super) fn hop_blocks(&self) -> impl Iterator<Item = u32> + '_ {
        self.hops.iter().map(|hop| hop.block)
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> Vec<usize> {
        let mut capacities = vec![
            self.at.capacity(),
            self.occupants.capacity(),
            self.used.capacity(),
            self.open.capacity(),
            self.by_target.capacity(),
            self.todo.capacity(),
            self.landing.capacity(),
            self.ranked.capacity(),
            self.clearing.capacity(),
            self.fullest.capacity(),
            self.hops.capacity(),
            self.homes.capacity(),
            self.occupant_at.capacity(),
            self.found.capacity(),
            self.waiting.capacity(),
            self.in_the_way.capacity(),
            self.next_to_land.capacity(),
        ];
        capacities.extend(self.grid.capacities());
        capacities
    }
}

/// The order target layers build in. Tallest first clears the blocks hardest
/// to park; a pool that still jams, usually on a wide short block near the end,
/// nearly always clears the other way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildOrder {
    TallestFirst,
    ShortestFirst,
}

/// Least-full layers tried for clearing after each target layer: past the
/// first few, a layer that cannot clear only costs the frame.
const LAYERS_TRIED_FOR_CLEARING: usize = 4;

/// Free-space search an order may spend per block, in candidate rows squared,
/// before it gives up: the level holds until the chain that plans it lands
/// (on the planning worker; in the drain for the in-drain planner), and a
/// pool that jams retries every target layer on every open layer. It is
/// checked between steps, never inside one: before each layer a build over
/// blocks tries, and before each layer a clear tries. So an order overruns
/// it by at most one step, one landing or one layer's parking. Once it is
/// spent, no step that searches free space starts: a build over blocks
/// refuses and a clear does nothing. Only a build with nothing in its way,
/// which searches nothing, still lands. Measured on the hallway's block mix,
/// a tighter budget starts losing orders that exist.
const WORK_PER_BLOCK: usize = 8192;

/// Append to `copies` an order that takes every block to its target rect and
/// leaves `scratch.homes` naming each target layer's pool layer, or leave
/// `copies` as it was and report that none was found.
pub(super) fn plan_copy_order(
    input: CopyOrderInput<'_>,
    scratch: &mut CopyOrderScratch,
    copies: &mut Vec<PoolCopy>,
) -> Result<CopyOrderStats, NoCopyOrder> {
    #[cfg(test)]
    let planner = checked::planner();
    #[cfg(test)]
    if planner == checked::Planner::Reference {
        return checked::plan_into(input, scratch, copies);
    }
    let start = copies.len();
    #[cfg(test)]
    scratch.attempts.clear();
    #[cfg(test)]
    let started = std::time::Instant::now();
    let mut found = Err(NoCopyOrder);
    for build_order in [BuildOrder::TallestFirst, BuildOrder::ShortestFirst] {
        let mut order = Order {
            input,
            s: &mut *scratch,
            copies: &mut *copies,
            built_over: 0,
            moved: 0,
            parked: 0,
            work_left: WORK_PER_BLOCK * input.moves.len(),
            cancelled: false,
        };
        let ordered = order.begin(build_order) && order.run();
        #[cfg(test)]
        order.s.attempts.push((ordered, order.work_left));
        if ordered {
            found = Ok(order.stats());
            break;
        }
        let cancelled = order.cancelled;
        copies.truncate(start);
        if cancelled {
            // A dropped request's order is discarded: no second build order.
            return Err(NoCopyOrder);
        }
    }
    #[cfg(test)]
    if planner == checked::Planner::Checked {
        let micros = started.elapsed().as_micros() as u64;
        checked::compare(input, scratch, &copies[start..], found, micros);
    }
    found
}

struct Order<'a> {
    input: CopyOrderInput<'a>,
    s: &'a mut CopyOrderScratch,
    copies: &'a mut Vec<PoolCopy>,
    built_over: u32,
    /// Blocks with texels off their source, and park hops, kept at each hop
    /// and undo: the order's figures need no walk after its last check.
    moved: u32,
    parked: u32,
    work_left: usize,
    /// The cancel flag was seen set: every later check stops too.
    cancelled: bool,
}

impl Order<'_> {
    /// Whether the request this order plans for was dropped. Checked at each
    /// block measured, index layer emptied, block entered and target layer
    /// queued as the order begins, each layer ranked and occupant it weighs,
    /// each landing turn and block queued, each layer a park probes and
    /// candidate row it searches, each layer cleared, each hop undone, each
    /// block moved off the spare, and once more as the order ends; so a
    /// dropped order stops within a slice of work that does not grow with the
    /// pool, and a flag raised before the order ends finds none. A stopped
    /// order undoes nothing: it is discarded, and the next begins from the
    /// input.
    fn stop(&mut self) -> bool {
        let Some(cancel) = self.input.cancel else {
            return false;
        };
        #[cfg(test)]
        super::worker_chain::cancel_interval::check(cancel);
        self.cancelled |= cancel.load(Ordering::Acquire);
        self.cancelled
    }

    /// Set the layout up from the input. False when the request was dropped
    /// part-way: the blocks are measured one at a time, the index and the
    /// per-layer state empty a layer at a time, and the blocks enter one at a
    /// time, a check before each. Nothing before the first check walks the
    /// input or the layers.
    fn begin(&mut self, build_order: BuildOrder) -> bool {
        let CopyOrderInput {
            moves,
            layers,
            edge,
            ..
        } = self.input;
        let targets = layers as usize;
        let s = &mut *self.s;
        s.at.clear();
        s.waiting.clear();
        s.in_the_way.clear();
        s.occupant_at.clear();
        s.used.clear();
        s.open.clear();
        s.homes.clear();
        s.hops.clear();
        s.todo.clear();
        s.next_to_land.clear();
        s.landing_on = None;
        s.grid.start_reset(edge);
        for m in moves {
            if self.stop() {
                return false;
            }
            let s = &mut *self.s;
            s.grid.measure(m);
            s.at.push(m.src);
            s.waiting.push(false);
            s.in_the_way.push(0);
            s.occupant_at.push(u32::MAX);
        }
        self.s.grid.size(edge);
        for layer in 0..=layers {
            if self.stop() {
                return false;
            }
            let s = &mut *self.s;
            match s.occupants.get_mut(layer as usize) {
                Some(occupants) => occupants.clear(),
                None => s.occupants.push(Vec::new()),
            }
            s.used.push(0);
            s.open.push(true);
            s.grid.clear_cells(layer);
            if self.stop() {
                return false;
            }
            self.s.grid.clear_rows(layer);
        }
        for target in 0..targets {
            if self.stop() {
                return false;
            }
            let s = &mut *self.s;
            match s.by_target.get_mut(target) {
                Some(blocks) => blocks.clear(),
                None => s.by_target.push(Vec::new()),
            }
            s.homes.push(u32::MAX);
            s.grid.clear_targets(target as u32);
        }
        for (block, m) in moves.iter().enumerate() {
            if self.stop() {
                return false;
            }
            let s = &mut *self.s;
            if let Some(src) = m.src {
                let occupants = &mut s.occupants[src.layer as usize];
                s.occupant_at[block] = occupants.len() as u32;
                occupants.push(block as u32);
                s.used[src.layer as usize] += texels(m);
                s.grid.enter(src.layer, block as u32, src, m);
            }
            s.by_target[m.dst.layer as usize].push(block as u32);
            s.grid.add_target(block as u32, m);
        }
        debug_assert!(
            self.s.occupants[targets].is_empty(),
            "the spare starts empty: {} blocks sit there",
            self.s.occupants[targets].len()
        );
        for at in 0..layers {
            if self.stop() {
                return false;
            }
            #[cfg(test)]
            count_work(2);
            let target = match build_order {
                BuildOrder::TallestFirst => at,
                BuildOrder::ShortestFirst => layers - 1 - at,
            };
            if !self.s.by_target[target as usize].is_empty() {
                self.s.todo.push(target);
            }
        }
        true
    }

    fn run(&mut self) -> bool {
        while !self.s.todo.is_empty() {
            if self.stop() {
                return false;
            }
            let Some(next) = (0..self.s.todo.len()).find(|&at| self.build(self.s.todo[at])) else {
                return false;
            };
            self.s.todo.remove(next);
            self.clear_a_layer();
        }
        self.vacate_the_spare()
    }

    /// The figures kept as the order ran. Constant work.
    fn stats(&self) -> CopyOrderStats {
        CopyOrderStats {
            moved_blocks: self.moved,
            parked: self.parked,
            built_over: self.built_over,
        }
    }
}

fn texels(m: &BlockMove) -> u64 {
    u64::from(m.width) * u64::from(m.height)
}

/// Whether rects of `a`'s and `b`'s extents overlap at these places, in one
/// layer.
fn overlap(at_a: BlockPlacement, a: &BlockMove, at_b: BlockPlacement, b: &BlockMove) -> bool {
    #[cfg(test)]
    count_work(0);
    at_a.x < at_b.x + b.width
        && at_b.x < at_a.x + a.width
        && at_a.y < at_b.y + b.height
        && at_b.y < at_a.y + a.height
}

// This thread's planner work, for the tests that count it: rect-overlap tests
// [0], free-space probes [1], index work [2] (grid cell entries and occupancy
// words read or written; for the reference, each block a free-space row search
// reads), and candidate rows a free-space search tried [3].
#[cfg(test)]
thread_local!(pub(super) static WORK: std::cell::Cell<[u64; 4]> = const { std::cell::Cell::new([0; 4]) });

#[cfg(test)]
fn count_work(kind: usize) {
    count_work_by(kind, 1);
}

#[cfg(test)]
fn count_work_by(kind: usize, by: u64) {
    WORK.with(|work| {
        let mut counts = work.get();
        counts[kind] += by;
        work.set(counts);
    });
}
