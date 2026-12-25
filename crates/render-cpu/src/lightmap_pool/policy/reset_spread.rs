// A from-empty reset in constant work per item touched: the live bookkeeping gated out in place, and the old entries cleared from the table a slice a drain.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// A new generation's first drain empties the pools and targets in work
// proportional to the layers: every per-item value is gated by an epoch,
// which the reset bumps (`gated`). It runs in place, keeping what its drain
// overwrites for that drain's abort; when a plan request still reads the live
// pools or targets, it swaps in the standby pair instead, which no request
// reads. Its pairs may take any rect. The old generation's table entries still
// address their rects, which still hold their own texels; the table mirror
// (`table_mirror`) knows them. Each drain clears them oldest first on its time
// budget, at most `RESET_CLEARS_PER_DRAIN`, each in the mirror at once, so the
// clock times all of a clear's frame-thread work. While they remain, clearing
// runs before the drain's pairs, so pairs that spend the clock cannot hold it
// to one entry a drain. Any rect a new pair's upload takes clears every old
// entry addressing it in the same submission. While old entries remain, no
// repack runs and no chain is asked: either would move texels into rects old
// entries address. A reset is also the reopen log's barrier: it takes the log
// whole (`demand_pass::reopen_at_reset`).

use std::sync::Arc;

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};

use super::demand_pass::ReopenEntry;
use super::drain_steps::LightmapBudgetStep;
use super::pool_state::{PoolReset, PoolState};
use super::shared::Shared;
use super::table_mirror::{ClearedOld, Rect, TableMirror};
use super::targets::Targets;
use super::{BlockAddresses, BlockTableEntry, JournalOp, LightmapPoolModel, TableWrite};

/// Old entries a drain clears at most, whatever its clock reads: the table
/// entries one warmed 4 MiB lightmap staging buffer holds. The clears share
/// that buffer with the drain's payloads and table writes, so this count
/// alone can fill it: a guard the time budget binds before, not the whole
/// of the ledger's bound on what one drain hands the stream.
pub const RESET_CLEARS_PER_DRAIN: usize = (4 << 20) / super::super::BLOCK_TABLE_ENTRY_BYTES;

#[derive(Debug)]
pub(super) struct ResetState {
    /// Pools and targets a reset swaps in while a plan request reads the
    /// live ones. The frame thread's model only: a worker's scratch model
    /// never resets.
    standby: Option<Standby>,
    /// The block table on the GPU. The frame thread's model only.
    mirror: Option<TableMirror>,
    /// Blocks whose entry the drain writes whatever its diff: old entries a
    /// new pair's upload takes a rect of.
    pub(super) forced: Vec<u32>,
    /// Bumped by each reset.
    epoch: u32,
    /// What the drain's reset took out, kept until the next drain.
    undo: Option<ResetUndo>,
    /// A committed reset ran in place: the live pools and targets let go of
    /// what they kept for its undo once no request reads them.
    settle_due: bool,
    /// Resets that swapped the standby in.
    swaps: u64,
}

#[derive(Debug)]
struct Standby {
    pools: Shared<PerPool<PoolState>>,
    targets: Shared<Targets>,
}

#[derive(Debug)]
struct ResetUndo {
    /// The pools' and targets' contents an in-place reset took out; `None`
    /// for a swap, undone by swapping back.
    in_place: Option<(PerPool<PoolReset>, Vec<u32>)>,
    /// The old entries before the reset.
    old: usize,
    /// The reopen log the reset took, which a dropped request may still
    /// read: the next drain retires it.
    reopen_log: Arc<Vec<ReopenEntry>>,
    /// `settle_due` before the reset cleared it.
    settle_due: bool,
}

/// A reset's work, counted on this thread for the proof that each part is
/// bounded per drain.
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct ResetWork {
    /// Old entries cleared.
    pub units: u64,
    /// Origin rows and entries a rect take searched.
    pub searched: u64,
    /// Targets a reset batch applied and the targets it untargeted.
    pub targets: u64,
    /// Committed table writes the mirror took, and their rects.
    pub mirrored: u64,
    /// Layers the reset itself emptied, across both pools.
    pub layers: u64,
}

#[cfg(test)]
thread_local!(static RESET_WORK: std::cell::Cell<ResetWork> = const {
    std::cell::Cell::new(ResetWork { units: 0, searched: 0, targets: 0, mirrored: 0, layers: 0 })
});

#[cfg(test)]
pub(super) fn take_reset_work() -> ResetWork {
    RESET_WORK.with(std::cell::Cell::take)
}

#[cfg(test)]
fn count(change: impl FnOnce(&mut ResetWork)) {
    RESET_WORK.with(|work| {
        let mut w = work.get();
        change(&mut w);
        work.set(w);
    });
}

