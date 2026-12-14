// Downward repack: the first pass, its layout and its copy schedule through the spare layer.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// WebGPU copies within one texture only between distinct subresources, so a
// block cannot move within its own layer directly. This pass never moves a
// block to a higher layer than it sits in, which is what makes its schedule
// this simple; `compaction` is the escalation that may. Each destination
// layer d, in ascending order, is rebuilt in three passes: stage every move
// out of layer d into the spare, copy in every move from a higher layer, then
// copy the staged moves back from the spare. Layers above d are untouched
// until their own turn, so every source is intact when it is read.

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::{BlockPlacement, packing_order_key};
use super::journal::halves_of;
use super::plan::{EvictionReason, PoolCopy};
use super::reservation::RepackScope;
use super::{LightmapPoolModel, placement_of};

// This thread's downward passes [0] and the shelf allocator's work within
// them [1], shelves and spans examined, for the tests that guard it.
#[cfg(test)]
thread_local!(pub(super) static DOWNWARD_WORK: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) });

/// An item a repack must seat.
#[derive(Debug, Clone, Copy)]
pub(super) struct RepackEntry {
    item: u32,
    /// Highest layer + 1 it may land in.
    bound: u32,
    /// It holds no texels here, so it takes reserved room, not a placement.
    room: bool,
}

