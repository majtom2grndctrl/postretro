// The planning worker's side of a chain: the scratch model it builds from a request, the chain it runs there, and its cancel checks.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use std::sync::Arc;
use std::sync::atomic::Ordering;

use postretro_level_format::lightmap_pool::{PerPool, PoolDemand, PoolKind};

use super::LightmapPoolModel;
use super::pool_state::PoolState;
use super::shared::Shared;
use super::targets::Targets;
use super::worker_plan::{PlanRequest, PlannedChain};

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
            pairs,
            short,
            retiring,
            spread_growth,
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
        #[cfg(test)]
        {
            model.growth_sizing = settings.growth_sizing;
            model.downward_only = settings.downward_only;
        }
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

    /// The worker's chain on its scratch model: each short pool's repack in
    /// pool order, then placement with growth for the pairs, with no copy
    /// bound; then the pairs' seats become held room, since their texels
    /// stay with the controller until the hold ends.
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
        for kind in PoolKind::ALL {
            if self.plan.pools[kind].growth.is_some() && !self.cancelled() {
                self.hold_room_for_demand(kind);
            }
        }
        for &block in pairs {
            if self.is_resident(block) {
                self.hold_seats(block);
            }
        }
        for kind in PoolKind::ALL {
            if self.plan.pools[kind].repack == Some(super::RepackKind::Downward) {
                self.schedule_repack_copies(kind);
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
/// entry or occupancy word, or candidate row of the copy order, or a shelf or
/// span the shelf allocator examines.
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
    }

    fn units() -> u64 {
        let [overlaps, probes, index, rows] = super::super::copy_order::WORK.with(Cell::get);
        overlaps
            + probes
            + index
            + rows
            + postretro_level_format::lightmap_pool::work_counters::read()
    }

    pub(in super::super) fn check(cancel: &AtomicBool) {
        super::WORKER_WORK.with(|work| {
            let [copies, checks] = work.get();
            work.set([copies, checks + 1]);
            if TRIP_AT.with(Cell::get) == Some(checks + 1) {
                cancel.store(true, Ordering::Release);
                TRIPPED.with(|cell| cell.set(units()));
            }
        });
        let now = units();
        UNITS.with(|cell| {
            let (last, most) = cell.get();
            cell.set((now, most.max(now - last)));
        });
    }

    /// Start counting: the next chain's checks from here.
    pub(in super::super) fn start(trip_at: Option<u64>) {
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
}
