// Per-drain planner: target deltas, frees, reserved room, each pool's repack.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_loader::{DrainBounds, LightmapDrainBatch, LightmapRefusal, LightmapTarget};

use super::drain_steps::{DrainStep, DrainSteps, LightmapBudgetStep, StepOrder};
use super::journal::half_at;
use super::plan::{BlockUpload, PlannedEviction, RepackKind};
use super::reservation::RepackScope;
use super::{DrainPlan, DrainRequest, LightmapPoolModel, Target};

impl LightmapPoolModel {
    /// Plan one drain from the controller's batch. Only the ready pairs'
    /// block ids are read, never their payloads.
    pub fn plan_batch(&mut self, batch: &LightmapDrainBatch) -> &DrainPlan {
        self.plan_batch_inner(batch, false)
    }

    /// [`plan_batch`](Self::plan_batch) for the first batch of a new
    /// generation while the model still holds an earlier one's residency. A
    /// new generation comes from a new controller, which holds nothing
    /// resident: the drain starts from clean pools and no target, its pairs
    /// free to take any rect, with nothing reported evicted. The old
    /// entries turn non-resident over the drains that follow, a bounded
    /// slice a drain, and at once wherever a new pair's upload takes a rect
    /// one addresses; until then each samples its own texels, still in
    /// place. While any remain, no repack runs. The layers, the textures and
    /// any retiring generation stand, in both pools.
    pub fn plan_batch_from_empty(&mut self, batch: &LightmapDrainBatch) -> &DrainPlan {
        self.plan_batch_inner(batch, true)
    }

    /// [`plan_drain`](Self::plan_drain) for a new generation's first drain.
    #[cfg(test)]
    pub(super) fn plan_drain_from_empty(&mut self, request: DrainRequest<'_>) -> &DrainPlan {
        self.plan_drain_inner(request, true)
    }

    fn plan_batch_inner(&mut self, batch: &LightmapDrainBatch, from_empty: bool) -> &DrainPlan {
        let mut ready = std::mem::take(&mut self.scratch.ready);
        ready.clear();
        ready.extend(batch.ready.iter().map(|prepared| prepared.block));
        self.plan_drain_inner(
            DrainRequest {
                target_reset: batch.target_reset.as_deref(),
                target_set: &batch.target_set,
                target_remove: &batch.target_remove,
                ready: &ready,
                waiters: &batch.waiters,
                cut: &batch.cut,
                bounds: batch.bounds,
            },
            from_empty,
        );
        self.scratch.ready = ready;
        &self.plan
    }

    /// Plan one drain and apply it to the model.
    ///
    /// Frees blocks that left every target. Mandatory and visible pairs are
    /// never refused. When targets changed, every such target's items with no
    /// room reserve what is free in each pool. A pair lands whole: each half
    /// in its reserved room or anywhere in its pool's layers, evicting band
    /// blocks farthest lead first, then putting back each victim all of whose
    /// rects are still free. Failing that, each pool short of room repacks
    /// alone, in place, for its whole targeted demand: downward, then by
    /// compaction into any layer, once per demand. A demand past a pool
    /// repacks for its pairs alone, and failing that grows a new generation of
    /// that pool sized to the whole targeted mandatory and visible demand with
    /// the shared margin. A pair that needs growth of a pool still retiring,
    /// or a layer past the device limit, defers whole and grows nothing. Band
    /// pairs take what room is free, clear of reserved room, or are refused
    /// whole; they never repack or grow a pool. One with no lead, drawn for a
    /// planar mirror alone, may also evict band blocks that have one.
    ///
    /// Repacks copying more than [`repack_copies_per_drain`](crate::streaming_gpu_limits::StreamingGpuLimits::repack_copies_per_drain)
    /// across both pools spread across drains, a slice a drain. From the
    /// drain that plans them to the one that records their last slice the
    /// level is held ([`level_held`](Self::level_held)): that first drain
    /// defers every pair it does not seat, and each later one carries no
    /// target and no pair. A new generation's reset ends a spread.
    ///
    /// The first drain after a hold applies its target changes and frees,
    /// then seats the mandatory and visible pairs that waited, each alone,
    /// before room is held for changed targets and before the first try. A
    /// waiter that does not seat joins the first try, whose chain it gets
    /// before growth: a hold's deferral is never a jam. A band waiter takes
    /// its place in band order. Should a waiter seat and the first try then
    /// fail, the chain waits a drain: no repack moves a block whose texels
    /// this drain has yet to upload.
    ///
    /// A model planning its chains off the frame thread
    /// ([`plan_off_thread`](Self::plan_off_thread)) runs none of the repack
    /// and growth chain here: the drain whose first try fails defers its
    /// pairs, holds the level and asks for the chain
    /// ([`take_plan_request`](Self::take_plan_request)), and the first drain
    /// after the worker's result is offered lands it, its copies spreading
    /// as above. A growth that spreads asks for its generation and holds the
    /// level until a slice drain swaps it in. A level beside another sizes it
    /// first and may make it wait, unheld ([`GrowthHold`](super::GrowthHold)).
    /// A new generation's reset
    /// ([`plan_batch_from_empty`](Self::plan_batch_from_empty)) empties the
    /// pools at once and clears the old table entries a slice a drain.
    pub fn plan_drain(&mut self, request: DrainRequest<'_>) -> &DrainPlan {
        self.plan_drain_inner(request, false)
    }

