// Test reference: the copy-order planner before its selection was indexed, kept verbatim in behaviour.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Each turn it re-scores every waiting block by scanning the layer's whole
// occupant list, and each free-space search scans every block in the layer per
// candidate row. Its output is the contract the indexed planner keeps: the same
// copies in order, homes, hops, stats and budget left, and the same failures.
// Tests run it in place of the indexed planner, or beside it to compare
// (`checked`).

use std::cmp::Reverse;

use super::super::super::BlockPlacement;
use super::super::plan::PoolCopy;
use super::{
    BlockMove, BuildOrder, CopyOrderInput, CopyOrderStats, Hop, LAYERS_TRIED_FOR_CLEARING,
    NoCopyOrder, WORK_PER_BLOCK, count_work, overlap, texels,
};

#[derive(Debug, Default)]
pub(super) struct ReferenceScratch {
    at: Vec<Option<BlockPlacement>>,
    occupants: Vec<Vec<u32>>,
    used: Vec<u64>,
    open: Vec<bool>,
    by_target: Vec<Vec<u32>>,
    todo: Vec<u32>,
    landing: Vec<u32>,
    ranked: Vec<(u64, Reverse<u64>, u32)>,
    clearing: Vec<u32>,
    fullest: Vec<(Reverse<u64>, u32)>,
    rows: Vec<u32>,
    spans: Vec<(u32, u32)>,
    pub(super) hops: Vec<Hop>,
    pub(super) homes: Vec<u32>,
    pub(super) attempts: Vec<(bool, usize)>,
}

pub(super) fn plan(
    input: CopyOrderInput<'_>,
    scratch: &mut ReferenceScratch,
    copies: &mut Vec<PoolCopy>,
) -> Result<CopyOrderStats, NoCopyOrder> {
    let start = copies.len();
    scratch.attempts.clear();
    for build_order in [BuildOrder::TallestFirst, BuildOrder::ShortestFirst] {
        let mut order = Order {
            input,
            s: &mut *scratch,
            copies: &mut *copies,
            built_over: 0,
            work_left: WORK_PER_BLOCK * input.moves.len(),
        };
        order.begin(build_order);
        let ordered = order.run();
        let work_left = order.work_left;
        if ordered {
            let stats = order.stats();
            scratch.attempts.push((true, work_left));
            return Ok(stats);
        }
        scratch.attempts.push((false, work_left));
        copies.truncate(start);
    }
    Err(NoCopyOrder)
}

