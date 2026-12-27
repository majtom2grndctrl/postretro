// Streamed lightmap pool placement policy: per-level two-pool model and per-drain plans.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

mod compaction;
mod copy_order;
mod demand_pass;
mod drain_steps;
mod first_try;
mod gated;
mod growth;
mod growth_spread;
mod journal;
mod landing_hold;
mod next_generation;
mod pair;
mod parked;
mod placement;
mod plan;
mod pool_state;
mod repack;
mod reservation;
mod reset_spread;
mod resize;
mod roomless;
mod second_writes;
mod shared;
mod shrink;
mod shrink_copy;
mod shrink_layout;
mod sized_growth;
mod spread;
mod swap_wait;
mod table_mirror;
mod targets;
mod victims;
mod worker_chain;
mod worker_plan;

use postretro_level_format::lightmap_pool::{
    BlockMasks, PerPool, PlanePresence, PoolDemand, PoolKind, mask_item,
};
use postretro_level_loader::{
    DrainBounds, LightmapBlockClass, LightmapLeft, LightmapPoolReport, LightmapTarget,
};

use super::block_table_bytes;
use super::{BlockAddresses, BlockPlacement, BlockTableEntry, MaskAddresses, Slot};
use compaction::CompactionScratch;
pub use copy_order::CopyOrderStats;
pub use drain_steps::{
    DrainStep, DrainSteps, LIGHTMAP_BUDGET_STEPS, LightmapBudgetLimits, LightmapBudgetStep,
    StepOrder,
};
pub use growth::POOL_POLICY_IDENTITY;
pub use growth_spread::GrowthSlice;
use journal::{JournalOp, Touched};
pub use plan::{
    BlockUpload, DrainPlan, EvictionReason, NotAPlannedUpload, PlannedEviction, PoolCopy,
    PoolGrowth, PoolPlan, RepackKind, TableWrite,
};
pub use pool_state::{PoolOccupancy, PoolState};
use repack::RepackEntry;
pub use reset_spread::RESET_CLEARS_PER_DRAIN;
pub use resize::{PoolResize, ResizeRefusal};
pub use second_writes::GenerationCopy;
use shared::Shared;
pub use shrink::{PoolShrink, SHRINK_EVICTIONS_PER_DRAIN};
pub use shrink_copy::ShrinkSlice;
pub use sized_growth::GrowthHold;
pub use swap_wait::SwapWait;
use targets::Targets;
pub use worker_plan::{PlanCancel, PlanCounts, PlanRequest, PlannedChain, RetiredPlanState};

/// One drain's inputs, as the controller's `LightmapDrainBatch` carries them,
/// minus payload bytes. The caller validates the batch
/// (`LightmapDrainBatch::validate_contract`) before planning: block ids are
/// in range, deltas sorted and disjoint, ready ids unique.
#[derive(Debug, Clone, Copy, Default)]
pub struct DrainRequest<'a> {
    pub target_reset: Option<&'a [LightmapTarget]>,
    pub target_set: &'a [LightmapTarget],
    pub target_remove: &'a [u32],
    /// Block ids of the pairs the shared drain budget admitted, and of the
    /// pairs that waited a level hold.
    pub ready: &'a [u32],
    /// Block ids of `ready`'s pairs that waited a level hold, sorted: the
    /// mandatory and visible ones seat ahead of the drain's first try.
    pub waiters: &'a [u32],
    /// Block ids of `ready`'s pairs the time budget cut in an earlier drain,
    /// oldest cut first: they place, on the budget, ahead of newly admitted
    /// pairs.
    pub cut: &'a [u32],
    /// What the drain may spend: its time budget, its ceilings and its
    /// GPU-sized counts.
    pub bounds: DrainBounds<LightmapLeft>,
}

impl DrainRequest<'_> {
    /// The target units the request carries: its reset's targets, its sets
    /// and its removes.
    pub fn target_units(&self) -> usize {
        self.target_reset.map_or(0, <[LightmapTarget]>::len)
            + self.target_set.len()
            + self.target_remove.len()
    }

    /// Whether the request carries a target change or a pair: what a held
    /// level must not be sent.
    pub fn carries_work(&self) -> bool {
        self.target_reset.is_some()
            || !self.target_set.is_empty()
            || !self.target_remove.is_empty()
            || !self.ready.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    class: LightmapBlockClass,
    lead: u32,
}

