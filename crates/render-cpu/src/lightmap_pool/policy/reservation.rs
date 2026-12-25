// Reserved room: pool rects held for mandatory and visible targets whose pairs are not ready.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)
//
// A reservation is a real allocation in one pool's allocator, so no band pair
// can land on it, but it is not a placement: the block stays a miss with no
// table entry until its whole pair uploads. Room is held per pool: a block can
// hold room in one pool and none in the other, and a pair lands only when
// every half has a place. Work here runs when targets change, or inside a
// repack, never on a drain that only lands pairs.

use postretro_level_format::lightmap_pool::PoolKind;

use super::super::{Slot, packing_order_key};
use super::gated::Gated;
use super::next_generation::{Generation, pool_in};
use super::{JournalOp, LightmapPoolModel};

/// Which demand a repack must seat before it counts as done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RepackScope {
    /// Every mandatory and visible target. Any block not ready takes reserved
    /// room, so a demand arriving over several drains repacks once.
    WholeDemand,
    /// Only the drain's pairs. Other targets keep room as far as it lasts: a
    /// demand past the pool still places what is ready before it grows.
    DrainPairs,
}

/// One pool's reserved rects, and whether its demand has spent its compaction.
#[derive(Debug)]
pub(super) struct DemandRoom {
    /// Reserved rect by item.
    held: Gated<Option<Slot>>,
    /// Reserved texels per allocator layer, for band headroom.
    held_texels: Vec<u64>,
    /// A compaction ran for the demand as it stands and left a target without
    /// room, or found no layout. A demand here is past the pool, or jammed:
    /// compacting again cannot help, and costs a frame each drain. It stays
    /// spent until the targets change into a set that packs from scratch, or
    /// the pool grows. Either way what follows is a new demand, which may
    /// compact and grow again.
    pub(super) compaction_spent: bool,
}

impl DemandRoom {
    pub(super) fn new(items: usize) -> Self {
        Self {
            held: Gated::new(items, None),
            held_texels: Vec::new(),
            compaction_spent: false,
        }
    }

    /// The planning worker's copy, for its scratch pool.
    pub(super) fn worker_copy(&self) -> Self {
        Self {
            held: self.held.clone(),
            held_texels: self.held_texels.clone(),
            compaction_spent: self.compaction_spent,
        }
    }

    /// No room held, in constant work; the per-layer totals as they stood.
    /// The compaction gate stands.
    pub(super) fn reset(&mut self, in_place: bool) -> Vec<u64> {
        self.held.reset(in_place);
        std::mem::take(&mut self.held_texels)
    }

    pub(super) fn undo_reset(&mut self, held_texels: Vec<u64>) {
        self.held.undo_reset();
        self.held_texels = held_texels;
    }

    pub(super) fn settle(&mut self) {
        self.held.settle();
    }

    pub(super) fn slot(&self, item: u32) -> Option<Slot> {
        self.held.get(item as usize)
    }

    pub(super) fn held_texels_in(&self, layer: usize) -> u64 {
        self.held_texels.get(layer).copied().unwrap_or(0)
    }

    pub(super) fn hold(&mut self, item: u32, slot: Slot) {
        debug_assert!(self.slot(item).is_none(), "item {item} held twice");
        self.held.set(item as usize, Some(slot));
        let layer = slot.layer as usize;
        if layer >= self.held_texels.len() {
            self.held_texels.resize(layer + 1, 0);
        }
        self.held_texels[layer] += u64::from(slot.width) * u64::from(slot.height);
    }

    pub(super) fn take(&mut self, item: u32) -> Option<Slot> {
        let slot = self.slot(item)?;
        self.held.set(item as usize, None);
        self.held_texels[slot.layer as usize] -= u64::from(slot.width) * u64::from(slot.height);
        Some(slot)
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 2] {
        [self.held.capacity(), self.held_texels.capacity()]
    }
}