#[cfg_attr(not(test), allow(unused_variables))]
pub(super) fn count_reset_targets(targets: usize) {
    #[cfg(test)]
    count(|w| w.targets += targets as u64);
}

impl ResetState {
    pub(super) fn new() -> Self {
        Self {
            standby: None,
            mirror: None,
            forced: Vec::new(),
            epoch: 0,
            undo: None,
            settle_due: false,
            swaps: 0,
        }
    }

    /// Exchange the live table's mirror with `other`: a shrink's swap, or its
    /// undo.
    pub(super) fn swap_mirror(&mut self, other: &mut TableMirror) {
        let live = self.mirror.as_mut();
        std::mem::swap(live.expect("a level that resizes mirrors its table"), other);
    }
}

impl LightmapPoolModel {
    /// Build the standby and the table mirror. The frame thread's model
    /// only, at its creation: no reset builds either.
    pub(super) fn build_reset_state(&mut self) {
        self.reset.standby = Some(Standby {
            pools: Shared::new(PerPool {
                lightmap: self.pools.lightmap.clean_twin(),
                mask: self.pools.mask.clean_twin(),
            }),
            targets: Shared::new(Targets::new(self.demand.block_count())),
        });
        self.reset.mirror = Some(TableMirror::new(self.demand.block_count()));
    }

