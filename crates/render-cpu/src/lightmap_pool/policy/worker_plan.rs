// The repack chain off the frame thread: the request a drain hands out, the chain the planning worker runs on its own scratch model, and the drain that lands it.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// A drain whose first try needs a repack or a growth plans none of it. It
// defers its pairs, holds the level, and builds a request the caller hands the
// worker once nothing can fail the drain. The request lends the worker the
// pools, targets and demand by reference count: nothing on the frame thread
// copies a pool, and nothing writes one while the level holds. The worker
// copies the pools into a scratch model, runs the in-drain planner's chain there (each
// short pool's repack in pool order, then placement with growth, with no copy
// bound), turns the pairs' seats into held room, and returns the scratch pools
// with the chain's plan. The first drain after the result is offered swaps
// those pools in, adopts the chain's touched blocks, and finishes as the
// chain's own drain would have: evictions, table writes, held room, copies
// (spread past the bound) and growth. The pairs ride the first batch after the
// hold as waiters and seat in the held room.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use postretro_level_format::lightmap_pool::{PerPool, PoolDemand, PoolKind};

use super::demand_pass::ReopenEntry;
use super::journal::Touched;
use super::plan::PoolPlan;
use super::pool_state::PoolState;
use super::shrink_layout::ShrinkLayout;
use super::targets::Targets;
use super::{JournalOp, LightmapPoolModel, Target};

/// Something the model let go of that a planning worker may have read, or
/// that is as large as a pool: the caller drops it off the frame thread.
pub struct RetiredPlanState {
    _held: Box<dyn Any + Send + Sync>,
}

impl std::fmt::Debug for RetiredPlanState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RetiredPlanState")
    }
}

impl RetiredPlanState {
    fn new(held: impl Any + Send + Sync) -> Self {
        Self {
            _held: Box::new(held),
        }
    }
}

impl PlanState {
    /// Whether the plan offered and not landed is a shrink's layout.
    pub(super) fn offers_shrink(&self) -> bool {
        self.offered_layout().is_some()
    }

    /// The shrink's layout offered and not landed.
    pub(super) fn offered_layout(&self) -> Option<&ShrinkLayout> {
        self.ready.as_ref()?.shrink.as_ref()
    }

    pub(super) fn offered_layout_mut(&mut self) -> &mut ShrinkLayout {
        let ready = self.ready.as_mut();
        let layout = ready.and_then(|chain| chain.shrink.as_mut());
        layout.expect("a layout is offered")
    }

    pub(super) fn take_offered(&mut self) -> Box<PlannedChain> {
        self.counts.landed += 1;
        self.ready.take().expect("a plan was offered")
    }

    /// The landing drain failed: its plan is offered again.
    pub(super) fn untake_offered(&mut self, chain: Box<PlannedChain>) {
        self.counts.landed -= 1;
        self.ready = Some(chain);
    }

    /// Hand `held`, which a dropped request may still read, to the caller's
    /// drop off the frame thread.
    pub(super) fn retire(&mut self, held: impl Any + Send + Sync) {
        self.retired.push(RetiredPlanState::new(held));
    }
}

/// What a drain asks the planning worker to plan.
#[derive(Debug)]
pub(super) enum PlanWork {
    /// Room for `pairs`, which failed their first try: a repack of each
    /// `short` pool, then growth.
    Chain {
        pairs: Vec<u32>,
        short: PerPool<bool>,
    },
    /// `kind`'s residents in `to_layers`, for a shrink.
    Shrink { kind: PoolKind, to_layers: u32 },
}

/// The chain or layout a drain asks for: the pools and pairs it read, lent and
/// not copied. Run it on the planning worker with [`run`](Self::run).
pub struct PlanRequest {
    pub(super) id: u64,
    pub(super) demand: Arc<PoolDemand>,
    pub(super) targets: Arc<Targets>,
    pub(super) pools: Arc<PerPool<PoolState>>,
    /// The changed drains since a pool's compaction was spent: the chain's
    /// head reopens it if any of their demands packs.
    pub(super) reopen_log: Arc<Vec<ReopenEntry>>,
    pub(super) work: PlanWork,
    pub(super) retiring: PerPool<bool>,
    /// The model spreads growth: a growing pool's copies stage through its
    /// live spare.
    pub(super) spread_growth: bool,
    /// What holds the level while a pool grows: a growth sized apart comes
    /// back with its seats past the live layers given up.
    pub(super) growth_hold: super::GrowthHold,
    pub(super) cancel: Arc<AtomicBool>,
    #[cfg(test)]
    pub(super) settings: TestSettings,
}

