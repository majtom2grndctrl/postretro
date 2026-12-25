// The demand pass a changed drain runs: room for the changed targets and retries after a free, on the drain's time budget, and the spent compaction's reopen, latched for the planning worker.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// A spent compaction reopens once the targets, changed, pack from scratch:
// that set is owed its repack. Packing the whole demand in every changed drain
// walks every target, so a model planning off the frame thread packs none. It
// logs, while a pool's compaction is spent, each changed drain and the blocks
// whose mandatory or visible standing it flipped. The request lends that log
// to the worker, which rebuilds each logged drain's demand backward from the
// targets it reads and reopens the gate if any of them packs, before its
// chain's first repack. Only a repack reads the gate, and off the frame thread
// only the worker repacks, so the gate a chain reads is the one the in-drain
// planner's per-drain reopen leaves.
//
// A from-empty reset is the log's barrier. It empties the targets in
// constant work, flipping no block one at a time, so no walk back from the
// targets after it rebuilds a demand before it. The reset takes the log whole
// and reopens every spent compaction if the log held a mark. That is a
// superset of the per-drain reopen, recorded as a correction: a marked drain
// whose demand did not pack reopens here too, which costs at most one
// compaction that spends the gate again. The exact reopen would pack each
// marked demand on the frame thread, or log the old targets' standing, work
// in the targets the reset held; neither is bounded by the reset's own work.
// The in-drain planner, the equivalence reference, keeps one mark from a
// changed drain that leaves a compaction spent until its next chain, and
// follows the same rule.

use postretro_level_format::lightmap_pool::{BlockPool, PoolKind, packing_order_key};

use super::drain_steps::LightmapBudgetStep;
use super::next_generation::pool_in;
use super::{JournalOp, LightmapPoolModel};

/// Due retries one room-holding pass names and sorts at a time on a budget:
/// a spent clock tries one, so the frame thread sorts this many, never the
/// whole tried queue. Unbudgeted, a pass takes every due retry at once.
const RETRIES_SORTED_TOGETHER: usize = 32;

/// One entry of the reopen log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReopenEntry {
    /// The block's mandatory or visible standing flipped this drain.
    Flip(u32),
    /// A changed drain's demand pass: the demand as it stood here is one
    /// the worker checks.
    Mark,
}

// This thread's demand-pass work: whole-demand packs, and pool items the
// pass and its packs walked. For the proof that a changed drain packs no
// demand and walks no whole pool on the frame thread.
#[cfg(test)]
thread_local!(static DEMAND_WORK: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) });

#[cfg(test)]
pub(super) fn demand_work() -> [u64; 2] {
    DEMAND_WORK.with(std::cell::Cell::get)
}

#[cfg_attr(not(test), allow(unused_variables))]
pub(super) fn count_demand_work(packs: u64, items: usize) {
    #[cfg(test)]
    DEMAND_WORK.with(|work| {
        let [p, i] = work.get();
        work.set([p + packs, i + items as u64]);
    });
}

impl LightmapPoolModel {
    /// A mandatory or visible target changed, or a block left the pool: the
    /// reopen, inline or logged, ahead of the first try, whose chain reads
    /// the gate; the room for the changed targets is the room-holding step's
    /// ([`Self::hold_room_for_changed`]), before or after the first try.
    pub(super) fn demand_reopen(&mut self) {
        #[cfg(test)]
        {
            self.demand_passes += 1;
        }
        let latched = self.plan_state.off_thread;
        if !latched {
            for kind in PoolKind::ALL {
                self.reopen_compaction(kind);
            }
        }
        if latched {
            if self.logs_reopens() {
                self.reopen_log.push(ReopenEntry::Mark);
            }
        } else if self.reopen_log.is_empty() && self.any_compaction_spent() {
            // The in-drain mark: this drain's reopen ran and left a
            // compaction spent, so a reset before the next chain reopens it,
            // as it would off the frame thread.
            self.reopen_log.push(ReopenEntry::Mark);
        }
    }

