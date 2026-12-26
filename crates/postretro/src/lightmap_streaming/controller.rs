//! Lightmap residency controller: block targets, read requests, completions.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::lightmap_pool::{PerPool, PoolKind, mask_item_plane};
use postretro_level_loader::{
    LightmapBlockClass, LightmapPoolReport, LightmapTarget, PreparedLightmapBlock,
};
use postretro_renderer::LightmapMissBuckets;

use super::LightmapResidencyError;
use super::block_map::{BlockFacts, LevelBlockMap};
use super::demand::{BlockDemand, BlockTarget, DemandFrame};
use super::source::LightmapBlockSource;
use crate::sh_streaming::generation::{GenerationClock, ProcessGenerationClock};
use crate::streaming::cell_demand::{CellDemand, to_metres};
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;
use crate::streaming::request::{ReadTier, StreamResource};
use crate::streaming::target_set::TargetSet;

#[path = "beside.rs"]
mod beside;
#[path = "counters.rs"]
mod counters;
#[path = "cut_pairs.rs"]
mod cut_pairs;
#[path = "drain.rs"]
mod drain;
#[path = "miss_causes.rs"]
mod miss_causes;
#[path = "preload.rs"]
mod preload;
#[path = "reads.rs"]
mod reads;
#[path = "refusal_lift.rs"]
mod refusal_lift;
#[path = "reset_slices.rs"]
mod reset_slices;
#[path = "retarget.rs"]
mod retarget;
#[path = "settle.rs"]
mod settle;
#[path = "slice_cost.rs"]
mod slice_cost;
#[path = "slot.rs"]
mod slot;
#[path = "target_slice.rs"]
mod target_slice;

pub(crate) use counters::{LightmapResidencyBytes, LightmapResidencyCounters};
use miss_causes::{FrameMarks, RequestPassVerdict};
pub(crate) use preload::LightmapPreloadReads;
use reads::PairCharge;
use reset_slices::ResetSlices;
#[cfg(test)]
pub(crate) use slice_cost::STARTING_NS_PER_TARGET_UNIT;
use slice_cost::SliceCost;
#[cfg(test)]
pub(crate) use slice_cost::TARGET_SLICE_ALLOTMENT_NS;
pub(crate) use slot::BlockPhase;
use slot::{BlockSlot, HeldRoom};
pub(crate) use target_slice::TARGET_UNITS_PER_DRAIN;
use target_slice::{TargetSlice, UnitKey};
#[cfg(test)]
#[path = "beside_tests.rs"]
mod beside_tests;
#[cfg(test)]
#[path = "bounded_walk_tests.rs"]
mod bounded_walk_tests;
#[cfg(test)]
#[path = "cut_pair_tests.rs"]
mod cut_pair_tests;
#[cfg(test)]
#[path = "decode_tests.rs"]
mod decode_tests;
#[cfg(test)]
#[path = "hold_tests.rs"]
mod hold_tests;
#[cfg(test)]
#[path = "miss_cause_tests.rs"]
mod miss_cause_tests;
#[cfg(test)]
#[path = "multi_block_tests.rs"]
mod multi_block_tests;
#[cfg(test)]
#[path = "pool_growth_tests.rs"]
mod pool_growth_tests;
#[cfg(test)]
#[path = "preload_tests.rs"]
mod preload_tests;
#[cfg(test)]
#[path = "refusal_out_tests.rs"]
mod refusal_out_tests;
#[cfg(test)]
#[path = "reserved_room_tests.rs"]
mod reserved_room_tests;
#[cfg(test)]
#[path = "slice_size_tests.rs"]
mod slice_size_tests;
#[cfg(test)]
#[path = "stream_landing_tests.rs"]
mod stream_landing_tests;
#[cfg(test)]
#[path = "target_slice_fixtures.rs"]
mod target_slice_fixtures;
#[cfg(test)]
#[path = "target_slice_tests.rs"]
mod target_slice_tests;
#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "controller_threaded_tests.rs"]
mod threaded_tests;