impl Target {
    fn is_band(self) -> bool {
        self.class == LightmapBlockClass::Band
    }
}

/// Reused per-drain buffers. Owned by the model so a steady drain allocates
/// nothing.
#[derive(Debug, Default)]
struct Scratch {
    ready: Vec<u32>,
    never_refused: Vec<u32>,
    band_ready: Vec<u32>,
    /// Mandatory and visible pairs that waited a level hold, tallest first,
    /// until they seat ahead of the first try.
    waiting: Vec<u32>,
    /// Those of them that seated, and those that did not, which join the
    /// first try.
    seated_waiters: Vec<u32>,
    unseated_waiters: Vec<u32>,
    /// Mandatory and visible pairs the budget cut in an earlier drain, in
    /// the controller's order.
    cut: Vec<u32>,
    /// The first try's pairs, in order: unseated waiters, cut pairs, new
    /// pairs; and the mandatory and visible pairs the clock cut there.
    try_list: Vec<u32>,
    clock_cut: Vec<u32>,
    /// Pools a growth asks room held for, by the room-holding step.
    room_due: PerPool<bool>,
    /// The first try failed into a chain: asked of the worker, or a repack
    /// in the drain.
    chain_asked: bool,
    /// A mandatory or visible target changed, or a block left the pool:
    /// reservation work is due this drain. Nothing else asks for it.
    demand_changed: bool,
    /// A repack spreads across drains from this drain or through it: no pair
    /// lands, and the level is held.
    holding: bool,
    /// Waiters seated this drain and its first try needs a repack that would
    /// spread: the try's pairs wait for the next drain's chain, which plans
    /// over the waiters' texels, and are no jam.
    chain_waits: bool,
    /// The drain's repack copies pass the bound and spread from it.
    spread_due: bool,
    /// The drain landed the planning worker's chain.
    landing: bool,
    /// The drain's mandatory and visible pairs found no room while a
    /// reset's old entries remain, when no repack may run: they defer
    /// unheld, and are no jam.
    reset_waits: bool,
    /// A reset's old entries remained at the drain's start: clearing went
    /// first, and no repack runs or chain is asked this drain.
    spreading: bool,
    /// Targeted blocks a target reset leaves untargeted.
    untargeted: Vec<u32>,
    /// Items of one pool without room, while reservation runs.
    unseated: Vec<u32>,
    /// The victim list the heap replaced, nearest lead first; eviction pops
    /// the farthest. Kept under test as the heap's reference.
    #[cfg(test)]
    victims: Vec<u32>,
    #[cfg(test)]
    victims_built: bool,
    /// The pools the last failed placement found no room in, with every band
    /// block evicted.
    short: PerPool<bool>,
    /// Extents this drain could not place with every band block evicted, by
    /// pool: at the device layer limit, or while a size change is open.
    device_limited: PerPool<Vec<(u32, u32)>>,
    /// The drain's pairs' items in the pool a repack runs on.
    repack_pending: Vec<u32>,
    /// Resident and ready items a repack must seat.
    repack_keep: Vec<RepackEntry>,
    repack_band: Vec<(u32, u32)>,
    repack_waiting: Vec<u32>,
    repack_residents: Vec<u32>,
    moves: Vec<PoolCopy>,
    /// Aligned extents of the targeted demand, for growth sizing.
    demand: Vec<(u32, u32)>,
    compaction: CompactionScratch,
}

