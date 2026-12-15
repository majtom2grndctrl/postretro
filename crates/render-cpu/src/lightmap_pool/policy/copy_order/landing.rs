// Copy order: building one target layer on a pool layer, the selection step.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// A landing keeps each waiting block's texels in the way and updates only the
// blocks whose target rect a hop's rect meets, found through the grid. Each
// turn takes the least from a heap, so a landing never re-scores every
// waiting block against every block in the layer.

use std::cmp::Reverse;

use super::super::super::BlockPlacement;
use super::{Order, overlap, texels};

impl Order<'_> {
    /// Build `target` on the open layer with the fewest texels in its way,
    /// the one holding most of it in place among equals. A layer with nothing
    /// in the way parks nothing, so it searches no free space and cannot fail:
    /// it builds even on a spent budget. A layer with blocks in the way needs
    /// budget left to start, so a spent budget refuses it and every layer
    /// ranked after it.
    pub(super) fn build(&mut self, target: u32) -> bool {
        self.rank_homes(target);
        for at in 0..self.s.ranked.len() {
            let (in_the_way, _, layer) = self.s.ranked[at];
            if self.stop() || (self.work_left == 0 && in_the_way > 0) {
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
        'layers: for layer in 0..=self.input.layers {
            if !self.s.open[layer as usize] {
                continue;
            }
            if self.stop() {
                break;
            }
            let (mut in_the_way, mut kept) = (0, 0);
            for at in 0..self.s.occupants[layer as usize].len() {
                if self.stop() {
                    break 'layers;
                }
                let other = self.s.occupants[layer as usize][at];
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

    /// `block` belongs to `target`, or lies, where it sits now, on the target
    /// rect of a block that does.
    fn lies_on_target(&mut self, block: u32, target: u32) -> bool {
        let moves = self.input.moves;
        let b = &moves[block as usize];
        if b.dst.layer == target {
            return true;
        }
        let place = self.s.at[block as usize].expect("a block on a layer has a place");
        let mut found = std::mem::take(&mut self.s.found);
        self.s.grid.targets_near(target, place, b, &mut found);
        let lies = found.iter().any(|&other| {
            let o = &moves[other as usize];
            other != block && overlap(place, b, o.dst, o)
        });
        self.s.found = found;
        lies
    }

    /// Land every block of `target` on `layer`: at each turn the one with the
    /// fewest texels in its way, the largest among equals, parking what is.
    fn land_on(&mut self, target: u32, layer: u32) -> bool {
        let mut landing = std::mem::take(&mut self.s.landing);
        landing.clear();
        landing.extend(
            self.s.by_target[target as usize]
                .iter()
                .copied()
                .filter(|&block| !self.is_landed(block, target, layer)),
        );
        self.s.next_to_land.clear();
        for &block in &landing {
            if self.stop() {
                break;
            }
            let in_the_way = self.texels_in_the_way(block, layer);
            self.s.in_the_way[block as usize] = in_the_way;
            self.s.waiting[block as usize] = true;
            self.queue_to_land(block);
        }
        self.s.landing_on = Some((target, layer));
        let mut landed = true;
        for _ in 0..landing.len() {
            if self.stop() {
                landed = false;
                break;
            }
            let block = self.take_next_to_land();
            self.s.waiting[block as usize] = false;
            if !self.clear_for(block, layer) {
                landed = false;
                break;
            }
            let dst = self.input.moves[block as usize].dst;
            self.hop(block, BlockPlacement { layer, ..dst }, false);
        }
        self.s.landing_on = None;
        for &block in &landing {
            self.s.waiting[block as usize] = false;
        }
        self.s.next_to_land.clear();
        self.s.landing = landing;
        landed
    }

    fn queue_to_land(&mut self, block: u32) {
        let key = (
            self.s.in_the_way[block as usize],
            Reverse(texels(&self.input.moves[block as usize])),
            block,
        );
        self.s.next_to_land.push(Reverse(key));
    }

    /// The waiting block with the fewest texels in its way, the largest among
    /// equals, then the lowest index: the order the whole-list scan picked.
    fn take_next_to_land(&mut self) -> u32 {
        loop {
            let Reverse((in_the_way, _, block)) = self
                .s
                .next_to_land
                .pop()
                .expect("a waiting block is queued");
            let current =
                self.s.waiting[block as usize] && self.s.in_the_way[block as usize] == in_the_way;
            if current {
                return block;
            }
        }
    }

    /// Texels in `layer` on `block`'s target rect: every other block there
    /// that overlaps it, and `block` itself if it sits in `layer`.
    fn texels_in_the_way(&mut self, block: u32, layer: u32) -> u64 {
        let moves = self.input.moves;
        let b = &moves[block as usize];
        let own = self.s.at[block as usize].filter(|at| at.layer == layer);
        let block_texels = own.map_or(0, |_| texels(b));
        let mut found = std::mem::take(&mut self.s.found);
        self.s.grid.occupants_near(layer, b.dst, b, &mut found);
        let others: u64 = found
            .iter()
            .filter(|&&other| other != block)
            .filter(|&&other| {
                let place = self.s.at[other as usize].expect("an occupant has a place");
                overlap(place, &moves[other as usize], b.dst, b)
            })
            .map(|&other| texels(&moves[other as usize]))
            .sum();
        self.s.found = found;
        others + block_texels
    }

    /// While a landing runs, `block` left or entered `at`: if that is the
    /// landing's layer, each waiting block whose target rect `at` meets loses
    /// or gains its texels, and `block`, if waiting, its own.
    pub(super) fn retally_in_the_way(&mut self, block: u32, at: BlockPlacement, entered: bool) {
        let Some((target, layer)) = self.s.landing_on else {
            return;
        };
        if at.layer != layer {
            return;
        }
        let moves = self.input.moves;
        let b = &moves[block as usize];
        let by = texels(b);
        let mut found = std::mem::take(&mut self.s.found);
        self.s.grid.targets_near(target, at, b, &mut found);
        for &other in &found {
            let o = &moves[other as usize];
            if other != block && self.s.waiting[other as usize] && overlap(at, b, o.dst, o) {
                self.retally(other, by, entered);
            }
        }
        self.s.found = found;
        if self.s.waiting[block as usize] {
            self.retally(block, by, entered);
        }
    }

    fn retally(&mut self, block: u32, by: u64, entered: bool) {
        let in_the_way = &mut self.s.in_the_way[block as usize];
        *in_the_way = if entered {
            *in_the_way + by
        } else {
            *in_the_way - by
        };
        self.queue_to_land(block);
    }

    /// Park whatever lies on `block`'s rect in `layer`, and `block` itself if
    /// it sits in `layer` already: a copy cannot stay within one layer.
    fn clear_for(&mut self, block: u32, layer: u32) -> bool {
        let moves = self.input.moves;
        let b = &moves[block as usize];
        let mut clearing = std::mem::take(&mut self.s.clearing);
        clearing.clear();
        if self.s.at[block as usize].is_some_and(|at| at.layer == layer) {
            clearing.push(block);
        }
        let mut found = std::mem::take(&mut self.s.found);
        self.s.grid.occupants_near(layer, b.dst, b, &mut found);
        clearing.extend(found.iter().copied().filter(|&other| {
            let place = self.s.at[other as usize].expect("an occupant has a place");
            other != block && overlap(place, &moves[other as usize], b.dst, b)
        }));
        self.s.found = found;
        let parked = self.park_all(&mut clearing, layer);
        self.s.clearing = clearing;
        parked
    }

    /// A target layer left on the spare's index moves to the pool layer no
    /// target layer claimed, at the same coordinates. False when the request
    /// was dropped part-way, or by the order's last check, after every hop.
    pub(super) fn vacate_the_spare(&mut self) -> bool {
        let spare = self.input.layers;
        let Some(target) = self.s.homes.iter().position(|&home| home == spare) else {
            return !self.stop();
        };
        let free = (0..spare)
            .find(|&layer| self.s.open[layer as usize])
            .expect("a target layer on the spare leaves a pool layer unclaimed");
        for at in 0..self.s.by_target[target].len() {
            if self.stop() {
                return false;
            }
            let block = self.s.by_target[target][at];
            let dst = self.input.moves[block as usize].dst;
            self.hop(block, BlockPlacement { layer: free, ..dst }, false);
        }
        self.s.homes[target] = free;
        !self.stop()
    }
}