    /// Room for the pool's targets without it, one candidate a unit on the
    /// drain's time budget, a pass a pool: untried targets first, in queue
    /// order, then those a free since their last try may seat. The pass
    /// sorts the arrivals since the last pass tallest first and queues them
    /// behind what an earlier pass left untried, so a target the budget left
    /// untried is tried in a later drain, whatever its targets, before newer
    /// arrivals and before any retry. Retries go tallest first, named from
    /// the tried queue's head in groups of [`RETRIES_SORTED_TOGETHER`] as
    /// the pass reaches them. So the step's work is the arrivals and the
    /// units it takes, never the whole backlog without room. Unbudgeted,
    /// with no target a budgeted drain left untried, this seats what
    /// reserving for every target without room would, the groups in that
    /// order. The arrivals' sort runs inside the step, before its first
    /// unit.
    pub(super) fn hold_room_for_changed(&mut self, kind: PoolKind) {
        #[cfg(test)]
        if self.whole_room_walk {
            self.hold_room_for_demand_grouped(kind);
            return;
        }
        let mut pending = std::mem::take(&mut self.scratch.unseated);
        pending.clear();
        self.pools[kind].roomless.take_arrivals(&mut pending);
        count_demand_work(0, pending.len());
        self.sort_tallest_first(kind, &mut pending);
        self.pools[kind].roomless.queue_untried(&pending);
        self.begin_pass(LightmapBudgetStep::RoomHolding);
        self.room_left[kind] = false;
        while let Some(item) = self.pools[kind].roomless.next_untried() {
            if !self.may_continue(LightmapBudgetStep::RoomHolding) {
                // Still at the queue's head: tried in a later drain.
                self.room_left[kind] = true;
                break;
            }
            self.take_unit(LightmapBudgetStep::RoomHolding);
            self.try_room(kind, item);
        }
        if !self.room_left[kind] {
            self.try_due_retries(kind, &mut pending);
        }
        self.scratch.unseated = pending;
    }

    /// The due retries, tallest first a group at a time, while the budget
    /// lasts. A retry the budget did not reach never left the tried queue.
    /// Each group's tries move its retries out of the due front, held or
    /// stamped anew, so the next group names the next ones.
    fn try_due_retries(&mut self, kind: PoolKind, retries: &mut Vec<u32>) {
        let lifted = self.budget().is_lifted();
        let group = match lifted {
            true => usize::MAX,
            false => RETRIES_SORTED_TOGETHER,
        };
        loop {
            retries.clear();
            self.pools[kind].roomless.due_retries(retries, group);
            if retries.is_empty() {
                return;
            }
            count_demand_work(0, retries.len());
            self.sort_tallest_first(kind, retries);
            for &item in retries.iter() {
                if !self.may_continue(LightmapBudgetStep::RoomHolding) {
                    return;
                }
                self.take_unit(LightmapBudgetStep::RoomHolding);
                self.try_room(kind, item);
            }
            if lifted {
                return;
            }
        }
    }

    /// Hold room for `item` from free space, or stamp it tried, at the back
    /// of the tried queue, to wait for a free.
    fn try_room(&mut self, kind: PoolKind, item: u32) {
        match self.allocate_seat(kind, item) {
            Some(seat) => self.reserve_seat(kind, item, seat),
            None => self.mark_tried(kind, item),
        }
    }

    /// Mirror `block`'s mandatory or visible standing into each pool half, in
    /// every generation.
    pub(super) fn set_wanted(&mut self, block: u32, wanted: bool) {
        for (kind, item) in self.halves(block) {
            for generation in self.generations(kind) {
                pool_in(&mut self.pools, &mut self.resize, generation, kind)
                    .set_wanted(item, wanted);
            }
        }
    }

    /// Whether this drain's demand changes go in the reopen log: off the
    /// frame thread, while a pool's compaction is spent.
    fn logs_reopens(&self) -> bool {
        self.plan_state.off_thread && self.any_compaction_spent()
    }

    fn any_compaction_spent(&self) -> bool {
        PoolKind::ALL
            .iter()
            .any(|&kind| self.pools[kind].room.compaction_spent)
    }

    pub(super) fn log_demand_flip(&mut self, block: u32) {
        if self.logs_reopens() {
            self.reopen_log.push(ReopenEntry::Flip(block));
        }
    }

    /// An aborted drain's entries leave the log.
    pub(super) fn truncate_reopen_log(&mut self) {
        if self.reopen_log.len() > self.reopen_at_start {
            self.reopen_log.truncate(self.reopen_at_start);
        }
    }

    /// The reset's barrier: `marked`, the log it took held a mark, so every
    /// spent compaction reopens, journaled. Unmarked, nothing reopens.
    pub(super) fn reopen_at_reset(&mut self, marked: bool) {
        if !marked {
            return;
        }
        for kind in PoolKind::ALL {
            if self.pools[kind].room.compaction_spent {
                self.set_compaction_spent(kind, false);
            }
        }
    }