/// A permit covers one block pair from request until the renderer places it,
/// refuses it, or it is discarded. It bounds reads; a placed pair has none
/// left to make.
pub(crate) const MAX_LIGHTMAP_PERMITS: usize = 32;
/// Completion queue slots: one per permit. Every read submission completes
/// exactly once, and its pair holds a permit until the frame admits that
/// completion. So the completions not yet admitted never outnumber the
/// permits, and neither the issuer nor a decode thread ever waits on a full
/// queue.
pub(crate) const LIGHTMAP_COMPLETION_CAPACITY: usize = MAX_LIGHTMAP_PERMITS;
/// Batches of placed pairs out on the renderer's stream thread before ready
/// pairs wait: four drains' worth, as the in-hand bytes are. Each batch out
/// pins a staging buffer of at least the pool's smallest class, which the
/// pairs' own bytes do not count. A batch that places no pair (evictions, a
/// repack slice, old entries cleared) is not counted here.
pub(crate) const MAX_PLACED_BATCHES_OUT: usize = 4;
/// Pair bytes in hand (in flight, ready, in a drain, or placed and not
/// landed) before new requests wait: four drains' worth. A pair's bytes
/// outlast its permit, to the drain that lands its batch, so with
/// [`MAX_PLACED_BATCHES_OUT`] this bounds what the stream thread holds. The
/// first request is always allowed, so one oversized pair still streams.
pub(crate) const MAX_IN_HAND_PAIR_BYTES: u64 = 4 * MAX_INSTALL_DECODED_BYTES_PER_DRAIN;
/// Band (optional) reads may hold at most half the permits and half the
/// in-hand bytes. The other half is a reserve only mandatory and visible
/// reads use, so prefetch can never keep them from submitting. The first
/// band pair is always allowed, so one oversized band pair still streams.
pub(crate) const MAX_BAND_PERMITS: usize = MAX_LIGHTMAP_PERMITS / 2;
/// The production band in-hand total: half of `MAX_IN_HAND_PAIR_BYTES`, which
/// `band_in_hand_cap()` returns outside tests.
pub(crate) const MAX_BAND_IN_HAND_PAIR_BYTES: u64 = MAX_IN_HAND_PAIR_BYTES / 2;
/// Failures after which a block is never requested again this generation:
/// the first, then one retry after it leaves demand and returns (SH's
/// failed-request policy), so corrupt data is not re-read every frame.
const MAX_BLOCK_FAILURES: u8 = 2;
/// Frames a level hold should end within, counted from its request drain to
/// the drain that ends it, one batch a frame: the hold covers a repack plan
/// out on the worker, its copy slices, and a growth up to its swap. A longer
/// hold is logged and counted, never cut short. This is the only hold
/// ceiling: comments and reports refer to it rather than repeat its value.
/// A pair the renderer's frame budget cut shares it: a wait past it is
/// logged and counted the same way. So does a pool growth made to wait with
/// the level unheld, whose wait no hold counts.
pub(crate) const HOLD_CEILING_FRAMES: u32 = 24;