impl std::fmt::Debug for PlanRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanRequest")
            .field("id", &self.id)
            .field("work", &self.work)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(super) struct TestSettings {
    pub(super) growth_sizing: super::growth::GrowthSizing,
    pub(super) downward_only: bool,
}

/// What the worker planned for one request: its scratch pools after the
/// chain, and the chain's part of a drain plan.
pub struct PlannedChain {
    pub(super) id: u64,
    pub(super) pools: Option<PerPool<PoolState>>,
    pub(super) touched: Vec<Touched>,
    pub(super) plans: PerPool<PoolPlan>,
    /// Pairs the chain could not seat even with growth: behind a retiring
    /// generation or at the device limit.
    pub(super) deferred: Vec<u32>,
    /// Per pool, the growth size the chain returned when it deferred pairs:
    /// what a growth after that jam takes, never packing on the frame
    /// thread.
    pub(super) sizes: PerPool<Option<u32>>,
    /// A shrink's layout, in place of a chain.
    pub(super) shrink: Option<ShrinkLayout>,
}

impl std::fmt::Debug for PlannedChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlannedChain")
            .field("id", &self.id)
            .field("touched", &self.touched.len())
            .field("deferred", &self.deferred)
            .field("shrink", &self.shrink.is_some())
            .finish_non_exhaustive()
    }
}

impl PlannedChain {
    pub(super) fn of_shrink(id: u64, layout: ShrinkLayout) -> Self {
        Self {
            id,
            pools: None,
            touched: Vec::new(),
            plans: PerPool::default(),
            deferred: Vec::new(),
            sizes: PerPool::default(),
            shrink: Some(layout),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// Hand a result that will not land to the caller's drop.
    pub fn retire(self) -> RetiredPlanState {
        RetiredPlanState::new(self)
    }
}

/// A request's cancel flag, which the frame thread sets when it drops the
/// request: the worker stops at its next check and its result is discarded.
#[derive(Debug, Clone)]
pub struct PlanCancel(Arc<AtomicBool>);

impl PlanCancel {
    /// Drop the request: its worker stops at the next check.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl PlanRequest {
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The pairs its chain is for, and the pools to repack.
    #[cfg(test)]
    pub(super) fn chain(&self) -> (&[u32], PerPool<bool>) {
        match &self.work {
            PlanWork::Chain { pairs, short } => (pairs, *short),
            PlanWork::Shrink { .. } => panic!("the request is for a shrink"),
        }
    }

    /// The flag the frame thread sets when it drops this request.
    pub fn cancel_flag(&self) -> PlanCancel {
        PlanCancel(Arc::clone(&self.cancel))
    }
}

/// Where a level's chain stands between the drain that asks for it and the
/// drain that lands it.
#[derive(Debug, Default)]
pub(super) struct PlanState {
    /// The model plans its chains on the worker; otherwise, as the level
    /// compiler's dry run, the harnesses and the equivalence reference do, in
    /// the drain.
    pub(super) off_thread: bool,
    next_id: u64,
    /// The request this drain built, handed out once nothing can fail it.
    pending: Option<PlanWork>,
    /// The last request built was for a shrink's layout. Read while a plan is
    /// out.
    pub(super) lays_out: bool,
    /// The request out on the worker, and its cancel flag.
    out: Option<(u64, Arc<AtomicBool>)>,
    /// Its result, offered and not yet landed.
    ready: Option<Box<PlannedChain>>,
    /// The chain this drain landed and the pools it replaced, kept so the
    /// drain can undo.
    landed: Option<Landed>,
    retired: Vec<RetiredPlanState>,
    /// Per pool, the mandatory and visible demand in slot texels when its
    /// chain last failed at the device limit. While set, no chain runs for
    /// that pool.
    pub(super) gate: PerPool<Option<u64>>,
    /// Mandatory and visible demand per pool, in slot texels.
    pub(super) demand_texels: PerPool<u64>,
    /// Per pool, the growth size the last chain that deferred pairs
    /// returned: a frame-thread growth after the jam takes it.
    pub(super) chain_size: PerPool<Option<u32>>,
    /// The drain that landed the last chain, which stamps the pairs that
    /// chain deferred; and the last drain of the hold through which their
    /// failure stands: the landing drain, extended by each held drain after
    /// it that only applied a slice of the chain's copies, which make no
    /// room. The first drain after that hold reads those pairs as a jam.
    pub(super) jam_landing: u64,
    pub(super) jam_through: u64,
    /// Set on a worker's scratch model: the request's cancel flag.
    pub(super) cancel: Option<Arc<AtomicBool>>,
    /// Requests asked, landed, and dropped before landing.
    pub(super) counts: PlanCounts,
}

#[derive(Debug)]
struct Landed {
    chain: Box<PlannedChain>,
    replaced: Arc<PerPool<PoolState>>,
    /// The reopen log the chain's head read, which the landing ends.
    reopen_log: Arc<Vec<ReopenEntry>>,
    retiring: PerPool<bool>,
    gate: PerPool<Option<u64>>,
    chain_size: PerPool<Option<u32>>,
}

/// How many chains a model asked for, landed and dropped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanCounts {
    pub requested: u64,
    pub landed: u64,
    pub dropped: u64,
}

impl LightmapPoolModel {
    /// Plan every repack and growth chain on a planning worker from now on:
    /// the renderer's choice. The level compiler's dry run and the harnesses
    /// keep the chain in the drain.
    pub fn plan_off_thread(&mut self) {
        if !self.plan_state.off_thread {
            // The in-drain mark (`demand_pass`) logged no flips: the worker's
            // backward walk cannot rebuild its demand. The drains it marked
            // already reopened inline. Dropping it drops the reset barrier's
            // reopen with it: a from-empty reset before the next changed
            // drain reopens nothing, and a compaction left spent stays spent
            // until a changed drain's latched reopen packs the new demand.
            // The renderer switches at load, before its first drain, with
            // the log empty; tests may switch mid-history.
            self.reopen_log.replace(Vec::new());
        }
        self.plan_state.off_thread = true;
    }