    fn plan_drain_inner(&mut self, request: DrainRequest<'_>, from_empty: bool) -> &DrainPlan {
        self.drain += 1;
        self.settle_reset();
        self.journal.clear();
        self.reopen_at_start = self.reopen_log.len();
        self.settle_plan_state();
        self.clear_parked_compactions();
        self.clear_ended_spread();
        self.touched.clear();
        self.plan.clear();
        self.settle_growth_hold();
        self.swap_wait_at_start = self.swap_wait;
        self.report_landed_generations();
        let holds_last_drain = self.landing_hold.take_last_drain();
        self.steps = DrainSteps::default();
        self.budget_open = false;
        self.left = match request.bounds {
            DrainBounds::Left(left) => Some(left),
            DrainBounds::Play | DrainBounds::Lifted => None,
        };
        #[cfg(test)]
        {
            self.scratch.victims_built = false;
        }
        self.scratch.demand_changed = false;
        self.scratch.holding = false;
        self.scratch.chain_waits = false;
        self.scratch.spread_due = false;
        self.scratch.landing = false;
        self.scratch.reset_waits = false;
        self.scratch.spreading = false;
        self.scratch.room_due = PerPool::default();
        self.scratch.chain_asked = false;
        self.scratch.try_list.clear();

        if from_empty {
            // A new generation's reset ends a spreading repack: its old
            // generation keeps each entry where its last slice left it.
            if self.repack_spreading() {
                self.abandon_spread(self.reset_frees_whole());
            }
            // And drops a generation not yet live, its layers with it.
            self.drop_growths();
            self.landing_hold.forget();
            self.begin_reset_drain();
            // It drops any chain asked for: the worker stops at its next
            // cancel check, and nothing here waits on it. The drop is not
            // journaled: a cancel cannot be taken back, and a failed reset
            // batch is resent as a reset, which would drop the chain again.
            if self.plan_out() {
                self.drop_plan();
            }
        } else if holds_last_drain || self.level_held() {
            self.plan_held_drain(request);
            return &self.plan;
        }
        // A growth that copies unheld takes its slice ahead of the pairs, so
        // one placed below knows whether its layer's copy was asked for.
        self.slice_growths();
        self.drop_abandoned_shrink();
        self.apply_targets_timed(request);
        self.lift_growth_caps();
        self.check_sized_growths();
        self.classify_ready(request.ready, request.waiters, request.cut);
        // The budget starts at the first budgeted step: target changes and
        // sorting are the drain's fixed work.
        self.open_budget(request.bounds);
        // While a reset's old entries remain, clearing goes first, so pairs
        // that spend the clock cannot hold the spread to one entry a drain.
        // The clock still stops it. The spread reads as running for the
        // whole drain, even once clearing empties it: the first try asks no
        // chain and runs no repack here.
        self.scratch.spreading = self.reset_spreading();
        if self.scratch.spreading {
            self.timed(DrainStep::ResetClearing, Self::clear_old_entries);
        }
        self.timed(DrainStep::Waiters, Self::seat_waiters);
        if self.scratch.demand_changed {
            self.timed(DrainStep::RoomHolding, Self::demand_reopen);
        }
        match self.step_order {
            StepOrder::PairsFirst => {
                self.timed(DrainStep::Placement, Self::first_try);
                self.timed(DrainStep::RoomHolding, Self::room_holding);
                self.timed(DrainStep::Placement, Self::place_band);
            }
            StepOrder::RoomFirst => {
                self.timed(DrainStep::RoomHolding, Self::room_holding);
                self.timed(DrainStep::Placement, |model| {
                    model.first_try();
                    model.place_band();
                });
            }
        }
        self.count_swap_wait();
        self.drop_unneeded_growths();
        self.begin_asked_resize();
        self.finish();
        &self.plan
    }