/// Session-local lightmap block policy. It owns demand, reads, and the
/// shared-budget offer; the renderer owns placement and reports what
/// happened. No renderer or wgpu types: the renderer sees only the loader's
/// `LightmapDrainBatch` and returns a `LightmapDrainOutcome`.
pub(crate) struct LightmapResidencyController {
    source: Arc<dyn LightmapBlockSource>,
    map: LevelBlockMap,
    demand: BlockDemand,
    /// The camera cell of the latest demand update, which a growth warning
    /// names; `None` before the first.
    camera_cell: Option<u32>,
    /// The layers each pool's growths reach with no warning: a pool that
    /// stands below its level's own bound on purpose.
    pub(super) expected_layers: PerPool<u32>,
    /// The lead L the latest demand update used, fixed point: the
    /// level-scope stage's, for diagnostics and the test-only camera set.
    lead: u32,
    /// The level's baked maximum lead (id-51 header).
    max_lead: u32,
    /// Every target block with its live class, written on each retarget:
    /// the issuer's lightmap route cancels by membership, and a pending read
    /// or queued decode takes its tier and rank from the class.
    targets: Arc<TargetSet>,
    generation: u64,
    content_tag: [u8; 32],
    slots: Vec<BlockSlot>,
    ready: BTreeMap<u32, PreparedLightmapBlock>,
    in_drain: Vec<u32>,
    /// The outstanding batch's waiters, sorted: no outcome cuts one.
    in_drain_waiters: Vec<u32>,
    /// Ready pairs the renderer's frame budget cut, oldest cut first: each
    /// rides a later batch uncharged, ahead of new pairs (`cut_pairs.rs`).
    /// At most [`MAX_LIGHTMAP_PERMITS`] long, as each holds a permit.
    cut_queue: VecDeque<u32>,
    /// Blocks whose target differs from what the renderer last accepted,
    /// keyed in slice order and netted as targets change: a slice takes the
    /// first of them, so a drain's work is its slice and its own retargets.
    pending_delta: BTreeSet<UnitKey>,
    /// Targeted blocks in request order; rebuilt only when targets change.
    request_order: Vec<u32>,
    request_order_stale: bool,
    /// Something may now be requestable: a target, permit, or headroom change.
    requests_due: bool,
    /// This frame's visibility path allows new reads.
    may_request: bool,
    /// This frame is not a portal walk: it may read only the camera cell's
    /// baked set and the pins.
    camera_set_only: bool,
    /// The targets a new generation's renderer has yet to hear, sent a slice
    /// a drain.
    reset: ResetSlices,
    /// The slice this drain's offer chose, which its batch sends. A retarget
    /// or a rollback drops it, so a batch never sends a stale choice.
    offered_slice: Option<TargetSlice>,
    /// The outstanding batch's target changes, each block with what was sent
    /// before it: a rolled-back batch puts these back and re-queues them,
    /// rather than re-sending every target. A reset batch, which
    /// `in_flight_reset` marks, records only its slice; a rollback puts that
    /// back without queuing it, since the reset owed again resends it.
    in_flight_sent: Vec<(u32, Option<LightmapTarget>)>,
    in_flight_reset: bool,
    drain_outstanding: bool,
    /// The latest outcome held the level's pools still: a repack plan is out
    /// on the worker, a repack spreads its copies, or a growth waits for its
    /// swap. Until an outcome ends it, a batch carries no target and no pair;
    /// the delta nets in `pending_delta`.
    held: bool,
    /// Outcomes of the current hold, its request drain's included.
    hold_frames: u32,
    /// The current hold is a planned resize's.
    held_for_resize: bool,
    /// Outcomes in a row that left a sized growth waiting, the level unheld;
    /// `None` while none waits.
    growth_wait_frames: Option<u32>,
    /// The level streams beside the running one (`beside.rs`).
    beside: bool,
    permits_in_use: usize,
    /// Pairs yet to land of each batch of placed pairs out, oldest first:
    /// batches land whole and in order.
    placed_out: VecDeque<usize>,
    in_hand_bytes: u64,
    /// The host row for `in_hand_bytes`: the decoded pair bytes held for
    /// every pair in flight, ready, in a drain or placed and not landed,
    /// moved with that charge.
    in_hand_row: postretro_memory::HostRow,
    /// Band pairs' share of the permits and in-hand bytes.
    band_permits: usize,
    band_in_hand_bytes: u64,
    /// Slot texels of the band pairs in hand, per pool.
    band_committed_texels: PerPool<u64>,
    /// Slot texels of the mandatory and visible pairs in hand with no room
    /// reserved, per pool. The renderer places them before any band pair, so
    /// they come off band headroom; a reserved pair's room is off it already.
    never_refused_texels: PerPool<u64>,
    pool: LightmapPoolReport,
    refused_blocks: usize,
    /// A retarget left a resident block one a mirror's pair may take the place
    /// of: a refused one may be read again.
    mirror_room_opened: bool,
    /// Refused band blocks by the headroom that lifts them, per pool.
    refusal_index: refusal_lift::RefusalIndex,
    counters: LightmapResidencyCounters,
    residency: LightmapResidencyBytes,
    /// The latest demand update drew cells whose blocks have not yet been
    /// counted for visible misses.
    misses_due: bool,
    /// Demand has been derived from a view at least once. Until then an empty
    /// target set means "not yet asked", not "nothing to hold".
    demand_updated: bool,
    /// Reused by outcome validation.
    outcome_scratch: Vec<u32>,
    /// The counted frame [`FrameMarks`] belong to; advances at each count.
    miss_epoch: u32,
    /// Where the latest request pass stopped, for the miss causes.
    request_verdict: RequestPassVerdict,
    /// The renderer's cost a target unit, which sizes each play slice.
    slice_cost: SliceCost,
    /// The walk harness's fixed play slice size in place of the measured
    /// one; `None` is production.
    #[cfg(test)]
    pinned_slice_count: Option<usize>,
    /// The slice size the outstanding batch was built at.
    in_flight_slice: usize,
    /// The walk harness's in-hand pair byte total in place of
    /// [`MAX_IN_HAND_PAIR_BYTES`]; the band takes half. `None` is production.
    #[cfg(test)]
    in_hand_cap_override: Option<u64>,
}

