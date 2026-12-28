// The planning worker's side of a chain: the scratch model it builds from a request, the chain it runs there, and its cancel checks.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use postretro_level_format::lightmap_pool::{PerPool, PoolDemand, PoolKind};

use super::LightmapPoolModel;
use super::pool_state::PoolState;
use super::shared::Shared;
use super::targets::Targets;
use super::worker_plan::{PlanRequest, PlanWork, PlannedChain};

// This thread's pool copies (the worker's scratch pools) and cancel checks,
// for the proofs that a request drain copies nothing and that a cancelled
// worker stops at its next check.
#[cfg(test)]
thread_local!(static WORKER_WORK: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) });

#[cfg(test)]
pub(super) fn count_pool_copy() {
    WORKER_WORK.with(|work| {
        let [copies, checks] = work.get();
        work.set([copies + 1, checks]);
    });
}

/// Pool copies and cancel checks this thread has made, for tests.
#[cfg(test)]
pub(super) fn worker_work() -> [u64; 2] {
    WORKER_WORK.with(std::cell::Cell::get)
}

/// Whether the shelf allocator's refusal under `cancel` was the cancel's: a
/// walk stopped at a check that found the flag set refuses as a free,
/// restore or claim that cannot land does. Reads the flag without counting a
/// check.
pub(super) fn refused_by_cancel(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire))
}

impl PlanRequest {
    /// Run the chain. `None` when the request was dropped: the worker stops at
    /// the first cancel check after the flag, and the result never exists.
    /// Every lent reference is let go before this returns.
    pub fn run(self) -> Option<PlannedChain> {
        let Self {
            id,
            demand,
            targets,
            pools,
            reopen_log,
            work,
            retiring,
            spread_growth,
            growth_hold,
            cancel,
            #[cfg(test)]
            settings,
        } = self;
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let scratch_pools = PerPool {
            lightmap: pools.lightmap.worker_copy(),
            mask: pools.mask.worker_copy(),
        };
        drop(pools);
        let mut model = LightmapPoolModel::scratch(demand, targets, scratch_pools, retiring);
        model.plan_state.cancel = Some(Arc::clone(&cancel));
        model.growth_spread.on = spread_growth;
        model.growth_spread.hold = growth_hold;
        #[cfg(test)]
        {
            model.growth_sizing = settings.growth_sizing;
            model.downward_only = settings.downward_only;
        }
        let (pairs, short) = match work {
            PlanWork::Shrink { kind, to_layers } => {
                // A layout is no repack: the log stays the next chain's.
                drop(reopen_log);
                let layout = model.lay_out_shrink(kind, to_layers)?;
                return (!model.cancelled()).then(|| PlannedChain::of_shrink(id, layout));
            }
            PlanWork::Chain { pairs, short } => (pairs, short),
        };
        model.reopen_latched(&reopen_log);
        drop(reopen_log);
        model.run_chain(&pairs, short);
        if model.cancelled() {
            return None;
        }
        Some(model.into_chain(id))
    }
}

impl LightmapPoolModel {
    /// Whether the worker's request was dropped. Counted under test, for the
    /// cancel interval.
    pub(super) fn cancelled(&self) -> bool {
        let Some(cancel) = &self.plan_state.cancel else {
            return false;
        };
        #[cfg(test)]
        cancel_interval::check(cancel);
        cancel.load(Ordering::Acquire)
    }

    /// [`cancelled`](Self::cancelled), checked before one step of a walk
    /// outside the copy order and the shelf allocator: an item a walk reads
    /// into a list, a room returned, an item a merge places, a pair whose
    /// seats become held room, or a touched block, move or copy the copy
    /// scheduling reads. Under test, the check is counted as a step check,
    /// and a step that runs as a unit.
    pub(super) fn cancelled_before_step(&self) -> bool {
        #[cfg(test)]
        cancel_interval::step_check_begins();
        let stop = self.cancelled();
        #[cfg(test)]
        cancel_interval::step_check_ends(stop);
        stop
    }