impl LightmapPoolModel {
    /// Hold `slot`, already allocated in `kind`'s live pool, for `item`.
    pub(super) fn reserve(&mut self, kind: PoolKind, item: u32, slot: Slot) {
        self.reserve_in(Generation::Live, kind, item, slot);
    }

    /// Turn `item`'s reserved room into its placement, in every generation,
    /// leaving the allocators alone. False when it holds none.
    pub(super) fn land(&mut self, kind: PoolKind, item: u32) -> bool {
        if self.pools[kind].room.slot(item).is_none() {
            return false;
        }
        self.touch(kind.block_of(item));
        for generation in self.generations(kind) {
            let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
            let slot = pool
                .take_room(item)
                .expect("every generation holds the same room");
            pool.attach(item, slot);
            self.journal.push(JournalOp::Land {
                generation,
                kind,
                item,
                slot,
            });
        }
        true
    }

    /// Give back the room every half of `block` holds.
    pub(super) fn return_room(&mut self, block: u32) {
        for (kind, item) in self.halves(block) {
            self.return_item_room(kind, item);
        }
    }

    /// Give `item`'s reserved room back to its pool, if it holds any, in every
    /// generation.
    pub(super) fn return_item_room(&mut self, kind: PoolKind, item: u32) {
        if self.pools[kind].room.slot(item).is_none() {
            return;
        }
        self.touch(kind.block_of(item));
        for generation in self.generations(kind) {
            let cancel = self.plan_state.cancel.as_deref();
            let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
            let slot = pool
                .take_room(item)
                .expect("every generation holds the same room");
            pool.free_slot(slot, cancel);
            self.journal.push(JournalOp::ReturnRoom {
                generation,
                kind,
                item,
                slot,
            });
        }
    }

    /// Give back every item's reserved room in `kind`'s pool. False when a
    /// dropped request's worker stopped part-way, the room part-returned:
    /// that scratch model is never landed.
    pub(super) fn return_all_room(&mut self, kind: PoolKind) -> bool {
        for index in 0..self.pools[kind].items().len() {
            if self.cancelled_before_step() {
                return false;
            }
            let item = self.pools[kind].items()[index];
            self.return_item_room(kind, item);
        }
        true
    }

    /// Reserve what room `kind`'s pool has free, moving nothing and evicting
    /// nothing, for each mandatory and visible target with none, tallest first
    /// so a demand arriving shortest first does not shelve itself out of the
    /// pool. A target it cannot seat waits for its pair: only a ready pair
    /// evicts, repacks or grows. Walks every item: it runs after a growth,
    /// and as the reference the changed drain's bounded pass
    /// ([`hold_room_for_changed`](Self::hold_room_for_changed)) is held to.
    ///
    /// On the worker, after a growth, a dropped request stops at its next
    /// check, an item at a time through the filter, the sort and the
    /// reservations. What it reserved stays in the scratch model, which is
    /// never landed.
    pub(super) fn hold_room_for_demand(&mut self, kind: PoolKind) {
        let mut pending = std::mem::take(&mut self.scratch.unseated);
        pending.clear();
        super::demand_pass::count_demand_work(0, self.pools[kind].items().len());
        let mut filtered = true;
        let pool = &self.pools[kind];
        for &item in pool.items() {
            if self.cancelled_before_step() {
                filtered = false;
                break;
            }
            if self.is_never_refused(kind.block_of(item))
                && pool.slot(item).is_none()
                && pool.room.slot(item).is_none()
            {
                pending.push(item);
            }
        }
        if filtered && self.sort_tallest_first_checked(kind, &mut pending) {
            for &item in &pending {
                if self.cancelled_before_step() {
                    break;
                }
                let cancel = self.plan_state.cancel.as_deref();
                let pool = &mut self.pools[kind];
                let (width, height) = pool.alloc_extent(item);
                match pool.allocate_in_layers(width, height, cancel) {
                    Some(slot) => self.reserve(kind, item, slot),
                    // A dropped request's allocation finds no room: stop
                    // here, so no walk steps on past the flag.
                    None if self.cancelled() => break,
                    None => {}
                }
            }
        }
        self.scratch.unseated = pending;
    }