impl std::fmt::Debug for LightmapResidencyController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightmapResidencyController")
            .field("generation", &self.generation)
            .field("blocks", &self.slots.len())
            .field("permits_in_use", &self.permits_in_use)
            .finish_non_exhaustive()
    }
}

impl LightmapResidencyController {
    /// `residency_set` and `cluster_hints` come from the same level as
    /// `source`. The set is read here for its shape and maximum lead, and
    /// borrowed again each frame through [`DemandFrame`].
    pub(crate) fn new(
        source: Arc<dyn LightmapBlockSource>,
        residency_set: &CellResidencySetSection,
        cluster_hints: Option<&ClusterHints>,
    ) -> Result<Self, LightmapResidencyError> {
        Self::with_clock(
            source,
            residency_set,
            cluster_hints,
            &ProcessGenerationClock,
        )
    }

    pub(crate) fn with_clock(
        source: Arc<dyn LightmapBlockSource>,
        residency_set: &CellResidencySetSection,
        cluster_hints: Option<&ClusterHints>,
        clock: &impl GenerationClock,
    ) -> Result<Self, LightmapResidencyError> {
        let generation = clock
            .take_generation()
            .filter(|&generation| generation != 0)
            .ok_or(LightmapResidencyError::GenerationExhausted)?;
        let map = LevelBlockMap::build(
            source.as_ref(),
            residency_set.camera_cell_count(),
            cluster_hints,
        )?;
        Ok(Self::over_block_map(source, residency_set, map, generation))
    }

    /// A controller over a block map the level's load already built (see
    /// [`LevelBlockMap::build`]) from the same `source` and `residency_set`.
    /// Fails only on what is not level data: the generation clock.
    pub(crate) fn with_block_map(
        source: Arc<dyn LightmapBlockSource>,
        residency_set: &CellResidencySetSection,
        map: LevelBlockMap,
    ) -> Result<Self, LightmapResidencyError> {
        let generation = ProcessGenerationClock
            .take_generation()
            .filter(|&generation| generation != 0)
            .ok_or(LightmapResidencyError::GenerationExhausted)?;
        Ok(Self::over_block_map(source, residency_set, map, generation))
    }