    /// Old entries a play drain clears at most from now on: `n`, at least
    /// one. A model with no time budget takes one that never runs out, on
    /// the wall clock, so only the count spreads a reset.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_reset_clears_ceiling(&mut self, n: usize) {
        use super::drain_steps::{LIGHTMAP_BUDGET_STEPS, LightmapBudgetStep};
        let mut limits =
            self.budget_limits
                .take()
                .unwrap_or_else(|| crate::frame_budget::BudgetLimits {
                    time: std::time::Duration::from_secs(3_600),
                    clock: crate::frame_budget::BudgetClock::Wall,
                    ceilings: [u64::MAX; LIGHTMAP_BUDGET_STEPS],
                });
        limits.ceilings[LightmapBudgetStep::Clearing as usize] = n.max(1) as u64;
        self.budget_limits = Some(limits);
    }

    /// Whether a reset's old entries remain: no repack runs and no chain
    /// is asked until they clear.
    pub fn reset_spreading(&self) -> bool {
        self.reset_entries_left() > 0
    }

    /// Old entries still to clear, across every reset, once the last
    /// drain's writes are on the GPU. Mid-drain its writes are not yet
    /// built, and this counts the entries on the GPU now. Work: the drain's
    /// writes.
    pub fn reset_entries_left(&self) -> usize {
        let Some(mirror) = &self.reset.mirror else {
            return 0;
        };
        let written = self
            .plan
            .table_writes
            .iter()
            .filter(|write| self.old_on_gpu(mirror, write.index - 1))
            .count();
        mirror.old() - written
    }

    fn old_on_gpu(&self, mirror: &TableMirror, block: u32) -> bool {
        mirror.addresses(block).is_some() && mirror.written_in(block) < self.reset.epoch
    }

    /// Resets that swapped the standby in, a plan request still reading
    /// the live pools or targets.
    pub fn reset_swaps(&self) -> u64 {
        self.reset.swaps
    }

    /// Whether a dropped request still reads the standby: no chain is asked
    /// until it lets go, so a reset always finds the live pair or the
    /// standby free to write.
    pub(super) fn standby_lent(&self) -> bool {
        self.reset
            .standby
            .as_ref()
            .is_some_and(|standby| standby.pools.is_lent() || standby.targets.is_lent())
    }

    /// The drain's start: the last drain committed, so its table writes are
    /// on the GPU, and what its reset kept for an undo goes.
    pub(super) fn settle_reset(&mut self) {
        let epoch = self.reset.epoch;
        // While a pool shrinks the drain wrote both tables; if its swap landed
        // since, only the second one's writes are to a table still tracked.
        let shrunk = std::mem::take(&mut self.resize.next_table_live);
        let plan = &self.plan;
        if let Some(mirror) = &mut self.reset.mirror {
            let apply = |write: &TableWrite| {
                #[cfg_attr(not(test), allow(unused_variables))]
                let work = mirror.apply(write, epoch, &self.pools);
                #[cfg(test)]
                count(|w| w.mirrored += work as u64);
            };
            match shrunk {
                true => plan.next_writes().for_each(apply),
                false => plan.table_writes.iter().for_each(apply),
            }
        }
        if let Some(open) = &mut self.resize.shrink {
            for write in plan.next_writes() {
                open.next.table.apply(write, epoch, &self.pools);
            }
        }
        self.reset.forced.clear();
        if let Some(undo) = self.reset.undo.take() {
            self.reset.settle_due |= undo.in_place.is_some();
            self.plan_state.retire(undo.reopen_log);
        }
        if self.reset.settle_due && !self.pools.is_lent() && !self.targets.is_lent() {
            for kind in PoolKind::ALL {
                self.pools[kind].settle_reset();
            }
            self.targets.settle();
            self.reset.settle_due = false;
        }
    }

    /// A new generation's reset: nothing placed, held, wanted or targeted,
    /// in work proportional to the layers, and every resident entry old.
    pub(super) fn begin_reset(&mut self) {
        let in_place = !self.pools.is_lent() && !self.targets.is_lent();
        let taken = if in_place {
            let pools = PerPool {
                lightmap: self.pools.lightmap.reset(true),
                mask: self.pools.mask.reset(true),
            };
            Some((pools, self.targets.reset(true)))
        } else {
            self.swap_standby_in();
            None
        };
        #[cfg(test)]
        count(|w| {
            w.layers += PoolKind::ALL
                .iter()
                .map(|&kind| u64::from(self.pools[kind].emptied_layers()))
                .sum::<u64>()
        });
        // Either way the live pair's kept undo log, the values an earlier
        // in-place reset's `Gated` stores kept for its drain's undo, is gone
        // if a request held it out of reach: this reset cleared it, or the
        // pair is the standby, whose next reset clears it.
        let settle_due = std::mem::replace(&mut self.reset.settle_due, false);
        let old = self
            .reset
            .mirror
            .as_mut()
            .map_or(0, TableMirror::begin_reset);
        // At a drain's start a log that holds anything ends with its last
        // changed drain's mark, so the last entry answers in constant work.
        let reopen_log = self.reopen_log.replace(Vec::new());
        debug_assert!(
            matches!(reopen_log.last(), None | Some(ReopenEntry::Mark)),
            "a reopen log at a drain's start ends with a mark: {:?}",
            reopen_log.last()
        );
        let marked = reopen_log.last() == Some(&ReopenEntry::Mark);
        self.reset.undo = Some(ResetUndo {
            in_place: taken,
            old,
            reopen_log,
            settle_due,
        });
        self.reset.epoch += 1;
        let demand_texels = std::mem::take(&mut self.plan_state.demand_texels);
        let gate = std::mem::take(&mut self.plan_state.gate);
        self.journal.push(JournalOp::BeginReset {
            demand_texels,
            gate,
        });
        self.reopen_at_reset(marked);
        self.scratch.demand_changed = true;
    }

    /// The live pools or targets are lent: the standby, emptied and fitted
    /// to the live generation, takes their place, and they become the
    /// standby. No request reads the standby (`standby_lent`).
    fn swap_standby_in(&mut self) {
        let standby = self
            .reset
            .standby
            .as_mut()
            .expect("the frame thread's model keeps a standby");
        for kind in PoolKind::ALL {
            let pool = &mut standby.pools[kind];
            pool.reset(false);
            pool.take_generation_from(&self.pools[kind]);
        }
        standby.targets.reset(false);
        std::mem::swap(&mut self.pools, &mut standby.pools);
        std::mem::swap(&mut self.targets, &mut standby.targets);
        self.reset.swaps += 1;
    }

    /// Undo of [`JournalOp::BeginReset`], once every later write of its
    /// drain is undone.
    pub(super) fn undo_reset(&mut self, demand_texels: PerPool<u64>, gate: PerPool<Option<u64>>) {
        let undo = self
            .reset
            .undo
            .take()
            .expect("a reset keeps its undo through its drain");
        match undo.in_place {
            Some((pools, targets)) => {
                let PerPool { lightmap, mask } = pools;
                self.pools.lightmap.undo_reset(lightmap);
                self.pools.mask.undo_reset(mask);
                self.targets.undo_reset(targets);
            }
            None => {
                let standby = self
                    .reset
                    .standby
                    .as_mut()
                    .expect("a swap keeps the standby");
                std::mem::swap(&mut self.pools, &mut standby.pools);
                std::mem::swap(&mut self.targets, &mut standby.targets);
                self.reset.swaps -= 1;
            }
        }
        if let Some(mirror) = &mut self.reset.mirror {
            mirror.undo_reset(undo.old);
        }
        self.reopen_log.restore(undo.reopen_log);
        self.reset.settle_due = undo.settle_due;
        self.reset.epoch -= 1;
        self.plan_state.demand_texels = demand_texels;
        self.plan_state.gate = gate;
    }

    /// The drain's forced old entries, before its table writes: every old
    /// entry addressing a rect an upload takes, written with the drain's
    /// writes. Bounded by the uploads, and required, so never budgeted.
    pub(super) fn force_old_entries(&mut self) {
        let Some(mirror) = &self.reset.mirror else {
            return;
        };
        if mirror.old() == 0 {
            return;
        }
        let epoch = self.reset.epoch;
        let mut forced = std::mem::take(&mut self.reset.forced);
        for upload in &self.plan.uploads {
            for (kind, item) in self.halves(upload.block) {
                if let Some(slot) = self.pools[kind].slot(item) {
                    let rect = Rect {
                        layer: slot.layer,
                        x: slot.x,
                        y: slot.y,
                        width: slot.width,
                        height: slot.height,
                    };
                    #[cfg_attr(not(test), allow(unused_variables))]
                    let searched =
                        mirror.old_overlapping(kind, rect, epoch, &self.pools, &mut forced);
                    #[cfg(test)]
                    count(|w| w.searched += searched as u64);
                }
            }
        }
        self.reset.forced = forced;
    }

    /// The oldest old entries: one unit each on the drain's time budget,
    /// each cleared in the mirror at once and journaled, its non-resident
    /// write in [`DrainPlan::clears`](super::DrainPlan::clears). A clear's
    /// whole frame-thread cost is in its unit, so the clock bounds it. While
    /// a spread runs it goes ahead of the drain's pairs, which may then write
    /// an entry it cleared; the write goes out alone. Run after the table
    /// writes, it passes over an entry the drain already writes, forced or
    /// moved, which stays old until that write lands; passing costs a unit
    /// too.
    pub(super) fn clear_old_entries(&mut self) {
        let Some(mirror) = &self.reset.mirror else {
            return;
        };
        if mirror.old() == 0 {
            return;
        }
        let epoch = self.reset.epoch;
        let mut after = None;
        loop {
            let next = self
                .reset
                .mirror
                .as_ref()
                .and_then(|mirror| mirror.next_old(after, epoch));
            let Some(block) = next else {
                break;
            };
            if !self.may_continue_cheap(LightmapBudgetStep::Clearing) {
                break;
            }
            self.take_unit(LightmapBudgetStep::Clearing);
            let written = self
                .plan
                .table_writes
                .binary_search_by_key(&(block + 1), |write| write.index)
                .is_ok();
            if written {
                // Its write lands with the drain's, which settles it in the
                // mirror at the next drain: passed over, for a unit.
                after = Some(block);
                continue;
            }
            let write = TableWrite {
                index: block + 1,
                entry: self.entry_of(block, None),
            };
            let mirror = self.reset.mirror.as_mut().expect("checked above");
            let undo = mirror.clear_old(block, epoch, &self.pools);
            self.journal.push(JournalOp::ClearOld { block, undo });
            self.plan.clears.push(write);
            #[cfg(test)]
            count(|w| w.units += 1);
        }
    }

    /// Clears the drain's own table writes supersede leave its plan: those
    /// entries go out as the writes, and the mirror already holds each
    /// cleared. Only clearing that ran ahead of the pairs leaves any. Work:
    /// a search of the writes per clear.
    pub(super) fn drop_written_clears(&mut self) {
        let writes = &self.plan.table_writes;
        self.plan.clears.retain(|clear| {
            writes
                .binary_search_by_key(&clear.index, |write| write.index)
                .is_err()
        });
    }

    /// Undo of [`JournalOp::ClearOld`].
    pub(super) fn unclear_old(&mut self, block: u32, undo: ClearedOld) {
        if let Some(mirror) = &mut self.reset.mirror {
            mirror.restore_old(block, undo, &self.pools);
        }
    }

    /// Table entry `block + 1` as the GPU holds it after the last drain:
    /// the drain's write, or the mirror's entry, which for an entry a reset
    /// has yet to clear is the old generation's.
    pub fn table_entry(&self, block: u32) -> BlockTableEntry {
        let written = self.wrote_entry(block);
        match &self.reset.mirror {
            Some(mirror) if !written => self.entry_of(block, mirror.addresses(block)),
            _ => self.live_entry(block),
        }
    }

    /// Whether `block`'s entry on the GPU after the last drain is one a
    /// reset has yet to clear.
    #[cfg(test)]
    pub(super) fn entry_is_old(&self, block: u32) -> bool {
        !self.wrote_entry(block)
            && self
                .reset
                .mirror
                .as_ref()
                .is_some_and(|mirror| self.old_on_gpu(mirror, block))
    }

    pub(super) fn entry_of(
        &self,
        block: u32,
        addresses: Option<BlockAddresses>,
    ) -> BlockTableEntry {
        let (width, height) = self.demand.extents()[block as usize];
        match addresses {
            Some(addresses) => BlockTableEntry::Resident {
                addresses,
                width,
                height,
                mask_extents: self.demand.mask_extents(block),
            },
            None => BlockTableEntry::Missing { width, height },
        }
    }
}
