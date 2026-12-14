// Undo journal for one drain's model mutations: install rollback and drain abort.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind, mask_item};

use super::plan::{EvictionReason, NotAPlannedUpload};
use super::{LightmapPoolModel, Slot, Target, placement_of};

/// A block's places, one per pool half: its lightmap item, then each plane.
/// Absent planes stay empty.
pub(super) const HALVES: usize = 3;

/// The pool and item of half `half` of `block`.
pub(super) fn half_at(block: u32, half: usize) -> (PoolKind, u32) {
    match half {
        0 => (PoolKind::Lightmap, block),
        plane => (PoolKind::Mask, mask_item(block, plane - 1)),
    }
}

/// The halves of a block that sit in `kind`.
pub(super) fn halves_of(kind: PoolKind) -> std::ops::Range<usize> {
    match kind {
        PoolKind::Lightmap => 0..1,
        PoolKind::Mask => 1..HALVES,
    }
}

/// The exact inverse of each mutation, replayed newest-first.
#[derive(Debug, Clone, Copy)]
pub(super) enum JournalOp {
    Target {
        block: u32,
        previous: Option<Target>,
    },
    Place {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    Free {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    Grow {
        kind: PoolKind,
        previous_layers: u32,
    },
    Reserve {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    ReturnRoom {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    Land {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    CompactionGate {
        kind: PoolKind,
        previous: bool,
    },
    /// A compaction's hop moved `item`'s placement; its allocator changes
    /// only when the finished layout installs.
    Repoint {
        kind: PoolKind,
        item: u32,
        previous: Slot,
    },
    /// A compaction of `kind`'s pool was parked to apply.
    Park {
        kind: PoolKind,
    },
    /// A slice advanced `kind`'s parked compaction from `previous` copies
    /// applied, `None` before its first slice.
    Slice {
        kind: PoolKind,
        previous: Option<u32>,
    },
    /// `kind`'s parked compaction swapped its finished allocator in.
    InstallLayout {
        kind: PoolKind,
    },
    /// `item` held room the installed allocator already holds; undo leaves
    /// that allocator to the install's own undo.
    HoldSeat {
        kind: PoolKind,
        item: u32,
    },
    /// `item`'s room left with the allocator an install replaced, which
    /// keeps it, so undo only holds it again.
    DropRoom {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    /// The drain's repack copies became a spread.
    BeginSpread,
    /// A slice advanced the spread from `previous` copies applied.
    SpreadSlice {
        previous: usize,
    },
    /// A from-empty reset ended the spread before its last slice.
    AbandonSpread,
    /// A from-empty reset swapped in emptied pools, a request still reading
    /// the ones it replaced.
    SwapPools,
    /// The drain asked the planning worker for a chain.
    RequestPlan,
    /// The drain applied the worker's chain.
    LandPlan,
}

/// A block's state when the drain first touched it, so the plan's outputs
/// are diffs against the drain's start whatever happened in between.
#[derive(Debug, Clone, Copy)]
pub(super) struct Touched {
    pub block: u32,
    /// Where each half sat.
    pub start: [Option<Slot>; HALVES],
    /// The reason of its latest eviction this drain, if any.
    pub reason: Option<EvictionReason>,
    /// Whether each half held reserved room, as the controller last heard.
    pub held_at_start: [bool; HALVES],
    /// Freed by a residency reset. Its `start` stays, so the table write
    /// that turns its entry non-resident still diffs; but the new controller
    /// never saw it resident, so it is never reported evicted, and any slot
    /// it holds now came from an upload, never a repack move.
    pub forgotten: bool,
}

impl LightmapPoolModel {
    /// Roll back one install after the GPU layer failed it. Both halves are
    /// freed and its entry stays non-resident; the drain's repack moves and
    /// growth stand, so every other entry keeps addressing its own block in
    /// the active pools. A retiring generation stays retiring until
    /// `release_retirement`.
    pub fn fail_install(&mut self, block: u32) -> Result<(), NotAPlannedUpload> {
        let at = self
            .plan
            .uploads
            .iter()
            .position(|upload| upload.block == block)
            .ok_or(NotAPlannedUpload)?;
        self.plan.uploads.remove(at);
        self.plan.installed.retain(|&installed| installed != block);
        self.release(block, EvictionReason::Pressure);
        self.plan.failed.push(block);
        self.rebuild_table_writes();
        self.plan.report = self.report(self.plan.repacked(), self.plan.grew());
        Ok(())
    }

    /// Undo the whole drain, for a failure before anything was submitted
    /// (for example growth could not allocate). Both pools return to their
    /// state before `plan_drain`, targets, reserved room and the compaction
    /// gates included, as does a spreading repack's progress, so the next
    /// drain applies the slice this one failed; and the plan is cleared.
    pub fn abort_drain(&mut self) {
        self.rollback_to(0);
        self.truncate_reopen_log();
        // Nothing this drain deferred stands.
        self.drain += 1;
        self.plan.clear();
        self.plan.report = self.report(PerPool::default(), PerPool::default());
    }

    fn half_slots(&self, block: u32) -> [Option<Slot>; HALVES] {
        std::array::from_fn(|half| {
            let (kind, item) = half_at(block, half);
            self.pools[kind].slot(item)
        })
    }

    /// Whether each half of `block` holds reserved room.
    pub(super) fn held_halves(&self, block: u32) -> [bool; HALVES] {
        std::array::from_fn(|half| {
            let (kind, item) = half_at(block, half);
            self.pools[kind].room.slot(item).is_some()
        })
    }

    pub(super) fn touch(&mut self, block: u32) {
        let b = block as usize;
        if self.touch_stamp[b] == self.drain {
            return;
        }
        self.touch_stamp[b] = self.drain;
        self.touch_index[b] = self.touched.len() as u32;
        self.touched.push(Touched {
            block,
            start: self.half_slots(block),
            reason: None,
            held_at_start: self.held_halves(block),
            forgotten: false,
        });
    }

    pub(super) fn set_target(&mut self, block: u32, target: Option<Target>) {
        let previous = self.targets[block as usize];
        if previous == target {
            return;
        }
        self.journal.push(JournalOp::Target { block, previous });
        self.account_demand(block, previous, target, true);
        self.targets[block as usize] = target;
        self.mirror_band_lead(block, previous, target);
        let never_refused = |t: Option<Target>| t.is_some_and(|t| !t.is_band());
        if never_refused(previous) != never_refused(target) {
            self.scratch.demand_changed = true;
            self.set_wanted(block, never_refused(target));
            self.log_demand_flip(block);
        }
        if !never_refused(target) {
            self.return_room(block);
        }
        if target.is_none() && self.is_resident(block) {
            // Its room may seat a target that found none.
            self.scratch.demand_changed = true;
            self.release(block, EvictionReason::Untargeted);
        }
    }

    /// Keep the victim heap's lead for `block` as its target goes `from` `to`.
    fn mirror_band_lead(&mut self, block: u32, from: Option<Target>, to: Option<Target>) {
        let lead = |t: Option<Target>| t.filter(|t| t.is_band()).map(|t| t.lead);
        if lead(from) != lead(to) {
            self.pools.lightmap.set_band_lead(block, lead(to));
        }
    }

    /// Record `slot` (already allocated in `kind`'s pool) as `item`'s placement.
    pub(super) fn place(&mut self, kind: PoolKind, item: u32, slot: Slot) {
        self.touch(kind.block_of(item));
        self.pools[kind].attach(item, slot);
        self.journal.push(JournalOp::Place { kind, item, slot });
    }

    /// Free whichever halves of `block` are placed: a block leaves both pools.
    pub(super) fn release(&mut self, block: u32, reason: EvictionReason) {
        for (kind, item) in self.halves(block) {
            if self.pools[kind].slot(item).is_some() {
                self.release_item(kind, item, reason);
            }
        }
    }

    /// Free one half. Only a repack does this on its own, and it either seats
    /// the half again or drops the whole block.
    pub(super) fn release_item(&mut self, kind: PoolKind, item: u32, reason: EvictionReason) {
        let block = kind.block_of(item);
        self.touch(block);
        self.touched[self.touch_index[block as usize] as usize].reason = Some(reason);
        let slot = self.pools[kind].detach(item);
        self.pools[kind].free_slot(slot);
        self.journal.push(JournalOp::Free { kind, item, slot });
    }

    /// Free every resident block for a new generation's first drain. The
    /// frees are journaled, so an aborted drain restores them, and their
    /// table writes land with the drain. Each is marked forgotten rather
    /// than having its `start` cleared: a cleared start would drop the table
    /// write for a block that stays non-resident. Reserved room goes too, and
    /// counts as never held: the new controller has heard of none, so what
    /// this drain seats again it reports as new.
    pub(super) fn forget_residency(&mut self) {
        if self.pools.is_lent() {
            // A dropped request's worker may still read these pools: the
            // frame thread lets go of them unwritten, emptied ones in their
            // place, and waits on nothing.
            for at in 0..self.pools.lightmap.resident.len() {
                let block = self.pools.lightmap.resident[at];
                self.touch(block);
                let touched = &mut self.touched[self.touch_index[block as usize] as usize];
                touched.reason = Some(EvictionReason::Untargeted);
                touched.forgotten = true;
            }
            let emptied = PerPool {
                lightmap: self.pools.lightmap.emptied(),
                mask: self.pools.mask.emptied(),
            };
            let lent = self.pools.replace(emptied);
            self.plan_state.swapped_out = Some(lent);
            self.journal.push(JournalOp::SwapPools);
        }
        while let Some(&block) = self.pools.lightmap.resident.last() {
            self.release(block, EvictionReason::Untargeted);
            self.touched[self.touch_index[block as usize] as usize].forgotten = true;
        }
        for kind in PoolKind::ALL {
            self.return_all_room(kind);
        }
        for touched in &mut self.touched {
            touched.held_at_start = [false; HALVES];
        }
        self.scratch.demand_changed = true;
    }

    pub(super) fn record_growth(&mut self, kind: PoolKind, previous_layers: u32) {
        self.journal.push(JournalOp::Grow {
            kind,
            previous_layers,
        });
        self.retiring[kind] = true;
        self.pools[kind].texture_allocations += 1;
        self.set_compaction_spent(kind, false);
    }

    /// Undo the journal back to `len`. A dropped request's worker stops
    /// part-way: its scratch model is discarded, and nothing reads it again.
    pub(super) fn rollback_to(&mut self, len: usize) {
        while self.journal.len() > len {
            if self.cancelled() {
                return;
            }
            let op = self.journal.pop().expect("journal is longer than len");
            self.undo(op);
        }
        #[cfg(test)]
        {
            self.scratch.victims_built = false;
        }
    }

    fn undo(&mut self, op: JournalOp) {
        match op {
            JournalOp::Target { block, previous } => {
                let current = self.targets[block as usize];
                self.account_demand(block, current, previous, false);
                self.targets[block as usize] = previous;
                self.mirror_band_lead(block, current, previous);
                let never_refused = |t: Option<Target>| t.is_some_and(|t| !t.is_band());
                if never_refused(previous) != never_refused(current) {
                    self.set_wanted(block, never_refused(previous));
                }
            }
            JournalOp::Place { kind, item, slot } => {
                let pool = &mut self.pools[kind];
                let placed = pool.detach(item);
                debug_assert_eq!(placed, slot, "undo frees the slot it placed");
                pool.free_slot(slot);
            }
            JournalOp::Free { kind, item, slot } => {
                let pool = &mut self.pools[kind];
                pool.allocator
                    .restore(slot)
                    .expect("undo replays newest-first, so the freed rect is free");
                pool.attach(item, slot);
            }
            JournalOp::Grow {
                kind,
                previous_layers,
            } => {
                let pool = &mut self.pools[kind];
                pool.layers = previous_layers;
                pool.texture_allocations -= 1;
                self.retiring[kind] = false;
                self.plan.pools[kind].growth = None;
            }
            JournalOp::Reserve { kind, item, slot } => {
                let pool = &mut self.pools[kind];
                pool.take_room(item);
                pool.free_slot(slot);
            }
            JournalOp::ReturnRoom { kind, item, slot } => {
                let pool = &mut self.pools[kind];
                pool.allocator
                    .restore(slot)
                    .expect("undo replays newest-first, so the returned rect is free");
                pool.hold_room(item, slot);
            }
            JournalOp::Land { kind, item, slot } => {
                let pool = &mut self.pools[kind];
                let placed = pool.detach(item);
                debug_assert_eq!(placed, slot, "undo unlands the slot it landed");
                pool.hold_room(item, slot);
            }
            JournalOp::CompactionGate { kind, previous } => {
                self.pools[kind].room.compaction_spent = previous;
            }
            JournalOp::Repoint {
                kind,
                item,
                previous,
            } => {
                self.pools[kind].repoint(item, previous);
            }
            JournalOp::Park { kind } => {
                self.parked[kind].pop();
            }
            JournalOp::Slice { kind, previous } => self.rewind_slice(kind, previous),
            JournalOp::InstallLayout { kind } => self.uninstall_layout(kind),
            JournalOp::HoldSeat { kind, item } => {
                self.pools[kind].take_room(item);
            }
            JournalOp::DropRoom { kind, item, slot } => self.pools[kind].hold_room(item, slot),
            JournalOp::BeginSpread => self.spread = None,
            JournalOp::SpreadSlice { previous } => self.rewind_spread(previous),
            JournalOp::AbandonSpread => self.resume_spread(),
            JournalOp::SwapPools => {
                let lent = self
                    .plan_state
                    .swapped_out
                    .take()
                    .expect("a swap keeps the pools it replaced through its drain");
                self.pools.restore(lent);
            }
            JournalOp::RequestPlan => self.withdraw_request(),
            JournalOp::LandPlan => self.unland_plan(),
        }
    }

    /// Changed entries only, diffed against each touched block's state at
    /// the drain's start, sorted by entry index. A block moved in both pools
    /// is one entry, so one write carries both addresses.
    pub(super) fn rebuild_table_writes(&mut self) {
        self.plan.table_writes.clear();
        for touched in &self.touched {
            let places = |slots: [Option<Slot>; HALVES]| slots.map(|s| s.map(placement_of));
            if places(touched.start) != places(self.half_slots(touched.block)) {
                self.plan.table_writes.push(super::TableWrite {
                    index: touched.block + 1,
                    entry: self.table_entry(touched.block),
                });
            }
        }
        self.plan
            .table_writes
            .sort_unstable_by_key(|write| write.index);
    }
}
