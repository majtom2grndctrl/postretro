// Undo journal for one drain's model mutations: install rollback and drain abort.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind, mask_item};

use super::next_generation::{Generation, pool_in};
use super::plan::{EvictionReason, NotAPlannedUpload};
use super::worker_chain::refused_by_cancel;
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

/// The exact inverse of each mutation, replayed newest-first. A change to an
/// item names the pool generation it was made in.
#[derive(Debug, Clone, Copy)]
pub(super) enum JournalOp {
    Target {
        block: u32,
        previous: Option<Target>,
    },
    /// `tried` holds the item's stamp when it waited in the roomless tried
    /// queue, which its undo returns it to.
    Place {
        generation: Generation,
        kind: PoolKind,
        item: u32,
        slot: Slot,
        tried: Option<u64>,
    },
    Free {
        generation: Generation,
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    Grow {
        kind: PoolKind,
        previous_layers: u32,
    },
    /// `tried`, as for `Place`.
    Reserve {
        generation: Generation,
        kind: PoolKind,
        item: u32,
        slot: Slot,
        tried: Option<u64>,
    },
    ReturnRoom {
        generation: Generation,
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
    Land {
        generation: Generation,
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
    /// A from-empty reset emptied the pools and targets, in place or by
    /// swapping the standby in (`ResetState` keeps what it took out); each
    /// pool's demand and device-limit gate stood at these.
    BeginReset {
        demand_texels: PerPool<u64>,
        gate: PerPool<Option<u64>>,
    },
    /// The in-drain planner's chain read its reopen mark.
    EndReopenMark,
    /// The drain asked the planning worker for a chain.
    RequestPlan,
    /// The drain applied the worker's chain.
    LandPlan,
    /// The drain asked for `kind`'s next generation, spread across drains.
    BeginGrowth {
        kind: PoolKind,
    },
    /// A slice copied live layers into `kind`'s growing generation from
    /// `previous` copied.
    GrowthSlice {
        kind: PoolKind,
        previous: u32,
    },
    /// The slice's swap made `kind`'s grown generation live.
    SwapGeneration {
        kind: PoolKind,
        pending: super::growth_spread::PendingGrowth,
        compaction_spent: bool,
    },
    /// The layers a growth planned in `kind` were taken back, and the texture
    /// it counted.
    ShelveLayers {
        kind: PoolKind,
    },
    /// `kind`'s layer limit, `limit` while its growth was given up, was
    /// lifted.
    LiftCap {
        kind: PoolKind,
        cap: super::growth_spread::GrowthCap,
        limit: u32,
    },
    /// `kind`'s growth was sized and not begun.
    SizeGrowth {
        kind: PoolKind,
    },
    /// `kind`'s sized growth was dropped, its demand outside what the size
    /// covers.
    DropSized {
        kind: PoolKind,
        sized: super::sized_growth::SizedGrowth,
    },
    /// `kind`'s sized growth asked for its generation.
    BeginSized {
        kind: PoolKind,
        sized: super::sized_growth::SizedGrowth,
    },
    /// A planned regrow asked for `kind`'s generation.
    BeginRegrow {
        kind: PoolKind,
    },
    /// `kind`'s resize was asked for and is done with.
    CloseAsk {
        kind: PoolKind,
        ask: super::PoolResize,
    },
    /// The drain evicted blocks an offered layout leaves out, `previous`
    /// evicted before it.
    EvictLeftOut {
        previous: usize,
    },
    /// The drain landed a shrink's layout: it began, did not fit, or no
    /// longer stood.
    LandShrink,
    /// The drain dropped a shrink before its swap.
    DropShrink,
    /// Installs joined a shrink's queue, which held `previous` blocks.
    QueueShrinkCopies {
        previous: usize,
    },
    /// A slice took a shrink's queue from `previous` blocks.
    ShrinkSlice {
        previous: usize,
    },
    /// The slice's swap made the smaller generation live.
    SwapShrink,
    /// A from-empty reset dropped `kind`'s generation before its swap.
    DropGrowth {
        kind: PoolKind,
        pending: super::growth_spread::PendingGrowth,
    },
    /// A from-empty reset's clearing turned `block`'s old entry
    /// non-resident in the mirror.
    ClearOld {
        block: u32,
        undo: super::table_mirror::ClearedOld,
    },
    /// `item`, seated at `slot` this drain, holds it as room until a spread
    /// growth swaps.
    SeatAsRoom {
        kind: PoolKind,
        item: u32,
        slot: Slot,
    },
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
    /// Freed by the one-drain reference reset. Its `start` stays, so the
    /// table write that turns its entry non-resident still diffs; but the
    /// new controller never saw it resident, so it is never reported
    /// evicted, and any slot it holds now came from an upload, never a
    /// repack move.
    #[cfg(test)]
    pub forgotten: bool,
}

impl Touched {
    #[cfg(test)]
    pub(super) fn forgotten(&self) -> bool {
        self.forgotten
    }

    /// Only the test reference reset forgets a block.
    #[cfg(not(test))]
    pub(super) fn forgotten(&self) -> bool {
        false
    }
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
        // The swap stays the drain's last step.
        let swapped = matches!(self.journal.last(), Some(JournalOp::SwapShrink));
        if swapped {
            self.rollback_to(self.journal.len() - 1);
        }
        self.plan.uploads.remove(at);
        self.plan.installed.retain(|&installed| installed != block);
        self.release(block, EvictionReason::Pressure);
        self.plan.failed.push(block);
        self.rebuild_second_writes();
        self.rebuild_table_writes();
        self.rebuild_next_table_writes();
        if swapped {
            self.swap_shrink_in_drain();
        }
        self.plan.report = self.report(self.plan.repacked(), self.plan.grew());
        Ok(())
    }

    /// Undo the whole drain, for a refusal before any of its GPU work was
    /// asked for (for example growth past the device's layer limit). Both
    /// pools return to their state before `plan_drain`, targets, reserved room
    /// and the compaction gates included, as does a spreading repack's
    /// progress, so the next drain applies the slice this one failed; and the
    /// plan is cleared. What landed ahead of the drain stands, and the next
    /// plan reports a generation that went live there.
    pub fn abort_drain(&mut self) {
        self.rollback_to(0);
        self.truncate_reopen_log();
        self.landing_hold.unreport_generations();
        self.swap_wait = self.swap_wait_at_start;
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
            #[cfg(test)]
            forgotten: false,
        });
    }