    fn over_block_map(
        source: Arc<dyn LightmapBlockSource>,
        residency_set: &CellResidencySetSection,
        map: LevelBlockMap,
        generation: u64,
    ) -> Self {
        let block_count = source.block_count();
        let demand = BlockDemand::new(&map);
        Self {
            content_tag: source.content_tag(),
            source,
            demand,
            camera_cell: None,
            expected_layers: PerPool::default(),
            lead: CellDemand::new(residency_set.max_lead).lead(),
            max_lead: residency_set.max_lead,
            targets: Arc::new(TargetSet::new(block_count)),
            generation,
            slots: vec![
                BlockSlot {
                    phase: BlockPhase::Absent,
                    target: None,
                    sent: None,
                    pending_delta: false,
                    waiting: false,
                    cut_since: None,
                    cut_wait_logged: false,
                    charge: PairCharge::None,
                    room_held: HeldRoom::default(),
                    optional_in_flight: false,
                    refused_headroom: PerPool::default(),
                    refused_by: PerPool::default(),
                    failures: 0,
                    marks: FrameMarks::default(),
                };
                map.block_count()
            ],
            map,
            ready: BTreeMap::new(),
            in_drain: Vec::new(),
            in_drain_waiters: Vec::new(),
            cut_queue: VecDeque::with_capacity(MAX_LIGHTMAP_PERMITS),
            pending_delta: BTreeSet::new(),
            request_order: Vec::new(),
            request_order_stale: true,
            requests_due: true,
            may_request: false,
            camera_set_only: false,
            reset: ResetSlices::new(block_count as usize),
            offered_slice: None,
            in_flight_sent: Vec::new(),
            in_flight_reset: false,
            drain_outstanding: false,
            held: false,
            hold_frames: 0,
            held_for_resize: false,
            growth_wait_frames: None,
            beside: false,
            permits_in_use: 0,
            placed_out: VecDeque::new(),
            in_hand_bytes: 0,
            in_hand_row: postretro_memory::HostRow::new("lightmap streaming", "pairs in hand"),
            band_permits: 0,
            band_in_hand_bytes: 0,
            band_committed_texels: PerPool::default(),
            never_refused_texels: PerPool::default(),
            pool: LightmapPoolReport::default(),
            refused_blocks: 0,
            mirror_room_opened: false,
            refusal_index: refusal_lift::RefusalIndex::default(),
            counters: LightmapResidencyCounters::default(),
            residency: LightmapResidencyBytes::default(),
            misses_due: false,
            demand_updated: false,
            outcome_scratch: Vec::new(),
            miss_epoch: 0,
            request_verdict: RequestPassVerdict::default(),
            slice_cost: SliceCost::default(),
            #[cfg(test)]
            pinned_slice_count: None,
            in_flight_slice: 0,
            #[cfg(test)]
            in_hand_cap_override: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// The block targets and classes the issuer's lightmap route reads.
    pub(crate) fn target_set(&self) -> &Arc<TargetSet> {
        &self.targets
    }

    /// Sets the lead a test-only camera-set update reads, as a frame from the
    /// stage would.
    #[cfg(test)]
    pub(crate) fn set_lead(&mut self, lead: u32) {
        self.lead = lead;
    }

    /// The lead L the latest demand used, in metres.
    pub(crate) fn lead_metres(&self) -> f32 {
        to_metres(self.lead)
    }

    /// The level's baked maximum lead in metres.
    pub(crate) fn max_lead_metres(&self) -> f32 {
        to_metres(self.max_lead)
    }

    pub(crate) fn counters(&self) -> LightmapResidencyCounters {
        let demand = self.demand.counters();
        LightmapResidencyCounters {
            baked_recomputes: demand.baked_recomputes,
            residency_lookups: demand.residency_lookups,
            ..self.counters
        }
    }

    pub(crate) fn residency_bytes(&self) -> LightmapResidencyBytes {
        self.residency
    }

    /// The pool shape from the renderer's latest outcome.
    pub(crate) fn pool_report(&self) -> LightmapPoolReport {
        self.pool
    }

    pub(crate) fn block_count(&self) -> usize {
        self.slots.len()
    }

    #[cfg(test)]
    pub(crate) fn phase(&self, block: u32) -> BlockPhase {
        self.slots[block as usize].phase
    }

    #[cfg(test)]
    pub(crate) fn target(&self, block: u32) -> Option<LightmapTarget> {
        self.slots[block as usize]
            .target
            .map(|target| target.wire(block))
    }

    #[cfg(test)]
    pub(crate) fn permits_in_use(&self) -> usize {
        self.permits_in_use
    }

    #[cfg(test)]
    pub(crate) fn in_hand_bytes(&self) -> u64 {
        self.in_hand_bytes
    }

    #[cfg(test)]
    pub(crate) fn in_hand_row(&self) -> &postretro_memory::HostRow {
        &self.in_hand_row
    }

    #[cfg(test)]
    pub(crate) fn band_in_hand_bytes(&self) -> u64 {
        self.band_in_hand_bytes
    }

    /// Sets the in-hand pair byte total new requests wait at, and the band's
    /// half of it; `None` restores production. The walk harness's lever.
    #[cfg(test)]
    pub(crate) fn set_in_hand_cap_override(&mut self, bytes: Option<u64>) {
        self.in_hand_cap_override = bytes;
        self.requests_due = true;
    }

    /// Pins the target units a play drain's slice carries, in place of the
    /// size the measured cost gives; settling still sends every unit. The
    /// walk harness's slice-count lever.
    #[cfg(test)]
    pub(crate) fn set_play_slice_count(&mut self, count: std::num::NonZeroUsize) {
        self.pinned_slice_count = Some(count.get());
    }

    /// The target units the next play drain's slice carries: the slice
    /// allotment over the renderer's estimated cost a unit, at least one,
    /// and [`TARGET_UNITS_PER_DRAIN`] until a cost is measured. Fixed when a
    /// batch is built, so the renderer applies every unit it is sent.
    pub(crate) fn play_slice_size(&self) -> usize {
        #[cfg(test)]
        if let Some(count) = self.pinned_slice_count {
            return count;
        }
        self.slice_cost.slice_size()
    }

    /// The target units the outstanding batch sent: what the renderer's
    /// outcome for it reports applied.
    #[cfg(test)]
    pub(crate) fn units_sent(&self) -> usize {
        self.in_flight_sent.len()
    }

    /// The renderer's cost a target unit as the controller estimates it, in
    /// picoseconds: the starting cost before any reading.
    #[cfg(test)]
    pub(crate) fn target_unit_cost_ps(&self) -> u64 {
        self.slice_cost.ps_per_unit()
    }

    /// Pair bytes in hand before new requests wait.
    #[cfg(not(test))]
    fn in_hand_cap(&self) -> u64 {
        MAX_IN_HAND_PAIR_BYTES
    }

    #[cfg(test)]
    fn in_hand_cap(&self) -> u64 {
        self.in_hand_cap_override.unwrap_or(MAX_IN_HAND_PAIR_BYTES)
    }

    /// Band pair bytes in hand before new band requests wait.
    #[cfg(not(test))]
    fn band_in_hand_cap(&self) -> u64 {
        MAX_BAND_IN_HAND_PAIR_BYTES
    }

    #[cfg(test)]
    fn band_in_hand_cap(&self) -> u64 {
        self.in_hand_cap_override
            .map_or(MAX_BAND_IN_HAND_PAIR_BYTES, |bytes| bytes / 2)
    }

    /// Capacities of every per-frame buffer, for the steady-frame proof.
    #[cfg(test)]
    pub(crate) fn buffer_capacities(&self) -> Vec<usize> {
        let mut capacities = self.demand.buffer_capacities().to_vec();
        capacities.extend([
            self.in_drain.capacity(),
            self.in_drain_waiters.capacity(),
            self.cut_queue.capacity(),
            self.request_order.capacity(),
            self.outcome_scratch.capacity(),
        ]);
        capacities
    }
}