    /// Room for the changed targets, when the drain changed demand; for each
    /// pool a growth asked room of; and for targets an earlier drain's budget
    /// left untried. A drain whose first try asked for a chain leaves the
    /// changed targets to it: the chain packs the whole targeted demand from
    /// the pools as the try left them, on the worker or in the drain alike.
    fn room_holding(&mut self) {
        let changed = self.scratch.demand_changed && !self.scratch.chain_asked;
        for kind in PoolKind::ALL {
            if changed || self.scratch.room_due[kind] || self.room_left[kind] {
                self.hold_room_for_changed(kind);
            }
        }
    }

    /// The from-empty reset: the pools and targets emptied in work
    /// proportional to the layers, the old entries left for the spread; or,
    /// as the test reference, every block freed now.
    fn begin_reset_drain(&mut self) {
        #[cfg(test)]
        if self.whole_reset {
            // The reference takes the reopen log at the same barrier. Like
            // the device-limit gate, the log is not restored on abort.
            use super::demand_pass::ReopenEntry;
            let taken = self.reopen_log.replace(Vec::new());
            debug_assert!(
                matches!(taken.last(), None | Some(ReopenEntry::Mark)),
                "a reopen log at a drain's start ends with a mark: {:?}",
                taken.last()
            );
            let marked = taken.last() == Some(&ReopenEntry::Mark);
            self.forget_residency_whole();
            self.reopen_at_reset(marked);
            return;
        }
        self.begin_reset();
    }

    /// Whether a reset frees every block in its drain: the test reference.
    #[cfg(test)]
    fn reset_frees_whole(&self) -> bool {
        self.whole_reset
    }

    #[cfg(not(test))]
    fn reset_frees_whole(&self) -> bool {
        false
    }

    /// Apply the request's target changes, and the frees of blocks that
    /// leave every target. A reset untargets the targeted blocks it does not
    /// name, ascending, among its own: work in the targets held and sent,
    /// never every block.
    pub(super) fn apply_targets(&mut self, request: DrainRequest<'_>) {
        if let Some(reset) = request.target_reset {
            #[cfg(test)]
            if self.whole_reset {
                let mut next = reset.iter().peekable();
                for block in 0..self.block_count() {
                    let target = next.next_if(|t| t.block == block).map(to_target);
                    self.set_target(block, target);
                }
                return self.apply_deltas(request);
            }
            let mut untargeted = std::mem::take(&mut self.scratch.untargeted);
            untargeted.clear();
            untargeted.extend(
                self.targets
                    .targeted()
                    .iter()
                    .filter(|&&block| reset.binary_search_by_key(&block, |t| t.block).is_err()),
            );
            untargeted.sort_unstable();
            super::reset_spread::count_reset_targets(untargeted.len() + reset.len());
            let mut next = untargeted.iter().copied().peekable();
            for t in reset {
                while let Some(block) = next.next_if(|&block| block < t.block) {
                    self.set_target(block, None);
                }
                self.set_target(t.block, Some(to_target(t)));
            }
            for block in next {
                self.set_target(block, None);
            }
            self.scratch.untargeted = untargeted;
        }
        self.apply_deltas(request);
    }

    /// Every unit the batch carries, whatever the drain's clock: removes
    /// first, as the controller's slices order them, then sets.
    fn apply_deltas(&mut self, request: DrainRequest<'_>) {
        for &block in request.target_remove {
            self.set_target(block, None);
        }
        for t in request.target_set {
            self.set_target(t.block, Some(to_target(t)));
        }
    }

    /// A ready pair no longer targeted is turned away whole.
    fn refuse_untargeted(&mut self, block: u32) {
        let short = PerPool {
            lightmap: true,
            mask: self.has_half_in(PoolKind::Mask, block),
        };
        self.plan.refused.push(LightmapRefusal { block, short });
    }