    /// Sort `items` by `key`. On a worker, a bottom-up merge sort with a
    /// cancel check before each item placed: one sort call's work grows with
    /// its input, so none may run between two checks. On the frame thread,
    /// with no cancel to check, the in-place sort the pass always ran, which
    /// allocates nothing. Every caller's key is unique per item, so both give
    /// the one order. False, `items` holding the same items in no useful
    /// order, when the request was dropped part-way.
    pub(super) fn sort_checked<T: Copy, K: Ord>(
        &self,
        items: &mut Vec<T>,
        key: impl Fn(T) -> K,
    ) -> bool {
        if self.plan_state.cancel.is_none() {
            items.sort_unstable_by_key(|&item| key(item));
            return true;
        }
        let len = items.len();
        let mut from = std::mem::take(items);
        let mut into = Vec::with_capacity(len);
        let mut sorted = true;
        let mut run = 1;
        'passes: while run < len {
            into.clear();
            for start in (0..len).step_by(2 * run) {
                let (mid, end) = ((start + run).min(len), (start + 2 * run).min(len));
                let (mut a, mut b) = (start, mid);
                while a < mid || b < end {
                    if self.cancelled_before_step() {
                        sorted = false;
                        break 'passes;
                    }
                    if b == end || (a < mid && key(from[a]) <= key(from[b])) {
                        into.push(from[a]);
                        a += 1;
                    } else {
                        into.push(from[b]);
                        b += 1;
                    }
                }
            }
            std::mem::swap(&mut from, &mut into);
            run *= 2;
        }
        *items = from;
        sorted
    }

    /// The worker's chain on its scratch model: each short pool's repack in
    /// pool order, then placement with growth for the pairs, with no copy
    /// bound; then the pairs' seats become held room, since their texels
    /// stay with the controller until the hold ends. A dropped request
    /// returns at its next check, a pair at a time through the seats held
    /// and a step at a time through the copy scheduling, its scratch model
    /// part changed and never landed.
    fn run_chain(&mut self, pairs: &[u32], short: PerPool<bool>) {
        self.drain = 1;
        for &block in pairs {
            self.pair_stamp[block as usize] = self.drain;
        }
        for kind in PoolKind::ALL {
            if short[kind] && !self.cancelled() {
                self.plan.pools[kind].repack = self.repack_for(kind, pairs);
            }
        }
        if self.cancelled() {
            return;
        }
        self.place_with_growth(pairs);
        if self.sizes_growth_apart() {
            self.shelve_growths(pairs);
        }
        for kind in PoolKind::ALL {
            if self.plan.pools[kind].growth.is_some() && !self.cancelled() {
                self.hold_room_for_demand(kind);
            }
        }
        for &block in pairs {
            if self.cancelled_before_step() {
                return;
            }
            if self.is_resident(block) {
                self.hold_seats(block);
            }
        }
        for kind in PoolKind::ALL {
            if self.plan.pools[kind].repack == Some(super::RepackKind::Downward)
                && !self.schedule_repack_copies(kind)
            {
                return;
            }
        }
        self.size_jams();
    }

    /// The growth each pool would take for the pairs the chain deferred,
    /// behind a retiring generation or at the device limit: a growth after
    /// that jam takes it, so the frame thread packs no demand.
    fn size_jams(&mut self) {
        if self.plan.deferred.is_empty() {
            return;
        }
        for kind in PoolKind::ALL {
            if self.cancelled() {
                return;
            }
            let pool = &self.plan.pools[kind];
            self.plan_state.chain_size[kind] = match pool.growth {
                Some(growth) => Some(growth.to_layers),
                None if self.retiring[kind] || pool.device_limited => {
                    Some(self.growth_reserve_layers(kind, 0))
                }
                None => None,
            };
        }
    }

    /// A seated pair's places become its held room: the allocator keeps
    /// them, and nothing is resident until the pair's upload.
    fn hold_seats(&mut self, block: u32) {
        for (kind, item) in self.halves(block) {
            let pool = &mut self.pools[kind];
            let slot = pool.detach(item);
            pool.hold_room(item, slot);
        }
    }

    fn into_chain(self, id: u64) -> PlannedChain {
        let LightmapPoolModel {
            pools,
            touched,
            mut plan,
            plan_state,
            ..
        } = self;
        let pools = Arc::try_unwrap(pools.into_arc()).expect("a scratch model lends nothing");
        PlannedChain {
            id,
            pools: Some(pools),
            touched,
            plans: std::mem::take(&mut plan.pools),
            deferred: std::mem::take(&mut plan.deferred),
            sizes: plan_state.chain_size,
            shrink: None,
        }
    }

    /// A model over the worker's scratch pools and the request's lent
    /// demand and targets, which the chain only reads.
    fn scratch(
        demand: Arc<PoolDemand>,
        targets: Arc<Targets>,
        pools: PerPool<PoolState>,
        retiring: PerPool<bool>,
    ) -> Self {
        let count = demand.block_count();
        let mut model = Self::from_parts(
            Shared::from_arc(demand),
            Shared::from_arc(targets),
            Shared::new(pools),
        );
        model.retiring = retiring;
        debug_assert_eq!(model.pair_stamp.len(), count);
        model
    }
}