/// The renderer's model of one level's streamed pools: the lightmap pool, the
/// mask pool, and which block sits where in each.
///
/// A block has one lightmap placement and one mask placement per present
/// plane, and those halves are one atomic pair: they install in one drain or
/// not at all, and leave together. Each pool repacks, grows and retires alone,
/// and one journal covers both, so a pair or a drain undoes whole.
///
/// Each drain produces a [`DrainPlan`] the GPU layer executes in order; the
/// model has already applied it, and journals every mutation so the GPU
/// layer can [`fail_install`](Self::fail_install) one pair or
/// [`abort_drain`](Self::abort_drain) the whole drain.
#[derive(Debug)]
pub struct LightmapPoolModel {
    demand: Shared<PoolDemand>,
    targets: Shared<Targets>,
    pools: Shared<PerPool<PoolState>>,
    /// A from-empty reset's standby, the GPU table's mirror, and the old
    /// entries cleared a slice a drain.
    reset: reset_spread::ResetState,
    /// Reset in one drain, freeing every block and walking every target,
    /// with no spread over drains: the reference the spread is held to.
    #[cfg(test)]
    whole_reset: bool,
    /// Per pool, whether a grown-out generation still awaits its submitted
    /// work. The frame thread's alone: a request carries its value.
    retiring: PerPool<bool>,
    /// The chain asked of, out on, or back from the planning worker.
    plan_state: worker_plan::PlanState,
    /// Each pool's generation asked for and not yet live, when growth
    /// spreads across drains.
    growth_spread: growth_spread::GrowthSpread,
    /// The planned resizes asked for, and the shrink begun.
    resize: resize::ResizeState,
    /// Slices planned and not landed, when the caller lands them later.
    landing_hold: landing_hold::LandingHold,
    /// The level's wait for a size change's swap, and as it stood at the
    /// drain's start, for an abort.
    swap_wait: SwapWait,
    swap_wait_at_start: SwapWait,
    #[cfg(test)]
    growth_sizing: growth::GrowthSizing,
    /// Repack as the pool did before compaction, so a test can show what
    /// compaction holds that the downward pass does not.
    #[cfg(test)]
    downward_only: bool,
    /// How a compaction applies under test: whole, replayed, or in slices.
    #[cfg(test)]
    slicing: parked_checks::Slicing,
    /// Each pool's compactions in this drain, the newest applying, each kept
    /// through the drain that ends it so the drain can still undo.
    parked: PerPool<Vec<parked::ParkedCompaction>>,
    /// A repack whose copies span drains, kept through the drain that ends
    /// it so that drain can still undo.
    spread: Option<spread::Spread>,
    /// Changed drains and demand flips since a pool's compaction was spent,
    /// for the worker's latched reopen. Lent with a request; a reset takes
    /// it whole.
    reopen_log: Shared<Vec<demand_pass::ReopenEntry>>,
    /// The log's length at the drain's start, for an abort.
    reopen_at_start: usize,
    /// Reserve for every target without room in every changed drain, with
    /// no bound on the retry: the reference the bounded pass is held to.
    #[cfg(test)]
    whole_room_walk: bool,
    /// Copies one drain records:
    /// [`StreamingGpuLimits::repack_copies_per_drain`](crate::streaming_gpu_limits::StreamingGpuLimits::repack_copies_per_drain)
    /// outside tests.
    copies_per_drain: usize,
    /// What the drain runs on beside another level's: its counts and time in
    /// place of the model's own, where they are less.
    left: Option<LightmapLeft>,
    journal: Vec<JournalOp>,
    drain: u64,
    touch_stamp: Vec<u64>,
    touch_index: Vec<u32>,
    touched: Vec<Touched>,
    /// The drain a block's pair last came ready in.
    pair_stamp: Vec<u64>,
    /// The drain a block's pair was last deferred in.
    deferred_stamp: Vec<u64>,
    scratch: Scratch,
    plan: DrainPlan,
    /// What the drain's bounded steps took (`drain_steps.rs`).
    steps: DrainSteps,
    /// Play drains' time budget, once the caller opted in.
    budget_limits: Option<LightmapBudgetLimits>,
    /// The drain's budget, and whether it is open.
    budget: crate::frame_budget::FrameBudget<LIGHTMAP_BUDGET_STEPS>,
    budget_open: bool,
    /// Where room holding runs in a drain.
    step_order: StepOrder,
    /// A harness's fixed price a target unit applied, in place of the wall
    /// clock (`drain_steps.rs`).
    #[cfg(any(test, feature = "test-support"))]
    target_unit_price: Option<u64>,
    /// The drain in which a block's pair rode as a hold's waiter: never cut.
    exempt_stamp: Vec<u64>,
    /// Per pool, the budget left targets untried: the next drain holds room
    /// for them whatever its targets.
    room_left: PerPool<bool>,
    /// Passes reserving room for the demand, for the proof that a drain with
    /// unchanged targets runs none.
    #[cfg(test)]
    demand_passes: u32,
}

impl LightmapPoolModel {
    /// A model for a level's blocks, nothing resident, with no device layer
    /// limit. Each pool's first generation holds `first_generation` layers,
    /// which the level's sizing or a harness chose; a pool with nothing to
    /// hold has none. `None` for a zero-sized block or one larger than an
    /// `edge`² layer; the loader rejects both.
    pub fn new(demand: PoolDemand, edge: u32, first_generation: PerPool<u32>) -> Option<Self> {
        Self::with_layer_limit(demand, edge, first_generation, u32::MAX)
    }

