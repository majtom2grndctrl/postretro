// Atomic pairs: a block's halves take their places across both pools together, or not at all.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// Every path here works through the journal: a pair that cannot take every
// half rolls back to where it started, so no rect stays taken and any room it
// held is held again.

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_loader::LightmapRefusal;

use super::drain_steps::LightmapBudgetStep;
use super::next_generation::{Generation, pool_in};
use super::plan::{EvictionReason, PoolGrowth, RepackKind};
use super::{JournalOp, LightmapPoolModel};

impl LightmapPoolModel {
    /// Land each half with reserved room and allocate the rest in their pools'
    /// current layers, as far as they go. `only` leaves the other pool's halves
    /// out. Returns the pools a half found no room in.
    pub(super) fn seat_halves(&mut self, block: u32, only: Option<PoolKind>) -> PerPool<bool> {
        let mut short = PerPool::default();
        for (kind, item) in self.halves(block) {
            if only.is_some_and(|only| only != kind)
                || self.pools[kind].slot(item).is_some()
                || self.land(kind, item)
            {
                continue;
            }
            match self.allocate_seat(kind, item) {
                Some(seat) => self.place_seat(kind, item, seat),
                None => short[kind] = true,
            }
        }
        short
    }

    /// Seat every half, evicting band blocks farthest lead first until they
    /// all fit. Evictions stand only when the pair ends up placed, and then
    /// only for victims that cannot go back whole: a failed attempt restores
    /// every victim and every half, so a pair that then grows, defers or is
    /// refused costs the band nothing. On failure `scratch.short` names the
    /// pools still short with every band block gone.
    pub(super) fn place_without_growth(&mut self, block: u32, only: Option<PoolKind>) -> bool {
        self.place_evicting(block, only, 0)
    }

    /// [`Self::place_without_growth`], evicting no band block nearer than
    /// `nearest`: 1 for a pair with no lead, which is itself of the band.
    fn place_evicting(&mut self, block: u32, only: Option<PoolKind>, nearest: u32) -> bool {
        let checkpoint = self.journal.len();
        loop {
            let short = self.seat_halves(block, only);
            if !short.any() {
                self.reinstate_unneeded_victims(checkpoint);
                return true;
            }
            // A dropped request's allocation finds no room: it stops here,
            // evicting no victim for it. Its scratch model is never landed.
            if self.cancelled() {
                self.scratch.short = short;
                return false;
            }
            #[cfg(test)]
            if nearest > 0 {
                // The heap may hold this pair's own first half, or the pair
                // seated before it; the reference list then reads them too.
                self.scratch.victims_built = false;
            }
            let victim = self
                .next_victim()
                .filter(|&victim| self.target(victim).is_some_and(|t| t.lead >= nearest));
            let Some(victim) = victim else {
                self.scratch.short = short;
                self.rollback_to(checkpoint);
                return false;
            };
            self.release(victim, EvictionReason::Pressure);
        }
    }

    /// After a pair seats, put back each victim evicted before the last one
    /// all of whose rects are still free: farthest-lead-first order can evict
    /// blocks the pair never touched. A victim with any rect taken stays out
    /// whole, of both pools. The last victim is the one that made room. A
    /// reinstated victim returns to the top of the victim stack in lead order,
    /// so the next pair still evicts farthest first.
    fn reinstate_unneeded_victims(&mut self, checkpoint: usize) {
        let mut at = self.journal.len();
        let mut last_victim = true;
        while at > checkpoint {
            at -= 1;
            let JournalOp::Free { kind, item, .. } = self.journal[at] else {
                continue;
            };
            // A victim's frees sit together, one per half and generation.
            let victim = kind.block_of(item);
            let mut first = at;
            while first > checkpoint
                && matches!(self.journal[first - 1],
                    JournalOp::Free { kind, item, .. } if kind.block_of(item) == victim)
            {
                first -= 1;
            }
            if !std::mem::take(&mut last_victim) {
                self.reinstate_whole(victim, first..at + 1);
            }
            at = first;
        }
    }