    /// The test reference the room-holding step is held to: every target
    /// without room, the ones no pass has tried before the rest, each group
    /// tallest first, as the step orders its candidates. It keeps the
    /// roomless queues as the step does, so the groups agree.
    #[cfg(test)]
    pub(super) fn hold_room_for_demand_grouped(&mut self, kind: PoolKind) {
        let mut taken = Vec::new();
        let untried = self.pools[kind].roomless.take_candidates(&mut taken);
        super::demand_pass::count_demand_work(0, self.pools[kind].items().len());
        let pool = &self.pools[kind];
        let mut pending: Vec<u32> = pool
            .items()
            .iter()
            .copied()
            .filter(|&item| {
                self.is_never_refused(kind.block_of(item))
                    && pool.slot(item).is_none()
                    && pool.room.slot(item).is_none()
            })
            .collect();
        self.sort_tallest_first(kind, &mut pending);
        let fresh = &taken[..untried];
        let mut grouped: Vec<u32> = pending
            .iter()
            .copied()
            .filter(|i| fresh.contains(i))
            .collect();
        grouped.extend(pending.iter().copied().filter(|i| !fresh.contains(i)));
        for &item in &grouped {
            let pool = &mut self.pools[kind];
            let (width, height) = pool.alloc_extent(item);
            match pool.allocate_in_layers(width, height, None) {
                Some(slot) => self.reserve(kind, item, slot),
                None if taken.contains(&item) => self.pools[kind].roomless.mark_tried(item),
                None => {}
            }
        }
    }

    /// Mandatory and visible targets' items in `kind`'s pool, neither placed
    /// nor among this drain's pairs: a repack seats them in reserved room.
    /// False, `waiting` part-filled, when a dropped request's worker stopped
    /// part-way.
    pub(super) fn collect_waiting(&self, kind: PoolKind, waiting: &mut Vec<u32>) -> bool {
        waiting.clear();
        let pool = &self.pools[kind];
        for &item in pool.items() {
            if self.cancelled_before_step() {
                return false;
            }
            let block = kind.block_of(item);
            if self.is_never_refused(block) && pool.slot(item).is_none() && !self.is_pair(block) {
                waiting.push(item);
            }
        }
        true
    }

    pub(super) fn sort_tallest_first(&self, kind: PoolKind, items: &mut [u32]) {
        let pool = &self.pools[kind];
        items.sort_unstable_by_key(|&item| packing_order_key(item, pool.alloc_extent(item)));
    }

    /// [`sort_tallest_first`](Self::sort_tallest_first) through
    /// [`sort_checked`](Self::sort_checked): the same order, a cancel check
    /// before each item placed on a worker. False when the request was
    /// dropped part-way.
    pub(super) fn sort_tallest_first_checked(&self, kind: PoolKind, items: &mut Vec<u32>) -> bool {
        let pool = &self.pools[kind];
        self.sort_checked(items, |item| {
            packing_order_key(item, pool.alloc_extent(item))
        })
    }

    pub(super) fn spend_compaction(&mut self, kind: PoolKind) {
        self.set_compaction_spent(kind, true);
    }

    /// A spent demand ends once the targets, changed, pack from scratch: that
    /// set is owed its repack.
    pub(super) fn reopen_compaction(&mut self, kind: PoolKind) {
        if self.pools[kind].room.compaction_spent
            && self.targeted_demand_layers(kind) <= self.pools[kind].layers
        {
            self.set_compaction_spent(kind, false);
        }
    }

    pub(super) fn set_compaction_spent(&mut self, kind: PoolKind, spent: bool) {
        let previous = self.pools[kind].room.compaction_spent;
        if previous != spent {
            self.pools[kind].room.compaction_spent = spent;
            self.journal
                .push(JournalOp::CompactionGate { kind, previous });
        }
    }
}