    /// Run chains in the drain again, as the reference a test compares the
    /// worker's chains against, or a test of drain execution that needs no
    /// worker.
    #[cfg(any(test, feature = "test-support"))]
    pub fn plan_in_drain(&mut self) {
        assert!(!self.plan_out(), "switch planners between chains");
        // The drain reopens inline from here: what the log owes, now.
        let log = self.reopen_log.replace(Vec::new());
        self.reopen_latched(&log);
        self.plan_state.off_thread = false;
    }

    /// The caller's planning worker is gone, between drains: drop the chain
    /// out, as a reset does, and run chains in the drain for the rest of the
    /// level. Its pairs come back once the hold ends.
    pub fn lose_plan_worker(&mut self) {
        // The log first: a dropped request may still read it, and nothing
        // writes it in place. The drain reopens inline from here, so the
        // frame thread settles what the log owes, exactly, once.
        let log = self.reopen_log.replace(Vec::new());
        if self.plan_out() {
            self.drop_plan();
        }
        self.reopen_latched(&log);
        self.plan_state.off_thread = false;
    }

    /// Whether chains run on a planning worker.
    pub fn plans_off_thread(&self) -> bool {
        self.plan_state.off_thread
    }

    /// Whether a chain is asked for, out on the worker, or offered and not
    /// yet landed. The level holds meanwhile.
    pub fn plan_out(&self) -> bool {
        self.plan_state.pending.is_some()
            || self.plan_state.out.is_some()
            || self.plan_state.ready.is_some()
    }

    /// Whether the worker's result was offered and has yet to land.
    pub(super) fn plan_offered(&self) -> bool {
        self.plan_state.ready.is_some()
    }

    /// Whether a request is out on the worker with no result offered yet.
    pub fn plan_awaited(&self) -> bool {
        self.plan_state.out.is_some()
    }

    /// The id of the request out on the worker.
    pub fn plan_out_id(&self) -> Option<u64> {
        self.plan_state.out.as_ref().map(|&(id, _)| id)
    }

    pub fn plan_counts(&self) -> PlanCounts {
        self.plan_state.counts
    }