    /// Put `victim` back, when every rect its frees at `run` gave up is free.
    /// A dropped request's checks stop the allocator's lookups: the victim
    /// reads as not free and stays out, in a scratch model never landed.
    fn reinstate_whole(&mut self, victim: u32, run: std::ops::Range<usize>) {
        let cancel = self.plan_state.cancel.as_deref();
        let rects_free = self.journal[run.clone()].iter().all(|op| match *op {
            JournalOp::Free {
                generation: Generation::Live,
                kind,
                slot,
                ..
            } => self.pools[kind].allocator.can_restore_checked(slot, cancel),
            JournalOp::Free { kind, slot, .. } => self
                .resize
                .next_of(kind)
                .is_some_and(|next| next.allocator.can_restore_checked(slot, cancel)),
            _ => false,
        });
        if !rects_free {
            return;
        }
        for at in run {
            let JournalOp::Free {
                generation,
                kind,
                item,
                slot,
            } = self.journal[at]
            else {
                continue;
            };
            // A rect free on its own can still lose to the victim's other
            // plane on a shared shelf; the victim then stays out whole.
            let cancel = self.plan_state.cancel.as_deref();
            if pool_in(&mut self.pools, &mut self.resize, generation, kind)
                .allocator
                .restore_checked(slot, cancel)
                .is_err()
            {
                if !self.cancelled() {
                    self.release(victim, EvictionReason::Pressure);
                }
                return;
            }
            self.place_in(generation, kind, item, slot);
        }
        #[cfg(test)]
        self.scratch.victims.push(victim);
    }

    /// The resident band block with the farthest lead: the heap's top. Under
    /// test, the sorted list it replaced, rebuilt after every rollback, picks
    /// too, and the two must agree.
    fn next_victim(&mut self) -> Option<u32> {
        let victim = self.pools.lightmap.band.top();
        #[cfg(test)]
        assert_eq!(
            victim,
            self.next_victim_rebuilt(),
            "the heap and the rebuilt list"
        );
        victim
    }

    /// The victim list the heap replaced: every resident walked for band
    /// blocks and sorted, again after every rollback. The reference the heap
    /// is held to.
    #[cfg(test)]
    fn next_victim_rebuilt(&mut self) -> Option<u32> {
        if !self.scratch.victims_built {
            super::victims::count_rebuilt_work(self.pools.lightmap.resident.len());
            let mut victims = std::mem::take(&mut self.scratch.victims);
            victims.clear();
            victims.extend(
                self.pools
                    .lightmap
                    .resident
                    .iter()
                    .copied()
                    .filter(|&block| self.is_band(block)),
            );
            victims
                .sort_unstable_by_key(|&block| (self.target(block).map_or(0, |t| t.lead), block));
            self.scratch.victims = victims;
            self.scratch.victims_built = true;
        }
        while let Some(block) = self.scratch.victims.pop() {
            if self.is_resident(block) && self.is_band(block) {
                return Some(block);
            }
        }
        None
    }