    /// [`new`](Self::new) bounded by the device: no active generation ever
    /// holds more than `max_layers` usable layers (the device's
    /// `maxTextureArrayLayers` minus the spare). A mandatory or visible pair
    /// that would need a layer past it is deferred, a counted miss that,
    /// unlike one while a generation retires, lasts until the resident set
    /// shrinks.
    pub fn with_layer_limit(
        demand: PoolDemand,
        edge: u32,
        first_generation: PerPool<u32>,
        max_layers: u32,
    ) -> Option<Self> {
        let pools = pool_state::new_pools(&demand, edge, first_generation, max_layers)?;
        let count = demand.block_count();
        let mut model = Self::from_parts(
            Shared::new(demand),
            Shared::new(Targets::new(count)),
            Shared::new(pools),
        );
        model.build_reset_state();
        Some(model)
    }

    fn from_parts(
        demand: Shared<PoolDemand>,
        targets: Shared<Targets>,
        pools: Shared<PerPool<PoolState>>,
    ) -> Self {
        let count = demand.block_count();
        let full = PerPool::from_fn(|kind| pools[kind].layers);
        Self {
            demand,
            targets,
            pools,
            reset: reset_spread::ResetState::new(),
            #[cfg(test)]
            whole_reset: false,
            retiring: PerPool::default(),
            plan_state: worker_plan::PlanState::default(),
            growth_spread: growth_spread::GrowthSpread::default(),
            resize: resize::ResizeState::new(full),
            landing_hold: landing_hold::LandingHold::default(),
            swap_wait: SwapWait::default(),
            swap_wait_at_start: SwapWait::default(),
            #[cfg(test)]
            growth_sizing: growth::GrowthSizing::default(),
            #[cfg(test)]
            downward_only: false,
            #[cfg(test)]
            slicing: parked_checks::Slicing::default(),
            parked: PerPool::default(),
            spread: None,
            reopen_log: Shared::new(Vec::new()),
            reopen_at_start: 0,
            #[cfg(test)]
            whole_room_walk: false,
            copies_per_drain: crate::streaming_gpu_limits::streaming_gpu_limits()
                .repack_copies_per_drain,
            left: None,
            journal: Vec::new(),
            drain: 0,
            touch_stamp: vec![0; count],
            touch_index: vec![0; count],
            touched: Vec::new(),
            pair_stamp: vec![0; count],
            deferred_stamp: vec![u64::MAX; count],
            scratch: Scratch::default(),
            plan: DrainPlan::default(),
            steps: DrainSteps::default(),
            budget_limits: None,
            budget: crate::frame_budget::FrameBudget::lifted(),
            budget_open: false,
            step_order: StepOrder::default(),
            #[cfg(any(test, feature = "test-support"))]
            target_unit_price: None,
            exempt_stamp: vec![0; count],
            room_left: PerPool::default(),
            #[cfg(test)]
            demand_passes: 0,
        }
    }

    /// One pool's shape: layers, spare, generation and retirement. Its layer
    /// count is the model's, which is the live generation's only with no
    /// growth pending: see [`live_layers`](Self::live_layers).
    pub fn pool(&self, kind: PoolKind) -> &PoolState {
        &self.pools[kind]
    }

    /// The GPU layer reports a pool's retiring generation's submitted work
    /// done and drops it. That pool may grow again from the next drain.
    pub fn release_retirement(&mut self, kind: PoolKind) {
        self.retiring[kind] = false;
    }

    /// Whether kind's grown-out generation still awaits submitted-work-done.
    pub fn retiring(&self, kind: PoolKind) -> bool {
        self.retiring[kind]
    }

    pub fn block_count(&self) -> u32 {
        self.demand.block_count() as u32
    }

    /// What the level's blocks ask of the pools, as the model was built with.
    pub fn demand(&self) -> &PoolDemand {
        &self.demand
    }

    /// `block`'s true extent.
    pub fn extent(&self, block: u32) -> (u32, u32) {
        self.demand.extents()[block as usize]
    }

    /// Which planes `block` stores; `None` for a level with no mask pool.
    pub fn planes(&self, block: u32) -> Option<PlanePresence> {
        self.demand
            .has_mask_pool()
            .then(|| self.demand.planes(block))
    }