    /// Sort the drain's pairs: refused untargeted, installed already resident,
    /// band, waiting (mandatory and visible pairs that waited a hold), cut
    /// (those the budget cut in an earlier drain, in the controller's order)
    /// and the first try's (the rest of the mandatory and visible). Every
    /// waiter, band ones included, is marked exempt from the budget.
    fn classify_ready(&mut self, ready: &[u32], waiters: &[u32], cut: &[u32]) {
        let mut never_refused = std::mem::take(&mut self.scratch.never_refused);
        let mut band = std::mem::take(&mut self.scratch.band_ready);
        let mut waiting = std::mem::take(&mut self.scratch.waiting);
        let mut cut_list = std::mem::take(&mut self.scratch.cut);
        never_refused.clear();
        band.clear();
        waiting.clear();
        cut_list.clear();
        for &block in ready {
            let is_waiter = waiters.binary_search(&block).is_ok();
            if is_waiter {
                self.exempt_stamp[block as usize] = self.drain;
            }
            match self.target(block) {
                None => self.refuse_untargeted(block),
                Some(_) if self.is_resident(block) => self.plan.installed.push(block),
                Some(target) if target.is_band() => band.push(block),
                // Taken in the controller's order, below.
                Some(_) if cut.contains(&block) => {}
                Some(_) => {
                    self.pair_stamp[block as usize] = self.drain;
                    match is_waiter {
                        true => waiting.push(block),
                        false => never_refused.push(block),
                    }
                }
            }
        }
        for &block in cut {
            if self
                .target(block)
                .is_some_and(|target| !target.is_band() && !self.is_resident(block))
            {
                self.pair_stamp[block as usize] = self.drain;
                cut_list.push(block);
            }
        }
        // Tallest first, as shelf packing prefers (the dry run's order).
        self.sort_tallest_first(PoolKind::Lightmap, &mut never_refused);
        self.sort_tallest_first(PoolKind::Lightmap, &mut waiting);
        band.sort_unstable_by_key(|&block| (self.target(block).map_or(0, |t| t.lead), block));
        self.scratch.never_refused = never_refused;
        self.scratch.band_ready = band;
        self.scratch.waiting = waiting;
        self.scratch.cut = cut_list;
    }

    /// The mandatory and visible pairs that waited a hold seat first, each
    /// alone, evicting band blocks as a first try does. One that does not
    /// seat joins the first try, ahead of every pair the budget may cut. No
    /// waiter is cut; each spends the budget.
    fn seat_waiters(&mut self) {
        let waiting = std::mem::take(&mut self.scratch.waiting);
        let mut seated = std::mem::take(&mut self.scratch.seated_waiters);
        let mut unseated = std::mem::take(&mut self.scratch.unseated_waiters);
        seated.clear();
        unseated.clear();
        for &block in &waiting {
            self.take_exempt_unit(LightmapBudgetStep::Waiters);
            // A waiter that does not seat leaves nothing behind: no half
            // placed, no band block evicted for it.
            let checkpoint = self.journal.len();
            if self.place_without_growth(block, None) {
                seated.push(block);
            } else {
                self.rollback_to(checkpoint);
                unseated.push(block);
            }
        }
        self.scratch.waiting = waiting;
        self.scratch.seated_waiters = seated;
        self.scratch.unseated_waiters = unseated;
    }

    /// These pairs were deferred last drain, or by the chain that landed
    /// before a hold that ended last drain and made no room, and nothing has
    /// made room since, so every repack would fail as it did then. A jam
    /// behind a retiring generation or the device limit costs a drain no
    /// repack and no reservation work.
    pub(super) fn pairs_failed_last_drain(&self, list: &[u32]) -> bool {
        let last = self.drain - 1;
        let state = &self.plan_state;
        let held_jam = state.jam_through == last;
        !self.scratch.demand_changed
            && list.iter().all(|&block| {
                let stamp = self.deferred_stamp[block as usize];
                stamp == last || (held_jam && stamp == state.jam_landing)
            })
    }

    /// Whole demand first, downward and then by compaction, so what repacks
    /// here does not repack again as the demand's pairs arrive. Past the pool,
    /// the drain's pairs still repack rather than grow. Each pool repacks on
    /// its own items alone: `list`'s items take reserved room, and the pairs
    /// land whole once every pool has had its turn.
    pub(super) fn repack_for(&mut self, kind: PoolKind, list: &[u32]) -> Option<RepackKind> {
        let mut pending = std::mem::take(&mut self.scratch.repack_pending);
        pending.clear();
        for &block in list {
            pending.extend(
                self.halves(block)
                    .filter(|&(half, _)| half == kind)
                    .map(|(_, item)| item),
            );
        }
        let repack = self.repack_with(kind, &pending);
        self.scratch.repack_pending = pending;
        repack
    }