/// The counted cancel interval: planner work units between one cancel check
/// and the next. A unit is a rect-overlap test, free-space probe, grid index
/// entry, occupancy word, block measured or target layer queued, or candidate
/// row of the copy order; a layer, shelf or span the shelf allocator
/// examines, each behind the allocator's own check; or a step of a walk
/// outside both: an item a walk reads into a list, a room returned, an item a
/// merge sort places, a pair whose seats become held room, or a touched
/// block, move or copy the copy scheduling reads.
#[cfg(test)]
pub(super) mod cancel_interval {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};

    thread_local! {
        /// Units at the last check, and the most between two checks.
        static UNITS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
        /// Trip the flag at this check, counted from the first.
        static TRIP_AT: Cell<Option<u64>> = const { Cell::new(None) };
        /// Units when the flag was tripped.
        static TRIPPED: Cell<u64> = const { Cell::new(0) };
        /// Steps of walks outside the copy order and the shelf allocator.
        static STEPS: Cell<u64> = const { Cell::new(0) };
        /// Checks before such a step, whether one is running, and both as
        /// they stood when the flag was tripped.
        static STEP_CHECKS: Cell<u64> = const { Cell::new(0) };
        static IN_STEP_CHECK: Cell<bool> = const { Cell::new(false) };
        static TRIPPED_STEP_CHECKS: Cell<(u64, bool)> = const { Cell::new((0, false)) };
    }

    fn units() -> u64 {
        let [overlaps, probes, index, rows] = super::super::copy_order::WORK.with(Cell::get);
        overlaps
            + probes
            + index
            + rows
            + postretro_level_format::lightmap_pool::work_counters::read()
            + STEPS.with(Cell::get)
    }

    /// A walk outside the copy order and the shelf allocator checks before
    /// its next step.
    pub(in super::super) fn step_check_begins() {
        STEP_CHECKS.with(|checks| checks.set(checks.get() + 1));
        IN_STEP_CHECK.with(|cell| cell.set(true));
    }

    /// That check returned: a step that runs is a unit.
    pub(in super::super) fn step_check_ends(stop: bool) {
        IN_STEP_CHECK.with(|cell| cell.set(false));
        if !stop {
            STEPS.with(|steps| steps.set(steps.get() + 1));
        }
    }

    pub(in super::super) fn check(cancel: &AtomicBool) {
        super::WORKER_WORK.with(|work| {
            let [copies, checks] = work.get();
            work.set([copies, checks + 1]);
            if TRIP_AT.with(Cell::get) == Some(checks + 1) {
                cancel.store(true, Ordering::Release);
                TRIPPED.with(|cell| cell.set(units()));
                let step_checks = (STEP_CHECKS.with(Cell::get), IN_STEP_CHECK.with(Cell::get));
                TRIPPED_STEP_CHECKS.with(|cell| cell.set(step_checks));
            }
        });
        let now = units();
        UNITS.with(|cell| {
            let (last, most) = cell.get();
            cell.set((now, most.max(now - last)));
        });
    }

    /// Start counting: the next chain's checks from here, the shelf
    /// allocator's among them.
    pub(in super::super) fn start(trip_at: Option<u64>) {
        postretro_level_format::lightmap_pool::work_counters::on_cancel_check(Some(check));
        let checks = super::WORKER_WORK.with(Cell::get)[1];
        TRIP_AT.with(|cell| cell.set(trip_at.map(|at| checks + at)));
        UNITS.with(|cell| cell.set((units(), 0)));
    }

    /// The most units between two checks since `start`, the stretch after
    /// the last check included.
    pub(in super::super) fn most() -> u64 {
        let (last, most) = UNITS.with(Cell::get);
        most.max(units() - last)
    }

    /// Units since the flag was tripped.
    pub(in super::super) fn after_trip() -> u64 {
        units() - TRIPPED.with(Cell::get)
    }

    /// Units since the last check.
    pub(in super::super) fn since_last() -> u64 {
        units() - UNITS.with(Cell::get).0
    }

    /// Step checks since the flag was tripped, the tripping check not among
    /// them: each a walk that stepped on, or began, past the flag.
    pub(in super::super) fn step_checks_after_trip() -> u64 {
        STEP_CHECKS.with(Cell::get) - TRIPPED_STEP_CHECKS.with(Cell::get).0
    }

    /// Whether the check that tripped the flag stood before a walk's step.
    pub(in super::super) fn tripped_at_step() -> bool {
        TRIPPED_STEP_CHECKS.with(Cell::get).1
    }
}