    /// Which planes `block` stores and at what extents; `None` for a level
    /// with no mask pool.
    pub fn masks(&self, block: u32) -> Option<BlockMasks> {
        self.demand.block_masks(block)
    }

    pub fn is_resident(&self, block: u32) -> bool {
        self.pools.lightmap.slot(block).is_some()
    }

    /// Where a resident block's lightmap half sits.
    pub fn placement(&self, block: u32) -> Option<BlockPlacement> {
        self.pools.lightmap.slot(block).map(placement_of)
    }

    /// Where a resident block's `plane` sits; `None` when it stores none.
    pub fn plane_placement(&self, block: u32, plane: usize) -> Option<BlockPlacement> {
        self.pools
            .mask
            .slot(mask_item(block, plane))
            .map(placement_of)
    }

    /// Every address of a resident block.
    pub fn addresses(&self, block: u32) -> Option<BlockAddresses> {
        self.addresses_in(block, |kind, item| self.pools[kind].slot(item))
    }

    /// `block`'s addresses as `slot` places its halves.
    fn addresses_in(
        &self,
        block: u32,
        slot: impl Fn(PoolKind, u32) -> Option<Slot>,
    ) -> Option<BlockAddresses> {
        let lightmap = slot(PoolKind::Lightmap, block).map(placement_of)?;
        let plane = |plane| slot(PoolKind::Mask, mask_item(block, plane)).map(placement_of);
        let masks = match self.demand.has_mask_pool() {
            true => MaskAddresses::Planes([plane(0), plane(1)]),
            false => MaskAddresses::NoPool,
        };
        Some(BlockAddresses { lightmap, masks })
    }

    /// Resident block ids, in no particular order.
    pub fn resident_blocks(&self) -> &[u32] {
        &self.pools.lightmap.resident
    }

    /// Table entry `block + 1` as the live model holds it: what a write
    /// carries.
    fn live_entry(&self, block: u32) -> BlockTableEntry {
        self.entry_of(block, self.addresses(block))
    }

    /// The whole table as the GPU holds it ([`table_entry`](Self::table_entry)),
    /// for the pool's creation at level install. Later drains write only
    /// [`DrainPlan::table_writes`].
    pub fn table_bytes(&self) -> Vec<u8> {
        let addresses: Vec<Option<BlockAddresses>> = (0..self.block_count())
            .map(|b| match self.table_entry(b) {
                BlockTableEntry::Resident { addresses, .. } => Some(addresses),
                _ => None,
            })
            .collect();
        let mask_extents: Vec<[(u32, u32); 2]> = (0..self.block_count())
            .map(|b| self.demand.mask_extents(b))
            .collect();
        block_table_bytes(self.demand.extents(), &mask_extents, &addresses)
    }

    /// The last drain's plan, updated by `fail_install` and cleared by
    /// `abort_drain`.
    pub fn plan(&self) -> &DrainPlan {
        &self.plan
    }

    /// Slot-aligned texels the mandatory targets' halves take in `kind`,
    /// resident or not. Walks every block: a snapshot's read, never a
    /// drain's.
    pub fn mandatory_texels(&self, kind: PoolKind) -> u64 {
        let pool = &self.pools[kind];
        (0..self.block_count())
            .filter(|&block| {
                self.target(block)
                    .is_some_and(|target| target.class == LightmapBlockClass::Mandatory)
            })
            .flat_map(|block| self.halves(block))
            .filter(|&(half, _)| half == kind)
            .map(|(_, item)| {
                let (width, height) = pool.alloc_extent(item);
                u64::from(width) * u64::from(height)
            })
            .sum()
    }

    /// The pool halves of `block`: its lightmap item, then each present plane.
    fn halves(&self, block: u32) -> impl Iterator<Item = (PoolKind, u32)> + use<> {
        let planes = self.demand.planes(block);
        let mask = |plane: usize| planes[plane].then(|| (PoolKind::Mask, mask_item(block, plane)));
        [Some((PoolKind::Lightmap, block)), mask(0), mask(1)]
            .into_iter()
            .flatten()
    }

    /// Whether a half of `block` sits in `kind`.
    fn has_half_in(&self, kind: PoolKind, block: u32) -> bool {
        self.halves(block).any(|(half, _)| half == kind)
    }

    /// `block`'s lightmap extent rounded to its slot.
    #[cfg(test)]
    fn slot_extent(&self, block: u32) -> (u32, u32) {
        self.pools.lightmap.alloc_extent(block)
    }

