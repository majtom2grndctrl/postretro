// Copy order: building one target layer on a pool layer, the selection step.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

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

    /// `block`, where it sits now, lies on `other`'s target rect.
    fn covers_dst(&self, block: u32, other: u32) -> bool {
        let moves = self.input.moves;
        let (b, o) = (&moves[block as usize], &moves[other as usize]);
        let place = self.s.at[block as usize].expect("a block on a layer has a place");
        other != block && overlap(place, b, o.dst, o)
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

    /// Park whatever lies on `block`'s rect in `layer`, and `block` itself if
    /// it sits in `layer` already: a copy cannot stay within one layer.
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

    /// A target layer left on the spare's index moves to the pool layer no
    /// target layer claimed, at the same coordinates.
    pub(super) fn vacate_the_spare(&mut self) {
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
}