struct Order<'a> {
    input: CopyOrderInput<'a>,
    s: &'a mut ReferenceScratch,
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

    fn build(&mut self, target: u32) -> bool {
        self.rank_homes(target);
        for at in 0..self.s.ranked.len() {
            let (in_the_way, _, layer) = self.s.ranked[at];
            if self.work_left == 0 && in_the_way > 0 {
                return false;
            }
            let mark = self.s.hops.len();
            if self.land_on(target, layer) {
                self.s.open[layer as usize] = false;
                self.s.homes[target as usize] = layer;
                self.built_over += u32::from(in_the_way > 0);
                return true;
            }
            self.undo_to(mark);
        }
        false
    }

    fn rank_homes(&mut self, target: u32) {
        let mut ranked = std::mem::take(&mut self.s.ranked);
        ranked.clear();
        for layer in 0..=self.input.layers {
            if !self.s.open[layer as usize] {
                continue;
            }
            let (mut in_the_way, mut kept) = (0, 0);
            for &other in &self.s.occupants[layer as usize] {
                let texels = texels(&self.input.moves[other as usize]);
                if self.is_landed(other, target, layer) {
                    kept += texels;
                } else if self.lies_on_target(other, target) {
                    in_the_way += texels;
                }
            }
            ranked.push((in_the_way, Reverse(kept), layer));
        }
        ranked.sort_unstable();
        self.s.ranked = ranked;
    }

    fn is_landed(&self, block: u32, target: u32, layer: u32) -> bool {
        let dst = self.input.moves[block as usize].dst;
        dst.layer == target && self.s.at[block as usize] == Some(BlockPlacement { layer, ..dst })
    }

    fn lies_on_target(&self, block: u32, target: u32) -> bool {
        self.s.by_target[target as usize]
            .iter()
            .any(|&other| other == block || self.covers_dst(block, other))
    }

    fn covers_dst(&self, block: u32, other: u32) -> bool {
        let moves = self.input.moves;
        let (b, o) = (&moves[block as usize], &moves[other as usize]);
        let place = self.s.at[block as usize].expect("a block on a layer has a place");
        other != block && overlap(place, b, o.dst, o)
    }

    fn land_on(&mut self, target: u32, layer: u32) -> bool {
        let mut landing = std::mem::take(&mut self.s.landing);
        landing.clear();
        landing.extend(
            self.s.by_target[target as usize]
                .iter()
                .copied()
                .filter(|&block| !self.is_landed(block, target, layer)),
        );
        let mut landed = true;
        while !landing.is_empty() {
            let next = (0..landing.len())
                .min_by_key(|&at| {
                    let block = landing[at];
                    (
                        self.texels_in_the_way(block, layer),
                        Reverse(texels(&self.input.moves[block as usize])),
                        block,
                    )
                })
                .expect("not empty");
            let block = landing.swap_remove(next);
            if !self.clear_for(block, layer) {
                landed = false;
                break;
            }
            let dst = self.input.moves[block as usize].dst;
            self.hop(block, BlockPlacement { layer, ..dst }, false);
        }
        self.s.landing = landing;
        landed
    }

    fn texels_in_the_way(&self, block: u32, layer: u32) -> u64 {
        let own = self.s.at[block as usize].filter(|at| at.layer == layer);
        let block_texels = own.map_or(0, |_| texels(&self.input.moves[block as usize]));
        self.s.occupants[layer as usize]
            .iter()
            .filter(|&&other| self.covers_dst(other, block))
            .map(|&other| texels(&self.input.moves[other as usize]))
            .sum::<u64>()
            + block_texels
    }

    fn clear_for(&mut self, block: u32, layer: u32) -> bool {
        let mut clearing = std::mem::take(&mut self.s.clearing);
        clearing.clear();
        clearing.extend(
            self.s.occupants[layer as usize]
                .iter()
                .copied()
                .filter(|&other| other == block || self.covers_dst(other, block)),
        );
        let parked = self.park_all(&mut clearing, layer);
        self.s.clearing = clearing;
        parked
    }

    fn clear_a_layer(&mut self) {
        if self.s.todo.is_empty() || self.work_left == 0 {
            return;
        }
        let mut ranked = std::mem::take(&mut self.s.ranked);
        ranked.clear();
        ranked.extend(
            (0..=self.input.layers)
                .filter(|&layer| self.s.open[layer as usize])
                .map(|layer| (self.s.used[layer as usize], Reverse(0), layer)),
        );
        if ranked.iter().any(|&(used, _, _)| used == 0) {
            self.s.ranked = ranked;
            return;
        }
        ranked.sort_unstable();
        ranked.truncate(LAYERS_TRIED_FOR_CLEARING);
        for &(_, _, layer) in &ranked {
            if self.work_left == 0 {
                break;
            }
            let mark = self.s.hops.len();
            let mut clearing = std::mem::take(&mut self.s.clearing);
            clearing.clear();
            clearing.extend_from_slice(&self.s.occupants[layer as usize]);
            let cleared = self.park_all(&mut clearing, layer);
            self.s.clearing = clearing;
            if cleared {
                break;
            }
            self.undo_to(mark);
        }
        self.s.ranked = ranked;
    }

    fn park_all(&mut self, blocks: &mut [u32], layer: u32) -> bool {
        let moves = self.input.moves;
        blocks.sort_unstable_by_key(|&block| (Reverse(texels(&moves[block as usize])), block));
        blocks.iter().all(|&block| self.park(block, layer))
    }

    fn park(&mut self, block: u32, from: u32) -> bool {
        let mut fullest = std::mem::take(&mut self.s.fullest);
        fullest.clear();
        fullest.extend(
            (0..=self.input.layers)
                .filter(|&layer| layer != from)
                .map(|layer| (Reverse(self.s.used[layer as usize]), layer)),
        );
        fullest.sort_unstable();
        let spot = fullest
            .iter()
            .find_map(|&(_, layer)| self.free_spot(block, layer));
        self.s.fullest = fullest;
        match spot {
            Some(spot) => {
                self.hop(block, spot, true);
                true
            }
            None => false,
        }
    }

    fn free_spot(&mut self, block: u32, layer: u32) -> Option<BlockPlacement> {
        count_work(1);
        let m = self.input.moves[block as usize];
        let edge = self.input.edge;
        if self.s.used[layer as usize] + texels(&m) > u64::from(edge) * u64::from(edge) {
            return None;
        }
        let mut rows = std::mem::take(&mut self.s.rows);
        rows.clear();
        rows.push(0);
        rows.extend(self.placed(layer).map(|(at, o)| at.y + o.height));
        rows.sort_unstable();
        rows.dedup();
        self.work_left = self.work_left.saturating_sub(rows.len().pow(2));
        let spot = rows
            .iter()
            .take_while(|&&y| y + m.height <= edge)
            .find_map(|&y| {
                count_work(3);
                self.free_x_in_row(&m, layer, y)
                    .map(|x| BlockPlacement { layer, x, y })
            });
        self.s.rows = rows;
        spot
    }

    fn free_x_in_row(&mut self, m: &BlockMove, layer: u32, y: u32) -> Option<u32> {
        let mut spans = std::mem::take(&mut self.s.spans);
        spans.clear();
        spans.extend(
            self.placed(layer)
                .filter(|(at, o)| {
                    count_work(2);
                    at.y < y + m.height && y < at.y + o.height
                })
                .map(|(at, o)| (at.x, at.x + o.width)),
        );
        spans.sort_unstable();
        let mut x = 0;
        for &(start, end) in &spans {
            if x + m.width <= start {
                break;
            }
            x = x.max(end);
        }
        self.s.spans = spans;
        (x + m.width <= self.input.edge).then_some(x)
    }

    fn placed(&self, layer: u32) -> impl Iterator<Item = (BlockPlacement, &BlockMove)> + '_ {
        self.s.occupants[layer as usize].iter().map(|&other| {
            let at = self.s.at[other as usize].expect("an occupant has a place");
            (at, &self.input.moves[other as usize])
        })
    }

    fn vacate_the_spare(&mut self) {
        let spare = self.input.layers;
        let Some(target) = self.s.homes.iter().position(|&home| home == spare) else {
            return;
        };
        let free = (0..spare)
            .find(|&layer| self.s.open[layer as usize])
            .expect("a target layer on the spare leaves a pool layer unclaimed");
        for at in 0..self.s.by_target[target].len() {
            let block = self.s.by_target[target][at];
            let dst = self.input.moves[block as usize].dst;
            self.hop(block, BlockPlacement { layer: free, ..dst }, false);
        }
        self.s.homes[target] = free;
    }

    fn hop(&mut self, block: u32, to: BlockPlacement, parked: bool) {
        let m = self.input.moves[block as usize];
        let from = self.s.at[block as usize];
        if let Some(from) = from {
            debug_assert_ne!(from.layer, to.layer, "a copy within one subresource");
            self.leave(block, from.layer);
        }
        if let (Some(from), true) = (from, m.src.is_some()) {
            self.copies.push(PoolCopy {
                src: from,
                dst: to,
                width: m.width,
                height: m.height,
            });
        }
        self.enter(block, to);
        self.s.hops.push(Hop {
            block,
            from,
            parked,
        });
    }

    fn undo_to(&mut self, mark: usize) {
        while self.s.hops.len() > mark {
            let hop = self.s.hops.pop().expect("above the mark");
            let now = self.s.at[hop.block as usize].expect("a hop left a place");
            self.leave(hop.block, now.layer);
            if self.input.moves[hop.block as usize].src.is_some() {
                self.copies.pop();
            }
            match hop.from {
                Some(from) => self.enter(hop.block, from),
                None => self.s.at[hop.block as usize] = None,
            }
        }
    }

    fn leave(&mut self, block: u32, layer: u32) {
        let occupants = &mut self.s.occupants[layer as usize];
        let was = occupants
            .iter()
            .position(|&other| other == block)
            .expect("a block sits in its layer's occupants");
        occupants.swap_remove(was);
        self.s.used[layer as usize] -= texels(&self.input.moves[block as usize]);
    }

    fn enter(&mut self, block: u32, at: BlockPlacement) {
        self.s.occupants[at.layer as usize].push(block);
        self.s.used[at.layer as usize] += texels(&self.input.moves[block as usize]);
        self.s.at[block as usize] = Some(at);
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