    /// No repack could seat every mandatory and visible block: grow what is
    /// short. One generation per pool per drain, none while that pool's last
    /// one is still retiring, and never past the device's layer limit; a pair
    /// that needs growth then is deferred whole, and neither pool grows for it.
    /// A pool's first half to grow reserves the targeted demand's layers with
    /// the shared margin
    /// ([`growth_reserve_layers`](Self::growth_reserve_layers)), so later
    /// pairs, this drain or while the generation retires, land in layers
    /// already allocated.
    ///
    /// Once a pair is deferred at the device limit in a pool, it failed with
    /// every band victim evicted, so a later pair this drain at least as wide
    /// and as tall as that one, with a half in that pool, cannot fit either: it
    /// skips the victim walk, taking free space it fits as is or being
    /// deferred. Any other pair still walks, so an oversized pair that stays
    /// wanted never starves pairs that fit by evicting band blocks. Each
    /// deferred extent is compared on its own: a pair larger than a
    /// componentwise minimum of two deferred extents may still fit. The skip
    /// lasts one drain. Without it, a level past the device limit repeats a
    /// full walk per such pair on every drain, since its deferred pairs come
    /// back ready.
    pub(super) fn place_with_growth(&mut self, list: &[u32]) {
        let retiring = self.retiring;
        let start_layers = PerPool {
            lightmap: self.pools.lightmap.layers,
            mask: self.pools.mask.layers,
        };
        // Extents deferred at the device limit this drain; none contains
        // another.
        let mut limited = std::mem::take(&mut self.scratch.device_limited);
        limited.lightmap.clear();
        limited.mask.clear();
        // A budgeted pass on the frame thread; a worker's model is lifted.
        self.begin_pass(LightmapBudgetStep::NewPairs);
        for &block in list {
            if self.cancelled() {
                break;
            }
            if self.is_exempt(block) {
                self.take_exempt_unit(LightmapBudgetStep::Waiters);
            } else if self.may_continue(LightmapBudgetStep::NewPairs) {
                self.take_unit(LightmapBudgetStep::NewPairs);
            } else {
                // Not reached: cut, owned back to place in a later drain. It
                // was part of a list that already failed, so it keeps the
                // jam: stamped, the next drain reads the same pairs as a jam
                // rather than asking a chain that fails as this one did.
                self.plan.cut.push(block);
                self.deferred_stamp[block as usize] = self.drain;
                continue;
            }
            if self.past_failed_extent(block, &limited) {
                let checkpoint = self.journal.len();
                if self.seat_halves(block, None).any() {
                    self.rollback_to(checkpoint);
                    self.plan.deferred.push(block);
                }
                continue;
            }
            if self.place_without_growth(block, None) {
                continue;
            }
            let short = self.scratch.short;
            if PoolKind::ALL
                .iter()
                .any(|&kind| short[kind] && retiring[kind])
            {
                self.plan.deferred.push(block);
                continue;
            }
            self.place_past_layers(block, short, start_layers, &mut limited);
        }
        self.scratch.device_limited = limited;
        for kind in PoolKind::ALL {
            let (from_layers, to_layers) = (start_layers[kind], self.pools[kind].layers);
            // A compaction seats every pending half of its pool, so that pool
            // is never short here. Its copies took the spare's index from the
            // layers at plan time, where a downward repack's are scheduled
            // after growth, so a compacted pool that grew would stage through
            // a layer the new generation uses.
            debug_assert!(
                to_layers == from_layers
                    || !matches!(
                        self.plan.pools[kind].repack,
                        Some(RepackKind::Compaction(_))
                    ),
                "the {} pool grew in the drain it compacted",
                kind.name(),
            );
            if to_layers > from_layers {
                self.plan.pools[kind].growth = Some(PoolGrowth {
                    from_layers,
                    to_layers,
                });
            }
        }
    }

    /// Whether a half of `block` is at least as large, in its own pool, as an
    /// extent that pool already failed to place this drain. Each half reads
    /// its own extent: a mask plane need not be its block's size.
    pub(super) fn past_failed_extent(
        &self,
        block: u32,
        limited: &PerPool<Vec<(u32, u32)>>,
    ) -> bool {
        self.halves(block).any(|(kind, item)| {
            let (width, height) = self.pools[kind].alloc_extent(item);
            limited[kind]
                .iter()
                .any(|&(w, h)| w <= width && h <= height)
        })
    }

