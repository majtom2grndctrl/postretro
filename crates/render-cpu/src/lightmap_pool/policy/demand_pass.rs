// The demand pass a changed drain runs: room for the changed targets with a bounded retry, and the spent compaction's reopen, latched for the planning worker.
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
// only the worker repacks, so the gate a chain reads is the one today's
// per-drain reopen leaves.

use postretro_level_format::lightmap_pool::PoolKind;

use super::LightmapPoolModel;

/// Tried targets without room a changed drain tries again, per pool, once
/// room was freed since their try. Targets that changed this drain are all
/// tried, whatever their number: their count is the drain's own input.
pub(super) const ROOM_RETRIES_PER_DRAIN: usize = 64;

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

// Pool passes that found more tried targets due a retry than the bound
// lets it try: where the bounded pass may seat less than the whole walk.
#[cfg(test)]
thread_local!(static ROOM_BINDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn room_binds() -> u64 {
    ROOM_BINDS.with(std::cell::Cell::get)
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
    /// A mandatory or visible target changed, or a block left the pool: room
    /// for the changed targets, and the reopen, inline or logged.
    pub(super) fn demand_pass(&mut self) {
        #[cfg(test)]
        {
            self.demand_passes += 1;
        }
        let latched = self.plan_state.off_thread;
        for kind in PoolKind::ALL {
            if !latched {
                self.reopen_compaction(kind);
            }
            self.hold_room_for_changed(kind);
        }
        if latched && self.logs_reopens() {
            self.reopen_log.push(ReopenEntry::Mark);
        }
    }

    /// Room for every target that became roomless since the last pass, and
    /// for up to [`ROOM_RETRIES_PER_DRAIN`] of those a free since their last
    /// try may seat, tallest first. While no more than that many are due,
    /// this seats exactly what reserving for every target without room
    /// would: the rest would find none.
    pub(super) fn hold_room_for_changed(&mut self, kind: PoolKind) {
        #[cfg(test)]
        if self.whole_room_walk {
            self.hold_room_for_demand(kind);
            return;
        }
        #[cfg(test)]
        if self.pools[kind].roomless.retries_due() > ROOM_RETRIES_PER_DRAIN {
            ROOM_BINDS.with(|binds| binds.set(binds.get() + 1));
        }
        let mut pending = std::mem::take(&mut self.scratch.unseated);
        pending.clear();
        self.pools[kind]
            .roomless
            .take_candidates(&mut pending, ROOM_RETRIES_PER_DRAIN);
        count_demand_work(0, pending.len());
        self.sort_tallest_first(kind, &mut pending);
        for &item in &pending {
            let pool = &mut self.pools[kind];
            let (width, height) = pool.alloc_extent(item);
            match pool.allocate_in_layers(width, height) {
                Some(slot) => self.reserve(kind, item, slot),
                None => pool.roomless.mark_tried(item),
            }
        }
        self.scratch.unseated = pending;
    }

    /// Mirror `block`'s mandatory or visible standing into each pool half.
    pub(super) fn set_wanted(&mut self, block: u32, wanted: bool) {
        for (kind, item) in self.halves(block) {
            self.pools[kind].set_wanted(item, wanted);
        }
    }

    /// Whether this drain's demand changes go in the reopen log: off the
    /// frame thread, while a pool's compaction is spent.
    fn logs_reopens(&self) -> bool {
        self.plan_state.off_thread
            && PoolKind::ALL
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

    /// The worker's latched reopen, at its chain's head: each spent pool
    /// whose demand packed at any logged drain reopens. Each logged demand
    /// is rebuilt backward from the targets, one flip at a time.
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
            wanted.extend((0..self.block_count()).map(|block| self.is_never_refused(block)));
            for &entry in log.iter().rev() {
                if self.cancelled() {
                    return;
                }
                match entry {
                    ReopenEntry::Flip(block) => wanted[block as usize] ^= true,
                    ReopenEntry::Mark => {
                        if self.demand_layers_of(kind, &wanted) <= self.pools[kind].layers {
                            self.set_compaction_spent(kind, false);
                            break;
                        }
                    }
                }
            }
        }
    }

    /// Layers a from-scratch shelf pack of `kind`'s items of the `wanted`
    /// blocks fills, in the shared packing order.
    pub(super) fn demand_layers_of(&mut self, kind: PoolKind, wanted: &[bool]) -> u32 {
        let mut demand = std::mem::take(&mut self.scratch.demand);
        demand.clear();
        let pool = &self.pools[kind];
        count_demand_work(1, pool.items().len());
        demand.extend(
            pool.items()
                .iter()
                .filter(|&&item| wanted[kind.block_of(item) as usize])
                .map(|&item| pool.alloc_extent(item)),
        );
        let layers = super::super::place_all_resident(&demand, pool.alignment(), pool.edge())
            .map_or(0, |pool| pool.layer_count);
        self.scratch.demand = demand;
        layers
    }
}