    fn target(&self, block: u32) -> Option<Target> {
        self.targets.get(block)
    }

    /// `block`'s target as the drains applied it: what its controller sent.
    pub fn applied_target(&self, block: u32) -> Option<LightmapTarget> {
        self.target(block).map(|target| LightmapTarget {
            block,
            class: target.class,
            lead: target.lead,
        })
    }

    fn is_band(&self, block: u32) -> bool {
        self.target(block).is_some_and(Target::is_band)
    }

    /// Whether `block` is a mandatory or visible target.
    fn is_never_refused(&self, block: u32) -> bool {
        self.target(block).is_some_and(|t| !t.is_band())
    }

    /// Whether `block`'s pair rides this drain as a hold's waiter, which no
    /// budget or ceiling cuts.
    fn is_exempt(&self, block: u32) -> bool {
        self.exempt_stamp[block as usize] == self.drain
    }

    /// Whether `block`'s pair is in this drain.
    fn is_pair(&self, block: u32) -> bool {
        self.pair_stamp[block as usize] == self.drain
    }

    /// Each pool as its live generation stands: a growing pool reports the
    /// layers and headroom it has until its swap. A planned regrow is no
    /// growth, which would be demand past the pool's first size.
    fn report(&self, repacked: PerPool<bool>, grew: PerPool<bool>) -> LightmapPoolReport {
        PerPool::from_fn(|kind| {
            self.pools[kind].report(
                self.live_layers(kind),
                repacked[kind],
                grew[kind] && !self.plan.pools[kind].regrew,
                self.retiring[kind],
            )
        })
    }

    /// Capacities of every per-drain buffer, for the steady-drain allocation
    /// proof.
    #[cfg(test)]
    fn scratch_capacities(&self) -> Vec<usize> {
        let s = &self.scratch;
        let p = &self.plan;
        let mut capacities = s.compaction.capacities();
        for kind in PoolKind::ALL {
            capacities.extend(self.pools[kind].capacities());
            capacities.extend(p.pools[kind].capacities());
            capacities.push(s.device_limited[kind].capacity());
        }
        capacities.extend([
            self.journal.capacity(),
            self.touched.capacity(),
            s.ready.capacity(),
            s.never_refused.capacity(),
            s.band_ready.capacity(),
            s.waiting.capacity(),
            s.seated_waiters.capacity(),
            s.unseated_waiters.capacity(),
            s.cut.capacity(),
            s.try_list.capacity(),
            s.clock_cut.capacity(),
            s.unseated.capacity(),
            s.repack_pending.capacity(),
            s.repack_keep.capacity(),
            s.repack_band.capacity(),
            s.repack_waiting.capacity(),
            s.repack_residents.capacity(),
            s.moves.capacity(),
            s.demand.capacity(),
            p.uploads.capacity(),
            p.table_writes.capacity(),
            p.next_table_writes.capacity(),
            p.installed.capacity(),
            p.refused.capacity(),
            p.deferred.capacity(),
            p.awaiting_swap.capacity(),
            p.failed.capacity(),
            p.evicted.capacity(),
            p.cut.capacity(),
            p.band_cut.capacity(),
            p.clears.capacity(),
        ]);
        capacities
    }
}

fn placement_of(slot: Slot) -> BlockPlacement {
    BlockPlacement {
        layer: slot.layer,
        x: slot.x,
        y: slot.y,
    }
}

#[cfg(test)]
mod budget_pair_tests;
#[cfg(test)]
mod gpu_mirror;
#[cfg(test)]
mod held_resize_tests;
#[cfg(test)]
mod pair_tests;
#[cfg(test)]
mod parked_checks;
#[cfg(test)]
mod per_pool_tests;
#[cfg(test)]
mod resize_refusal_tests;
#[cfg(test)]
mod shrink_fixtures;
#[cfg(test)]
mod shrink_tests;
#[cfg(test)]
mod shrink_undo_tests;
#[cfg(test)]
mod shrink_wait_tests;
#[cfg(test)]
mod unheld_growth_cases;
#[cfg(test)]
mod unheld_growth_fixtures;
#[cfg(test)]
mod unheld_growth_proptests;
#[cfg(test)]
mod unheld_growth_reached;
#[cfg(test)]
mod unheld_growth_tests;
#[cfg(test)]
mod worker_pair_tests;