    /// The request the last drain built, once nothing can fail that drain. A
    /// drain that failed built none: its abort withdrew it.
    ///
    /// None while a dropped request still reads the reset standby: the
    /// request stays asked for, and the level held, until it lets go, so a
    /// reset always finds the live pair or the standby free to write.
    pub fn take_plan_request(&mut self) -> Option<PlanRequest> {
        if self.standby_lent() {
            return None;
        }
        let work = self.plan_state.pending.take()?;
        self.plan_state.next_id += 1;
        let id = self.plan_state.next_id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.plan_state.out = Some((id, Arc::clone(&cancel)));
        self.plan_state.counts.requested += 1;
        Some(PlanRequest {
            id,
            demand: self.demand.lend(),
            targets: self.targets.lend(),
            pools: self.pools.lend(),
            reopen_log: self.reopen_log.lend(),
            work,
            retiring: self.retiring,
            spread_growth: self.growth_spread.on,
            growth_hold: self.growth_spread.hold,
            cancel,
            #[cfg(test)]
            settings: TestSettings {
                growth_sizing: self.growth_sizing,
                downward_only: self.downward_only,
            },
        })
    }

    /// Offer the worker's result; the next drain lands it. A result whose
    /// request this model dropped comes back to be dropped off the frame
    /// thread.
    pub fn offer_plan(&mut self, chain: PlannedChain) -> Result<(), RetiredPlanState> {
        match self.plan_state.out {
            Some((id, _)) if id == chain.id => {
                self.plan_state.out = None;
                self.plan_state.ready = Some(Box::new(chain));
                Ok(())
            }
            _ => Err(chain.retire()),
        }
    }

    /// What the model let go of since the last call, for the caller to drop
    /// off the frame thread.
    pub fn take_retired_plan_state(&mut self) -> Vec<RetiredPlanState> {
        std::mem::take(&mut self.plan_state.retired)
    }

    /// Drop every request and result, for a from-empty reset. The worker
    /// stops at its next cancel check; nothing here waits on it.
    pub(super) fn drop_plan(&mut self) {
        let state = &mut self.plan_state;
        let mut dropped = state.pending.take().is_some();
        if let Some((_, cancel)) = state.out.take() {
            cancel.store(true, Ordering::Release);
            dropped = true;
        }
        if let Some(chain) = state.ready.take() {
            state.retired.push(chain.retire());
            dropped = true;
        }
        state.counts.dropped += u64::from(dropped);
        // A dropped request's worker may still read what it was lent. Its
        // callers leave none of it for the frame thread to write: a reset
        // swapped the standby in for lent targets and took the reopen log
        // (`begin_reset`), and a lost worker's model took the log first.
        debug_assert!(
            !self.targets.is_lent(),
            "a dropped request's targets were swapped out"
        );
        debug_assert!(
            !self.reopen_log.is_lent(),
            "a dropped request's reopen log was taken"
        );
    }

    /// Let go of what the last drain kept for its undo.
    pub(super) fn settle_plan_state(&mut self) {
        let state = &mut self.plan_state;
        if let Some(landed) = state.landed.take() {
            state.retired.push(RetiredPlanState::new(landed.chain));
            state.retired.push(RetiredPlanState::new(landed.replaced));
            state.retired.push(RetiredPlanState::new(landed.reopen_log));
        }
        self.settle_shrink();
    }

    /// The request drain: `pairs` failed their first try and `short` names
    /// the pools to repack, none gated. They wait, held, for the chain.
    pub(super) fn request_chain(&mut self, pairs: &[u32], short: PerPool<bool>) {
        self.request_plan(PlanWork::Chain {
            pairs: pairs.to_vec(),
            short,
        });
    }

    /// Ask the worker for `work`, once nothing can fail this drain. The level
    /// is held from here to the drain that lands it.
    pub(super) fn request_plan(&mut self, work: PlanWork) {
        debug_assert!(!self.plan_out(), "one plan a level at a time");
        self.plan_state.lays_out = matches!(work, PlanWork::Shrink { .. });
        self.plan_state.pending = Some(work);
        self.journal.push(JournalOp::RequestPlan);
    }

    /// Undo of [`JournalOp::RequestPlan`]: a failed request drain sends none.
    pub(super) fn withdraw_request(&mut self) {
        self.plan_state.pending = None;
    }

    /// `short` less every pool gated at the device limit.
    pub(super) fn ungated(&self, short: PerPool<bool>) -> PerPool<bool> {
        PerPool {
            lightmap: short.lightmap && self.plan_state.gate.lightmap.is_none(),
            mask: short.mask && self.plan_state.gate.mask.is_none(),
        }
    }

    /// Whether `kind`'s pool is gated at the device limit.
    pub fn gated_at_device_limit(&self, kind: PoolKind) -> bool {
        self.plan_state.gate[kind].is_some()
    }