    /// The in-drain planner's chain reads its mark: the next reset reopens
    /// nothing unless a later changed drain marks again. Journaled, as the
    /// chain's own drain may fail.
    pub(super) fn end_reopen_mark(&mut self) {
        if self.plan_state.off_thread || self.reopen_log.is_empty() {
            return;
        }
        debug_assert_eq!(
            self.reopen_log.as_slice(),
            [ReopenEntry::Mark],
            "the in-drain log holds one mark"
        );
        self.reopen_log.clear();
        self.journal.push(JournalOp::EndReopenMark);
    }

    /// Undo of [`JournalOp::EndReopenMark`].
    pub(super) fn restore_reopen_mark(&mut self) {
        self.reopen_log.push(ReopenEntry::Mark);
    }

    /// The worker's latched reopen, at its chain's head: each spent pool
    /// whose demand packed at any logged drain reopens. Each logged demand
    /// is rebuilt backward from the targets, one flip at a time. A dropped
    /// request's worker stops at the next block, entry or item placed.
    pub(super) fn reopen_latched(&mut self, log: &[ReopenEntry]) {
        if !log.contains(&ReopenEntry::Mark) {
            return;
        }
        let mut wanted: Vec<bool> = Vec::new();
        for kind in PoolKind::ALL {
            if !self.pools[kind].room.compaction_spent {
                continue;
            }
            wanted.clear();
            for block in 0..self.block_count() {
                if self.cancelled_before_step() {
                    return;
                }
                wanted.push(self.is_never_refused(block));
            }
            for &entry in log.iter().rev() {
                if self.cancelled_before_step() {
                    return;
                }
                match entry {
                    ReopenEntry::Flip(block) => wanted[block as usize] ^= true,
                    ReopenEntry::Mark => match self.demand_layers_of(kind, &wanted) {
                        None => return,
                        Some(layers) if layers <= self.pools[kind].layers => {
                            self.set_compaction_spent(kind, false);
                            break;
                        }
                        Some(_) => {}
                    },
                }
            }
        }
    }

    /// Layers a from-scratch shelf pack of `kind`'s items of the `wanted`
    /// blocks fills, in the shared packing order (`place_all_resident`'s
    /// pack, item by item). `None` when the request was dropped part-way.
    fn demand_layers_of(&mut self, kind: PoolKind, wanted: &[bool]) -> Option<u32> {
        let mut demand = std::mem::take(&mut self.scratch.demand);
        demand.clear();
        count_demand_work(1, self.pools[kind].items().len());
        let mut cancelled = false;
        for &item in self.pools[kind].items() {
            if self.cancelled_before_step() {
                cancelled = true;
                break;
            }
            if wanted[kind.block_of(item) as usize] {
                demand.push(self.pools[kind].alloc_extent(item));
            }
        }
        let layers = if cancelled {
            None
        } else {
            self.pack_layers(kind, &demand)
        };
        self.scratch.demand = demand;
        layers
    }

    /// Layers `extents`, aligned slots in a fixed order, fill packed from
    /// scratch in the shared packing order, with a cancel check before each
    /// index sorted and item placed, and the allocator's before each layer,
    /// shelf and span it examines. `None` when the request was dropped
    /// part-way.
    pub(super) fn pack_layers(&self, kind: PoolKind, extents: &[(u32, u32)]) -> Option<u32> {
        let mut order = Vec::with_capacity(extents.len());
        for at in 0..extents.len() as u32 {
            if self.cancelled_before_step() {
                return None;
            }
            order.push(at);
        }
        if !self.sort_checked(&mut order, |at| packing_order_key(at, extents[at as usize])) {
            return None;
        }
        let mut pack = BlockPool::new(self.pools[kind].edge(), None);
        let cancel = self.plan_state.cancel.as_deref();
        for &at in &order {
            if self.cancelled() {
                return None;
            }
            let (width, height) = extents[at as usize];
            if pack.allocate_within(width, height, None, cancel).is_none() {
                // The allocator stopped at a dropped request's flag.
                if self.cancelled() {
                    return None;
                }
                // A slot past a layer, which the loader rejects: no layer
                // count, read as `place_all_resident`'s failure always was.
                return Some(0);
            }
        }
        Some(pack.extent() as u32)
    }
}