    pub(super) fn set_target(&mut self, block: u32, target: Option<Target>) {
        let previous = self.targets.get(block);
        if previous == target {
            return;
        }
        self.journal.push(JournalOp::Target { block, previous });
        self.account_demand(block, previous, target, true);
        self.targets.set(block, target);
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
            for generation in self.generations(PoolKind::Lightmap) {
                pool_in(
                    &mut self.pools,
                    &mut self.resize,
                    generation,
                    PoolKind::Lightmap,
                )
                .set_band_lead(block, lead(to));
            }
        }
    }

    /// Record `slot` (already allocated in `kind`'s live pool) as `item`'s
    /// placement.
    pub(super) fn place(&mut self, kind: PoolKind, item: u32, slot: Slot) {
        self.place_in(Generation::Live, kind, item, slot);
    }

    /// Free whichever halves of `block` are placed: a block leaves both pools.
    pub(super) fn release(&mut self, block: u32, reason: EvictionReason) {
        for (kind, item) in self.halves(block) {
            if self.pools[kind].slot(item).is_some() {
                self.release_item(kind, item, reason);
            }
        }
    }

    /// Free one half, in every generation. Only a repack does this on its own,
    /// and it either seats the half again or drops the whole block.
    pub(super) fn release_item(&mut self, kind: PoolKind, item: u32, reason: EvictionReason) {
        let block = kind.block_of(item);
        self.touch(block);
        self.touched[self.touch_index[block as usize] as usize].reason = Some(reason);
        for generation in self.generations(kind) {
            let cancel = self.plan_state.cancel.as_deref();
            let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
            // A victim put back part-way holds no seat in the next generation.
            if generation == Generation::Next && pool.slot(item).is_none() {
                continue;
            }
            let slot = pool.detach(item);
            pool.free_slot(slot, cancel);
            self.journal.push(JournalOp::Free {
                generation,
                kind,
                item,
                slot,
            });
        }
    }

    /// The one-drain reset the spread replaced, kept as its reference: free
    /// every resident block and return all room, every entry turning
    /// non-resident in this drain, each freed block marked forgotten. The
    /// device-limit gate opens to the new demand, as the spread's does; it
    /// is not restored on abort, which no reference history runs.
    #[cfg(test)]
    pub(super) fn forget_residency_whole(&mut self) {
        assert!(!self.pools.is_lent(), "the reference reset runs inline");
        while let Some(&block) = self.pools.lightmap.resident.last() {
            self.release(block, EvictionReason::Untargeted);
            self.touched[self.touch_index[block as usize] as usize].forgotten = true;
        }
        for kind in PoolKind::ALL {
            self.return_all_room(kind);
        }
        self.plan_state.gate = PerPool::default();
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
        // A spread growth retires its old generation at the swap.
        self.retiring[kind] = !self.growth_spread.on;
        self.pools[kind].texture_allocations += 1;
        // A growth sized apart may never begin: its pool's compaction stays
        // spent until the swap adds the room.
        if !self.sizes_growth_apart() {
            self.set_compaction_spent(kind, false);
        }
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

    /// Undo one op. On a planning worker the allocator checks the cancel
    /// flag before each shelf and span it examines; a dropped request's free
    /// or restore stops there, the op half undone, and the rollback stops at
    /// its next check.
    fn undo(&mut self, op: JournalOp) {
        let cancel = self.plan_state.cancel.as_deref();
        match op {
            JournalOp::Target { block, previous } => {
                let current = self.targets.get(block);
                self.account_demand(block, current, previous, false);
                self.targets.set(block, previous);
                self.mirror_band_lead(block, current, previous);
                let never_refused = |t: Option<Target>| t.is_some_and(|t| !t.is_band());
                if never_refused(previous) != never_refused(current) {
                    self.set_wanted(block, never_refused(previous));
                }
            }
            JournalOp::Place {
                generation,
                kind,
                item,
                slot,
                tried,
            } => {
                let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
                let placed = pool.detach(item);
                debug_assert_eq!(placed, slot, "undo frees the slot it placed");
                // Back to the queue it came from, stamped as it was, before
                // the free that undoes the place counts.
                if let Some(stamp) = tried {
                    pool.roomless.restore_tried(item, stamp);
                }
                pool.free_slot(slot, cancel);
            }
            JournalOp::Free {
                generation,
                kind,
                item,
                slot,
            } => {
                let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
                if pool.allocator.restore_checked(slot, cancel).is_ok() {
                    pool.attach(item, slot);
                } else {
                    assert!(
                        refused_by_cancel(cancel),
                        "undo replays newest-first, so the freed rect is free"
                    );
                }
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
            JournalOp::Reserve {
                generation,
                kind,
                item,
                slot,
                tried,
            } => {
                let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
                pool.take_room(item);
                // Back to the tried queue, as a place's undo does.
                if let Some(stamp) = tried {
                    pool.roomless.restore_tried(item, stamp);
                }
                pool.free_slot(slot, cancel);
            }
            JournalOp::ReturnRoom {
                generation,
                kind,
                item,
                slot,
            } => {
                let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
                if pool.allocator.restore_checked(slot, cancel).is_ok() {
                    pool.hold_room(item, slot);
                } else {
                    assert!(
                        refused_by_cancel(cancel),
                        "undo replays newest-first, so the returned rect is free"
                    );
                }
            }
            JournalOp::Land {
                generation,
                kind,
                item,
                slot,
            } => {
                let pool = pool_in(&mut self.pools, &mut self.resize, generation, kind);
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
            JournalOp::BeginReset {
                demand_texels,
                gate,
            } => self.undo_reset(demand_texels, gate),
            JournalOp::EndReopenMark => self.restore_reopen_mark(),
            JournalOp::RequestPlan => self.withdraw_request(),
            JournalOp::LandPlan => self.unland_plan(),
            JournalOp::BeginGrowth { kind } => self.withdraw_growth(kind),
            JournalOp::GrowthSlice { kind, previous } => self.rewind_growth(kind, previous),
            JournalOp::SwapGeneration {
                kind,
                pending,
                compaction_spent,
            } => self.unswap_generation(kind, pending, compaction_spent),
            JournalOp::ShelveLayers { kind } => {
                // The growth's own undo, later in this walk, sets the layers.
                self.pools[kind].texture_allocations += 1;
            }
            JournalOp::LiftCap { kind, cap, limit } => self.restore_cap(kind, cap, limit),
            JournalOp::SizeGrowth { kind } => self.unsize_growth(kind),
            JournalOp::DropSized { kind, sized } => self.restore_sized(kind, sized),
            JournalOp::BeginSized { kind, sized } => self.unbegin_sized(kind, sized),
            JournalOp::BeginRegrow { kind } => self.unbegin_regrow(kind),
            JournalOp::CloseAsk { kind, ask } => self.reopen_ask(kind, ask),
            JournalOp::EvictLeftOut { previous } => {
                self.plan_state.offered_layout_mut().evicted = previous;
            }
            JournalOp::LandShrink => self.unland_shrink(),
            JournalOp::DropShrink => self.undrop_shrink(),
            JournalOp::QueueShrinkCopies { previous } => self.unqueue_shrink_copies(previous),
            JournalOp::ShrinkSlice { previous } => self.rewind_shrink(previous),
            JournalOp::SwapShrink => self.unswap_shrink(),
            JournalOp::DropGrowth { kind, pending } => self.undrop_growth(kind, pending),
            JournalOp::ClearOld { block, undo } => self.unclear_old(block, undo),
            JournalOp::SeatAsRoom { kind, item, slot } => {
                let pool = &mut self.pools[kind];
                pool.take_room(item);
                pool.attach(item, slot);
            }
        }
    }

    /// Changed entries, diffed against each touched block's state at the
    /// drain's start, and the old entries a reset spread clears this drain,
    /// sorted by entry index, one write a block. A block moved in both pools
    /// is one entry, so one write carries both addresses.
    pub(super) fn rebuild_table_writes(&mut self) {
        self.plan.table_writes.clear();
        for touched in &self.touched {
            let places = |slots: [Option<Slot>; HALVES]| slots.map(|s| s.map(placement_of));
            if places(touched.start) != places(self.half_slots(touched.block)) {
                self.plan.table_writes.push(super::TableWrite {
                    index: touched.block + 1,
                    entry: self.live_entry(touched.block),
                });
            }
        }
        let forced = std::mem::take(&mut self.reset.forced);
        for &block in &forced {
            self.plan.table_writes.push(super::TableWrite {
                index: block + 1,
                entry: self.live_entry(block),
            });
        }
        self.reset.forced = forced;
        self.plan
            .table_writes
            .sort_unstable_by_key(|write| write.index);
        self.plan.table_writes.dedup_by_key(|write| write.index);
    }
}