    fn repack_with(&mut self, kind: PoolKind, pending: &[u32]) -> Option<RepackKind> {
        if !self.pools[kind].room.compaction_spent {
            if self.repack_downward(kind, pending, RepackScope::WholeDemand) {
                return Some(RepackKind::Downward);
            }
            if let Some(stats) = self.compact(kind, pending) {
                return Some(RepackKind::Compaction(stats));
            }
        }
        self.repack_downward(kind, pending, RepackScope::DrainPairs)
            .then_some(RepackKind::Downward)
    }

    pub(super) fn finish(&mut self) {
        let lists = [
            &self.scratch.seated_waiters,
            &self.scratch.try_list,
            &self.scratch.band_ready,
        ];
        for list in lists {
            for &block in list {
                let Some(placement) = self.placement(block) else {
                    continue;
                };
                let (width, height) = self.demand.extents()[block as usize];
                self.plan.uploads.push(BlockUpload {
                    block,
                    placement,
                    planes: [
                        self.plane_placement(block, 0),
                        self.plane_placement(block, 1),
                    ],
                    width,
                    height,
                    plane_extents: self.demand.mask_extents(block),
                });
                self.plan.installed.push(block);
            }
        }
        self.rebuild_second_writes();
        self.copy_shrink();
        self.plan.awaiting_swap.sort_unstable();
        for at in 0..self.touched.len() {
            let touched = self.touched[at];
            if let Some(reason) = touched.reason
                && !touched.forgotten()
                && touched.start[0].is_some()
                && !self.is_resident(touched.block)
            {
                self.plan.evicted.push(PlannedEviction {
                    block: touched.block,
                    reason,
                });
            }
            let held = self.held_halves(touched.block);
            for (half, &holds) in held.iter().enumerate() {
                let (kind, item) = half_at(touched.block, half);
                if holds && !touched.held_at_start[half] {
                    self.plan.pools[kind].room_reserved.push(item);
                } else if touched.held_at_start[half] && !holds {
                    self.plan.pools[kind].room_returned.push(item);
                }
            }
        }
        // A pair a spread held back, or one waiting for the next drain's
        // chain or for a reset's old entries to clear, did not fail: a later
        // drain repacks for it again if it must. Nor did one waiting for a
        // swap: the swap is what makes its room.
        if !self.scratch.holding && !self.scratch.chain_waits && !self.scratch.reset_waits {
            for &block in &self.plan.deferred {
                if self.plan.awaiting_swap.binary_search(&block).is_err() {
                    self.deferred_stamp[block as usize] = self.drain;
                }
            }
        }
        for kind in PoolKind::ALL {
            // A compaction already planned its copies, before it could commit.
            // A landed chain's copies came scheduled from the worker.
            if self.plan.pools[kind].repack == Some(RepackKind::Downward) && !self.scratch.landing {
                let scheduled = self.schedule_repack_copies(kind);
                debug_assert!(
                    scheduled,
                    "the frame thread checks no cancel, so its copy scheduling always finishes"
                );
            }
            let plan = &mut self.plan.pools[kind];
            plan.room_reserved.sort_unstable();
            plan.room_returned.sort_unstable();
        }
        if self.scratch.spread_due {
            self.begin_spread();
        }
        debug_assert!(
            !self.reset_spreading()
                || PoolKind::ALL
                    .iter()
                    .all(|&k| self.plan.pools[k].copies.is_empty()),
            "no copy runs while a reset's old entries remain"
        );
        self.timed(DrainStep::ResetClearing, Self::force_old_entries);
        self.rebuild_table_writes();
        // Clearing that went first stopped at the clock, its ceiling or the
        // last old entry, so here it can only pass over entries the drain
        // writes. It may have cleared an entry the drain's pairs now write:
        // that write goes out alone.
        self.drop_written_clears();
        self.timed(DrainStep::ResetClearing, Self::clear_old_entries);
        self.close_budget();
        self.plan.installed.sort_unstable();
        self.plan.band_cut.sort_unstable();
        self.plan.refused.sort_unstable_by_key(|r| r.block);
        self.plan.deferred.sort_unstable();
        self.plan
            .evicted
            .sort_unstable_by_key(|eviction| eviction.block);
        let last_slice = PoolKind::ALL.iter().any(|&kind| {
            let slice = self.plan.pools[kind].shrink_slice.as_ref();
            slice.is_some_and(|slice| slice.swap)
        });
        if last_slice && !self.landing_hold.later {
            self.swap_shrink_in_drain();
        }
        self.plan.report = self.report(self.plan.repacked(), self.plan.grew());
    }
}

/// The model's target for a controller's.
fn to_target(t: &LightmapTarget) -> Target {
    Target {
        class: t.class,
        lead: t.lead,
    }
}