impl LightmapPoolModel {
    /// The downward pass: repack every resident item of `kind`'s pool plus the
    /// ready never-refused `pending` items without reads, knowing nothing of
    /// the other pool. Mandatory and visible items go first, each resident one
    /// no higher than the layer it sits in (most constrained first, then
    /// tallest); then resident band items, nearest lead first. A band item
    /// that no longer fits drops its block from both pools. Returns false,
    /// with the model untouched, when `scope`'s demand does not fit.
    ///
    /// `pending` items and targets not ready take reserved room: a pair lands
    /// whole, once every pool has a place for it. A whole-demand repack must
    /// seat targets with the rest; a drain-pairs repack seats them after, as
    /// far as room lasts.
    pub(super) fn repack_downward(
        &mut self,
        kind: PoolKind,
        pending: &[u32],
        scope: RepackScope,
    ) -> bool {
        // A dropped request's worker leaves its scratch model as it stands.
        if self.cancelled() {
            return false;
        }
        #[cfg(test)]
        let examined = postretro_level_format::lightmap_pool::work_counters::read();
        let limit = self.pools[kind].layers;
        let checkpoint = self.journal.len();
        let mut keep = std::mem::take(&mut self.scratch.repack_keep);
        let mut band = std::mem::take(&mut self.scratch.repack_band);
        let mut waiting = std::mem::take(&mut self.scratch.repack_waiting);
        let mut residents = std::mem::take(&mut self.scratch.repack_residents);
        // A dropped request's worker stops at its next check, an item at a
        // time through every walk and sort below, and reads as no fit: the
        // rollback stops at its own next check and the scratch model, part
        // changed, is never landed. The frame thread has no cancel; it runs
        // the same walks and sorts in the same order.
        let fits = 'repack: {
            keep.clear();
            band.clear();
            if !self.collect_waiting(kind, &mut waiting) {
                break 'repack false;
            }
            residents.clear();
            for &item in &self.pools[kind].resident {
                if self.cancelled_before_step() {
                    break 'repack false;
                }
                residents.push(item);
            }
            if !self.sort_checked(&mut residents, |item| item) {
                break 'repack false;
            }
            for &item in &residents {
                if self.cancelled_before_step() {
                    break 'repack false;
                }
                let layer = self.pools[kind].slot(item).expect("resident").layer;
                if self.is_band(kind.block_of(item)) {
                    band.push((item, layer + 1));
                } else {
                    keep.push(RepackEntry {
                        item,
                        bound: layer + 1,
                        room: false,
                    });
                }
            }
            let whole_demand: &[u32] = if scope == RepackScope::WholeDemand {
                &waiting
            } else {
                &[]
            };
            for &item in pending.iter().chain(whole_demand) {
                if self.cancelled_before_step() {
                    break 'repack false;
                }
                keep.push(RepackEntry {
                    item,
                    bound: limit,
                    room: true,
                });
            }
            if scope == RepackScope::WholeDemand {
                waiting.clear();
            }
            let keep_key = |entry: RepackEntry| {
                let extent = self.pools[kind].alloc_extent(entry.item);
                (entry.bound, packing_order_key(entry.item, extent))
            };
            let band_key = |(item, _): (u32, u32)| {
                let lead = self.target(kind.block_of(item)).map_or(0, |t| t.lead);
                (lead, item)
            };
            if !self.sort_checked(&mut keep, keep_key)
                || !self.sort_tallest_first_checked(kind, &mut waiting)
                || !self.sort_checked(&mut band, band_key)
                || !self.return_all_room(kind)
            {
                break 'repack false;
            }
            for &item in &residents {
                if self.cancelled() {
                    break 'repack false;
                }
                self.release_item(kind, item, EvictionReason::Pressure);
            }
            keep.iter().all(|entry| {
                // A dropped request's worker stops here, an item at a time.
                if self.cancelled() {
                    return false;
                }
                // The allocator checks the flag before each layer, shelf and
                // span: a dropped request's item finds no room, so no fit,
                // and the rollback stops at its first check.
                let cancel = self.plan_state.cancel.as_deref();
                let pool = &mut self.pools[kind];
                let (width, height) = pool.alloc_extent(entry.item);
                let bound = Some(entry.bound as usize);
                match pool.allocator.allocate_within(width, height, bound, cancel) {
                    Some(slot) if entry.room => {
                        self.reserve(kind, entry.item, slot);
                        true
                    }
                    Some(slot) => {
                        self.place(kind, entry.item, slot);
                        true
                    }
                    None => false,
                }
            })
        };
        if fits {
            for &item in &waiting {
                if self.cancelled() {
                    break;
                }
                let cancel = self.plan_state.cancel.as_deref();
                let pool = &mut self.pools[kind];
                let (width, height) = pool.alloc_extent(item);
                let bound = Some(limit as usize);
                if let Some(slot) = pool.allocator.allocate_within(width, height, bound, cancel) {
                    self.reserve(kind, item, slot);
                }
            }
            for &(item, bound) in &band {
                if self.cancelled() {
                    break;
                }
                let cancel = self.plan_state.cancel.as_deref();
                let pool = &mut self.pools[kind];
                let (width, height) = pool.alloc_extent(item);
                let bound = Some(bound as usize);
                if let Some(slot) = pool.allocator.allocate_within(width, height, bound, cancel) {
                    self.place(kind, item, slot);
                }
            }
            for &(item, _) in &band {
                if self.cancelled() {
                    break;
                }
                self.drop_unseated_band(kind, item);
            }
        } else {
            self.rollback_to(checkpoint);
        }
        self.scratch.repack_keep = keep;
        self.scratch.repack_band = band;
        self.scratch.repack_waiting = waiting;
        self.scratch.repack_residents = residents;
        #[cfg(test)]
        DOWNWARD_WORK.with(|work| {
            let [passes, allocator] = work.get();
            let now = postretro_level_format::lightmap_pool::work_counters::read();
            work.set([passes + 1, allocator + now - examined]);
        });
        fits
    }

    /// A band item a repack left unseated takes its whole block out, of both
    /// pools: a pair never stays half resident.
    pub(super) fn drop_unseated_band(&mut self, kind: PoolKind, item: u32) {
        if self.pools[kind].slot(item).is_none() {
            self.release(kind.block_of(item), EvictionReason::Pressure);
        }
    }

    /// Turn this drain's moves in `kind`'s pool (resident at the start,
    /// resident elsewhere now) into the ordered copy list. On a worker, a
    /// dropped request stops at its next check, a touched block, move or
    /// copy at a time, and gets false, the copy list part-written: that
    /// scratch model is never landed. The frame thread has no cancel and
    /// always gets true.
    pub(super) fn schedule_repack_copies(&mut self, kind: PoolKind) -> bool {
        let mut moves = std::mem::take(&mut self.scratch.moves);
        moves.clear();
        let scheduled = 'schedule: {
            for touched in &self.touched {
                if self.cancelled_before_step() {
                    break 'schedule false;
                }
                // A block the reference reset forgot and a pair re-placed:
                // its upload fills the new slot, and copying its old texels
                // could run upward.
                if touched.forgotten() {
                    continue;
                }
                for half in halves_of(kind) {
                    let (_, item) = super::journal::half_at(touched.block, half);
                    let (Some(start), Some(now)) =
                        (touched.start[half], self.pools[kind].slot(item))
                    else {
                        continue;
                    };
                    let (src, dst) = (placement_of(start), placement_of(now));
                    if src != dst {
                        debug_assert!(dst.layer <= src.layer, "a downward repack moved a block up");
                        moves.push(PoolCopy {
                            src,
                            dst,
                            width: now.width,
                            height: now.height,
                        });
                    }
                }
            }
            // Unique per move: destinations are disjoint rects, so no two
            // share a layer and origin. The worker's merge sort and the
            // frame thread's in-place sort give the one order.
            let key = |m: PoolCopy| (m.dst.layer, m.src.layer, m.dst.y, m.dst.x);
            if !self.sort_checked(&mut moves, key) {
                break 'schedule false;
            }
            // A spread growth's copies run in the live generation, before its
            // layers copy over: they stage through the live spare.
            let plan = &self.plan.pools[kind];
            let spare = match plan.growth.or(plan.growth_request) {
                Some(growth) if self.growth_spread.on => growth.from_layers,
                _ => self.pools[kind].spare_layer(),
            };
            let staged = |at: BlockPlacement| BlockPlacement { layer: spare, ..at };
            // Per destination layer: stage the moves within it, copy in the
            // moves from above, then copy the staged moves back.
            for group in moves.chunk_by(|a, b| a.dst.layer == b.dst.layer) {
                let layer = group[0].dst.layer;
                for pass in 0..3 {
                    for m in group {
                        if self.cancelled_before_step() {
                            break 'schedule false;
                        }
                        let copy = match (pass, m.src.layer == layer) {
                            (0, true) => PoolCopy {
                                dst: staged(m.dst),
                                ..*m
                            },
                            (1, false) => *m,
                            (2, true) => PoolCopy {
                                src: staged(m.dst),
                                ..*m
                            },
                            _ => continue,
                        };
                        self.plan.pools[kind].copies.push(copy);
                    }
                }
            }
            true
        };
        self.scratch.moves = moves;
        scheduled
    }
}
