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
// `parking` finds free space and clears layers, `layout` simulates hops.

mod landing;
mod layout;
mod parking;
#[cfg(test)]
mod tests;

use std::cmp::Reverse;

use super::super::BlockPlacement;
use super::plan::PoolCopy;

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
    /// Candidate `y`s of one free-space search, and the `(start, end)` of what
    /// crosses one of them.
    rows: Vec<u32>,
    spans: Vec<(u32, u32)>,
    hops: Vec<Hop>,
    /// The pool layer each target layer landed on.
    pub homes: Vec<u32>,
}

impl CopyOrderScratch {
    /// The block each hop of the last planned order moved, in order. A block
    /// with texels took exactly one copy per hop.
    pub(super) fn hop_blocks(&self) -> impl Iterator<Item = u32> + '_ {
        self.hops.iter().map(|hop| hop.block)
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 14] {
        [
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
            self.rows.capacity(),
            self.spans.capacity(),
            self.hops.capacity(),
            self.homes.capacity(),
        ]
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
/// before it gives up: planning runs on the frame thread, and a pool that jams
/// retries every target layer on every open layer. It is checked between
/// steps, never inside one: before each layer a build over blocks tries, and
/// before each layer a clear tries. So an order overruns it by at most one
/// step, one landing or one layer's parking. Once it is spent, no step that
/// searches free space starts: a build over blocks refuses and a clear does
/// nothing. Only a build with nothing in its way, which searches nothing,
/// still lands. Measured on the hallway's block mix, a tighter budget starts
/// losing orders that exist.
const WORK_PER_BLOCK: usize = 8192;

/// Append to `copies` an order that takes every block to its target rect and
/// leaves `scratch.homes` naming each target layer's pool layer, or leave
/// `copies` as it was and report that none was found.
pub(super) fn plan_copy_order(
    input: CopyOrderInput<'_>,
    scratch: &mut CopyOrderScratch,
    copies: &mut Vec<PoolCopy>,
) -> Result<CopyOrderStats, NoCopyOrder> {
    let start = copies.len();
    for build_order in [BuildOrder::TallestFirst, BuildOrder::ShortestFirst] {
        let mut order = Order {
            input,
            s: &mut *scratch,
            copies: &mut *copies,
            built_over: 0,
            work_left: WORK_PER_BLOCK * input.moves.len(),
        };
        order.begin(build_order);
        if order.run() {
            return Ok(order.stats());
        }
        copies.truncate(start);
    }
    Err(NoCopyOrder)
}

struct Order<'a> {
    input: CopyOrderInput<'a>,
    s: &'a mut CopyOrderScratch,
    copies: &'a mut Vec<PoolCopy>,
    built_over: u32,
    work_left: usize,
}

impl Order<'_> {
    fn begin(&mut self, build_order: BuildOrder) {
        let CopyOrderInput { moves, layers, .. } = self.input;
        let targets = layers as usize;
        let array_layers = targets + 1;
        let s = &mut *self.s;
        s.at.clear();
        s.at.extend(moves.iter().map(|m| m.src));
        s.occupants.iter_mut().for_each(Vec::clear);
        s.occupants
            .resize_with(array_layers.max(s.occupants.len()), Vec::new);
        s.used.clear();
        s.used.resize(array_layers, 0);
        s.open.clear();
        s.open.resize(array_layers, true);
        s.by_target.iter_mut().for_each(Vec::clear);
        s.by_target
            .resize_with(targets.max(s.by_target.len()), Vec::new);
        s.homes.clear();
        s.homes.resize(targets, u32::MAX);
        s.hops.clear();
        for (block, m) in moves.iter().enumerate() {
            if let Some(src) = m.src {
                s.occupants[src.layer as usize].push(block as u32);
                s.used[src.layer as usize] += texels(m);
            }
            s.by_target[m.dst.layer as usize].push(block as u32);
        }
        s.todo.clear();
        s.todo
            .extend((0..targets as u32).filter(|&target| !s.by_target[target as usize].is_empty()));
        if build_order == BuildOrder::ShortestFirst {
            s.todo.reverse();
        }
    }

    fn run(&mut self) -> bool {
        while !self.s.todo.is_empty() {
            let Some(next) = (0..self.s.todo.len()).find(|&at| self.build(self.s.todo[at])) else {
                return false;
            };
            self.s.todo.remove(next);
            self.clear_a_layer();
        }
        self.vacate_the_spare();
        true
    }

    fn stats(&self) -> CopyOrderStats {
        let moves = self.input.moves;
        let moved = (0..moves.len())
            .filter(|&block| moves[block].src.is_some() && moves[block].src != self.s.at[block]);
        CopyOrderStats {
            moved_blocks: moved.count() as u32,
            parked: self.s.hops.iter().filter(|hop| hop.parked).count() as u32,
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

// This thread's rect-overlap tests [0] and free-space probes [1], for the
// tests that report planner work.
#[cfg(test)]
thread_local!(pub(super) static WORK: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) });

#[cfg(test)]
fn count_work(kind: usize) {
    WORK.with(|work| {
        work.set(std::array::from_fn(|at| {
            work.get()[at] + u64::from(at == kind)
        }))
    });
}