    /// Seat `block` with each `short` pool past its current layers: the rest
    /// of the pair still evicts for its room, so only a pool with no other way
    /// grows. Nothing grows until every half has a place.
    fn place_past_layers(
        &mut self,
        block: u32,
        short: PerPool<bool>,
        start_layers: PerPool<u32>,
        limited: &mut PerPool<Vec<(u32, u32)>>,
    ) {
        let checkpoint = self.journal.len();
        let mut needed = PerPool::<u32>::default();
        for (kind, item) in self.halves(block) {
            if !short[kind] || self.land(kind, item) {
                continue;
            }
            let cancel = self.plan_state.cancel.as_deref();
            let pool = &mut self.pools[kind];
            let (width, height) = pool.alloc_extent(item);
            let limit = Some(pool.max_layers as usize);
            let Some(slot) = pool.allocator.allocate_within(width, height, limit, cancel) else {
                // A dropped request's allocation finds no room: not the
                // device limit. Its scratch model is never landed.
                if self.cancelled() {
                    return;
                }
                self.rollback_to(checkpoint);
                self.plan.deferred.push(block);
                self.plan.pools[kind].device_limited = true;
                // This extent contains no entry, or it would have skipped.
                limited[kind].retain(|&(w, h)| width > w || height > h);
                limited[kind].push((width, height));
                return;
            };
            self.place(kind, item, slot);
            needed[kind] = needed[kind].max(slot.layer + 1);
        }
        if !self.place_without_growth(block, None) {
            self.rollback_to(checkpoint);
            self.plan.deferred.push(block);
            return;
        }
        for kind in PoolKind::ALL {
            if needed[kind] > self.pools[kind].layers {
                self.grow_to(kind, needed[kind], start_layers[kind]);
            }
        }
    }

    /// The drain's first growth of `kind` reserves for the demand; a later one
    /// lands exactly at need.
    fn grow_to(&mut self, kind: PoolKind, needed: u32, start_layers: u32) {
        self.pools[kind].layers = if self.pools[kind].layers == start_layers {
            self.record_growth(kind, start_layers);
            self.growth_reserve_layers(kind, needed)
        } else {
            needed
        };
        // New layers are room a target without any may take.
        self.pools[kind].roomless.note_freed();
    }

    /// Band pairs take what room is free in any layer, clear of reserved room,
    /// or are refused whole, naming the pools short of room. One with no lead
    /// may also take the place of band blocks that have one.
    pub(super) fn place_band(&mut self) {
        let list = std::mem::take(&mut self.scratch.band_ready);
        if self.scratch.holding {
            // A repack spreads from this drain: band pairs wait with the rest.
            self.plan.deferred.extend_from_slice(&list);
            self.scratch.band_ready = list;
            return;
        }
        // A cut pair seats ahead of every newly admitted pair, band ones
        // among them: while one the clock did not reach waits, the band step
        // takes no first unit.
        let behind_cut = self.cut_pair_unreached();
        for &block in &list {
            // A band waiter places in band order whatever the clock reads;
            // a band pair the clock does not reach is released, to be read
            // again.
            if self.is_exempt(block) {
                self.take_exempt_unit(LightmapBudgetStep::Band);
            } else if !behind_cut && self.may_continue(LightmapBudgetStep::Band) {
                self.take_unit(LightmapBudgetStep::Band);
            } else {
                self.plan.band_cut.push(block);
                continue;
            }
            let short = self.seat_band(block);
            if short.any() {
                self.plan.refused.push(LightmapRefusal { block, short });
            }
        }
        self.scratch.band_ready = list;
    }

    /// Seat a band pair whole, or name the pools short of room for it.
    fn seat_band(&mut self, block: u32) -> PerPool<bool> {
        if self.target(block).is_some_and(|target| target.lead == 0) {
            return match self.place_evicting(block, None, 1) {
                true => PerPool::default(),
                false => self.scratch.short,
            };
        }
        let checkpoint = self.journal.len();
        let mut short = PerPool::default();
        for (kind, item) in self.halves(block) {
            match self.allocate_seat(kind, item) {
                Some(seat) => self.place_seat(kind, item, seat),
                None => short[kind] = true,
            }
        }
        if short.any() {
            self.rollback_to(checkpoint);
        }
        short
    }
}