    /// Keep each pool's mandatory and visible demand as `block`'s target
    /// goes from `from` to `to`, and lift a device-limit gate when a
    /// mandatory or visible block leaves the demand while resident, or the
    /// demand falls a layer's texels below its value at the failure. Band
    /// targets move neither. An undo (`lift` false) keeps the gate.
    pub(super) fn account_demand(
        &mut self,
        block: u32,
        from: Option<Target>,
        to: Option<Target>,
        lift: bool,
    ) {
        let never_refused = |t: Option<Target>| t.is_some_and(|t| !t.is_band());
        if never_refused(from) == never_refused(to) {
            return;
        }
        let resident = self.is_resident(block);
        for (kind, item) in self.halves(block) {
            let (width, height) = self.pools[kind].alloc_extent(item);
            let texels = u64::from(width) * u64::from(height);
            let demand = &mut self.plan_state.demand_texels[kind];
            if never_refused(to) {
                *demand += texels;
                continue;
            }
            *demand -= texels;
            let edge = u64::from(self.pools[kind].edge());
            let gate = &mut self.plan_state.gate[kind];
            if lift
                && let Some(at_failure) = *gate
                && (resident || *demand + edge * edge <= at_failure)
            {
                *gate = None;
            }
        }
    }

    /// Land the offered chain: its pools in place of the held ones, its
    /// touched blocks and its plan this drain's. Returns whether its copies
    /// pass the per-drain bound, and so spread.
    pub(super) fn land_chain(&mut self) -> bool {
        let mut chain = self.plan_state.take_offered();
        let pools = chain
            .pools
            .take()
            .expect("an offered chain holds its pools");
        let replaced = self.pools.replace(pools);
        // The chain's head read every logged drain: the log starts over.
        let reopen_log = self.reopen_log.replace(Vec::new());
        let retiring = self.retiring;
        let gate = self.plan_state.gate;
        let chain_size = self.plan_state.chain_size;
        for &touched in &chain.touched {
            let block = touched.block as usize;
            self.touch_stamp[block] = self.drain;
            self.touch_index[block] = self.touched.len() as u32;
            self.touched.push(touched);
        }
        let mut copies = 0;
        for kind in PoolKind::ALL {
            let from = &chain.plans[kind];
            let plan = &mut self.plan.pools[kind];
            plan.repack = from.repack;
            plan.compaction_rolled_back = from.compaction_rolled_back;
            plan.growth = from.growth;
            plan.device_limited = from.device_limited;
            plan.copies.extend_from_slice(&from.copies);
            copies += from.copies.len();
            if from.growth.is_some() && !self.growth_spread.on {
                self.retiring[kind] = true;
            }
            if from.device_limited {
                self.plan_state.gate[kind] = Some(self.plan_state.demand_texels[kind]);
            }
            if let Some(size) = chain.sizes[kind] {
                self.plan_state.chain_size[kind] = Some(size);
            }
        }
        // A pair the chain deferred failed: the drain after the hold reads
        // it as a jam, as it would the chain's own drain's, however many
        // slices the chain's copies spread over (`extend_jam`).
        for &block in &chain.deferred {
            self.deferred_stamp[block as usize] = self.drain;
        }
        self.plan_state.jam_landing = self.drain;
        self.plan_state.jam_through = self.drain;
        self.plan_state.landed = Some(Landed {
            chain,
            replaced,
            reopen_log,
            retiring,
            gate,
            chain_size,
        });
        self.journal.push(JournalOp::LandPlan);
        if self.sizes_growth_apart() {
            self.size_growths();
        } else if self.growth_spread.on {
            // The generation is asked for once nothing can fail this drain,
            // and its layers copy over in later drains.
            self.request_growths();
        }
        copies > self.repack_copies_this_drain()
    }

    /// Undo of [`JournalOp::LandPlan`]: the held pools return and the chain
    /// is offered again, so the next drain lands it.
    pub(super) fn unland_plan(&mut self) {
        let Landed {
            mut chain,
            replaced,
            reopen_log,
            retiring,
            gate,
            chain_size,
        } = self
            .plan_state
            .landed
            .take()
            .expect("a landing keeps its chain");
        let landed = self.pools.restore(replaced);
        self.reopen_log.restore(reopen_log);
        chain.pools = Some(Arc::try_unwrap(landed).expect("landed pools are lent to no request"));
        self.retiring = retiring;
        self.plan_state.gate = gate;
        self.plan_state.chain_size = chain_size;
        self.plan_state.untake_offered(chain);
    }
}
