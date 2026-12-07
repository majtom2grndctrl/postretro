//! Lightmap residency controller: block targets, read requests, completions.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::collections::BTreeMap;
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

#[path = "drain.rs"]
mod drain;
#[path = "miss_causes.rs"]
mod miss_causes;
#[path = "preload.rs"]
mod preload;
#[path = "reads.rs"]
mod reads;

use miss_causes::{FrameMarks, RequestPassVerdict};
pub(crate) use preload::LightmapPreloadReads;
use reads::PairCharge;
#[cfg(test)]
#[path = "decode_tests.rs"]
mod decode_tests;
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
#[path = "reserved_room_tests.rs"]
mod reserved_room_tests;
#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "controller_threaded_tests.rs"]
mod threaded_tests;

/// A permit covers one block pair from request until install, refusal, or
/// discard.
pub(crate) const MAX_LIGHTMAP_PERMITS: usize = 32;
/// Issuer queue slots for lightmap submissions: one per permit. Every
/// submission is a read, and its pair holds its permit from the submission
/// until the frame admits its completion, which the issuer sends only after
/// taking the read off its queue. A permit therefore has at most one read
/// waiting in the queue, however slow a physical read is. A tier change
/// never uses the queue: the controller writes its block's class into the
/// target set, where the issuer and the decode pool read it.
pub(crate) const LIGHTMAP_QUEUE_CAPACITY: usize = MAX_LIGHTMAP_PERMITS;
/// Completion queue slots: one per permit. Every read submission completes
/// exactly once, and its pair holds a permit until the frame admits that
/// completion. So the completions not yet admitted never outnumber the
/// permits, and neither the issuer nor a decode thread ever waits on a full
/// queue. The one release ahead of the completion,
/// [`LightmapResidencyController::cancel_in_flight`], comes with a fresh queue
/// when the session detaches from its issuer, and with no further reads when
/// it declines.
pub(crate) const LIGHTMAP_COMPLETION_CAPACITY: usize = MAX_LIGHTMAP_PERMITS;
/// Pair bytes in hand (in flight, ready, or in a drain) before new requests
/// wait: four drains' worth. The first request is always allowed, so one
/// oversized pair still streams.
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

/// Where a block is between demand and the renderer's pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockPhase {
    Absent,
    /// Submitted to the issuer; one completion will arrive.
    InFlight,
    /// Both halves read, waiting for the shared drain budget.
    Ready,
    /// Handed to the renderer in the outstanding batch.
    InDrain,
    /// The renderer installed it; sampleable until evicted.
    Installed,
    /// A band pair the renderer had no room for. Not requested again
    /// until each pool that refused it reports room for one more of its slots
    /// than it had at refusal.
    Refused,
    /// The read, the decode, or the renderer's install failed. Not
    /// retried until the block leaves demand and returns, and then only once.
    Failed,
}

impl BlockPhase {
    /// Whether the pair is resident or on its way: read, being read, or in
    /// the renderer's hands. Only then is a held block raised to at least
    /// visible.
    fn holds_pair(self) -> bool {
        matches!(
            self,
            Self::InFlight | Self::Ready | Self::InDrain | Self::Installed
        )
    }
}

/// The halves of a block the renderer holds pool room for: reported band
/// headroom already leaves them out, so a pair in hand is not charged for them
/// again. A block can hold room in one pool only, or for one plane of two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct HeldRoom {
    lightmap: bool,
    planes: [bool; 2],
}

impl HeldRoom {
    /// Records one pool item's room, and whether that changed anything.
    fn set(&mut self, kind: PoolKind, item: u32, held: bool) -> bool {
        let half = match kind {
            PoolKind::Lightmap => &mut self.lightmap,
            PoolKind::Mask => &mut self.planes[mask_item_plane(item)],
        };
        std::mem::replace(half, held) != held
    }

    /// What a pair in hand still takes from each pool's headroom: its slots
    /// with no room held.
    fn unheld_texels(self, facts: &BlockFacts) -> PerPool<u64> {
        let held_mask: u64 = (0..2)
            .filter(|&plane| self.planes[plane])
            .map(|plane| facts.mask_plane_texels[plane])
            .sum();
        PerPool {
            lightmap: if self.lightmap {
                0
            } else {
                facts.texels.lightmap
            },
            mask: facts.texels.mask - held_mask,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct BlockSlot {
    phase: BlockPhase,
    target: Option<BlockTarget>,
    /// The target the renderer last accepted.
    sent: Option<LightmapTarget>,
    /// Queued in `pending_delta`.
    pending_delta: bool,
    /// What the pair is charged against while it is in hand.
    charge: PairCharge,
    room_held: HeldRoom,
    /// The in-flight read was requested optional and its block has not been
    /// promoted since: a promotion clears it and counts one in-flight lift.
    optional_in_flight: bool,
    /// Failures this generation; the first warns.
    failures: u8,
    /// Each pool's band headroom when the pair was refused.
    refused_headroom: PerPool<u64>,
    /// The pools that refused it: only their room can bring it back.
    refused_by: PerPool<bool>,
    /// This frame's drain and outcome verdicts, for its miss cause.
    marks: FrameMarks,
}

/// Cumulative since controller creation, except the `last_frame_*` gauges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LightmapResidencyCounters {
    pub(crate) baked_recomputes: u64,
    pub(crate) residency_lookups: u64,
    /// `target_set` plus `target_remove` entries emitted (reset excluded).
    pub(crate) target_deltas: u64,
    pub(crate) drains: u64,
    pub(crate) reads_requested: u64,
    pub(crate) installs: u64,
    pub(crate) refusals: u64,
    /// Pairs the renderer handed back unplaced: counted transient misses.
    pub(crate) deferrals: u64,
    pub(crate) evictions: u64,
    pub(crate) cancelled_reads: u64,
    pub(crate) failed_reads: u64,
    /// Pairs the renderer could not install (payload did not fill its
    /// block): a contract violation, handled as a failed read.
    pub(crate) failed_installs: u64,
    /// Reads that completed after their block left demand; dropped.
    pub(crate) departed_reads: u64,
    /// Completions from another generation or content; dropped.
    pub(crate) stale_completions: u64,
    /// Completions for a block with no read in flight; dropped.
    pub(crate) duplicate_completions: u64,
    /// Reads requested optional whose block became mandatory or visible
    /// while in flight, each counted once: their pending read or queued
    /// decode is lifted in place. Promotions of pairs in hand count nothing
    /// here.
    pub(crate) lifted_in_flight: u64,
    /// Batches the renderer failed and rolled back.
    pub(crate) aborted_drains: u64,
    /// Visible misses, in two buckets of block-frames drawn on any frame
    /// that draws cells, counted after the frame's drain. A block may land in
    /// both. Outside the baked set: drawn while not mandatory at lead L,
    /// resident or not; this is the check on the baked set's dilation.
    pub(crate) drawn_outside_baked_set: u64,
    /// Drawn while not installed, whatever its class: the stream lagged, or
    /// a non-portal frame drew a block it may not read.
    pub(crate) drawn_not_resident: u64,
    pub(crate) last_frame_drawn_outside_baked_set: u32,
    pub(crate) last_frame_drawn_not_resident: u32,
    /// `drawn_not_resident` by cause; each block-frame lands in one bucket.
    pub(crate) miss_buckets: LightmapMissBuckets,
    pub(crate) last_frame_miss_buckets: LightmapMissBuckets,
}

/// Gauges of what is resident and what the current camera cell's mandatory
/// set (lead L plus the pins) needs, in upload bytes per section: id 22
/// (irradiance plus direction) and id 42 (its present planes). Kept
/// incrementally on install, eviction and retarget, never recomputed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LightmapResidencyBytes {
    pub(crate) resident_blocks: u32,
    pub(crate) resident_lightmap_bytes: u64,
    pub(crate) resident_shadowmask_bytes: u64,
    pub(crate) mandatory_blocks: u32,
    pub(crate) mandatory_lightmap_bytes: u64,
    pub(crate) mandatory_shadowmask_bytes: u64,
}

impl LightmapResidencyBytes {
    fn add_resident(&mut self, facts: &BlockFacts) {
        self.resident_blocks += 1;
        self.resident_lightmap_bytes += facts.lightmap_bytes;
        self.resident_shadowmask_bytes += facts.shadowmask_bytes;
    }

    fn remove_resident(&mut self, facts: &BlockFacts) {
        self.resident_blocks -= 1;
        self.resident_lightmap_bytes -= facts.lightmap_bytes;
        self.resident_shadowmask_bytes -= facts.shadowmask_bytes;
    }

    fn add_mandatory(&mut self, facts: &BlockFacts) {
        self.mandatory_blocks += 1;
        self.mandatory_lightmap_bytes += facts.lightmap_bytes;
        self.mandatory_shadowmask_bytes += facts.shadowmask_bytes;
    }

    fn remove_mandatory(&mut self, facts: &BlockFacts) {
        self.mandatory_blocks -= 1;
        self.mandatory_lightmap_bytes -= facts.lightmap_bytes;
        self.mandatory_shadowmask_bytes -= facts.shadowmask_bytes;
    }
}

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
    pending_delta: Vec<u32>,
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
    needs_target_reset: bool,
    drain_outstanding: bool,
    permits_in_use: usize,
    in_hand_bytes: u64,
    /// The host row for `in_hand_bytes`: the decoded pair bytes held for
    /// every pair in flight, ready or in a drain, moved with that charge.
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
            pending_delta: Vec::new(),
            request_order: Vec::new(),
            request_order_stale: true,
            requests_due: true,
            may_request: false,
            camera_set_only: false,
            needs_target_reset: true,
            drain_outstanding: false,
            permits_in_use: 0,
            in_hand_bytes: 0,
            in_hand_row: postretro_memory::HostRow::new("lightmap streaming", "pairs in hand"),
            band_permits: 0,
            band_in_hand_bytes: 0,
            band_committed_texels: PerPool::default(),
            never_refused_texels: PerPool::default(),
            pool: LightmapPoolReport::default(),
            refused_blocks: 0,
            counters: LightmapResidencyCounters::default(),
            residency: LightmapResidencyBytes::default(),
            misses_due: false,
            demand_updated: false,
            outcome_scratch: Vec::new(),
            miss_epoch: 0,
            request_verdict: RequestPassVerdict::default(),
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
            self.pending_delta.capacity(),
            self.request_order.capacity(),
            self.outcome_scratch.capacity(),
        ]);
        capacities
    }

    /// Applies one frame's visibility: recomputes baked demand only when the
    /// camera cell or lead changed, updates visible demand on a portal walk,
    /// and retargets every changed block. A non-portal frame keeps a drawn
    /// block whose pair is resident or on its way, as visible or, when demand
    /// names it so, mandatory, and reads only the camera cell's baked set.
    /// The frame's drawn blocks are counted for visible misses by
    /// [`Self::count_visible_misses`], after the frame's drain.
    pub(crate) fn update(&mut self, frame: DemandFrame<'_>) {
        self.lead = frame.lead;
        self.camera_cell = Some(frame.camera_cell);
        self.may_request = self.demand.update(&self.map, frame);
        self.camera_set_only = !frame.is_portal_walk();
        self.retarget_dirty();
        self.misses_due = frame.draws_cells();
        self.demand_updated = true;
    }

    /// The camera cell's baked set plus every drawn cell's blocks as visible,
    /// whatever the visibility path. Capture's fixed view and every Settling
    /// frame use it: both wait on the full view before presenting, so they are
    /// exempt from the in-play rule that a non-portal frame reads only the
    /// camera cell's baked set.
    pub(crate) fn update_capture_view(&mut self, frame: DemandFrame<'_>) {
        self.lead = frame.lead;
        self.camera_cell = Some(frame.camera_cell);
        self.demand.update_capture_view(&self.map, frame);
        self.may_request = true;
        self.camera_set_only = false;
        self.retarget_dirty();
        self.misses_due = frame.draws_cells();
        self.demand_updated = true;
    }

    /// Demand from `camera_cell`'s baked set within lead L plus the pins, with
    /// no drawn cells. Test-only: a level entry demands through Settling's
    /// frames instead.
    #[cfg(test)]
    pub(crate) fn update_camera_set(
        &mut self,
        residency_set: &CellResidencySetSection,
        camera_cell: u32,
    ) {
        self.camera_cell = Some(camera_cell);
        self.demand
            .update_camera_set(&self.map, self.lead, residency_set, camera_cell);
        self.may_request = true;
        self.camera_set_only = true;
        self.retarget_dirty();
        self.demand_updated = true;
    }

    /// Whether the camera cell's mandatory set (every block within lead L of
    /// it, plus the pinned blocks) is installed, as of the latest demand
    /// update. Visible and band blocks do not count. A mandatory block whose
    /// pair failed stays unsettled: it cannot become resident this
    /// generation. Test-only; the settle chokepoint asks
    /// [`Self::unsettled_blocks`].
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        self.demand.demanded_blocks(&self.map).all(|block| {
            let slot = &self.slots[block as usize];
            slot.target
                .is_none_or(|target| target.class != LightmapBlockClass::Mandatory)
                || slot.phase == BlockPhase::Installed
        })
    }

    /// The latest frame's drawn blocks are not counted as visible misses:
    /// a settling frame presents nothing.
    pub(crate) fn discard_frame_misses(&mut self) {
        self.misses_due = false;
    }

    /// Settle-set blocks not installed, as of the latest demand update: every
    /// mandatory block and every visible (drawn) one. Under
    /// [`Self::update_capture_view`] demand, which Settling uses, that is
    /// every block the view draws on any visibility path. `None` before the
    /// first demand update. A failed pair stays unsettled; the settle timeout
    /// bounds it.
    pub(crate) fn unsettled_blocks(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            self.slots
                .iter()
                .filter(|slot| {
                    slot.target.is_some_and(|target| {
                        matches!(
                            target.class,
                            LightmapBlockClass::Mandatory | LightmapBlockClass::Visible
                        )
                    }) && slot.phase != BlockPhase::Installed
                })
                .count()
        })
    }

    /// The settle set's size: every mandatory and visible block, installed
    /// or not, as of the latest demand update; `None` before the first. The
    /// Settling log reports its peak.
    pub(crate) fn settle_set_blocks(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            self.slots
                .iter()
                .filter(|slot| {
                    slot.target.is_some_and(|target| {
                        matches!(
                            target.class,
                            LightmapBlockClass::Mandatory | LightmapBlockClass::Visible
                        )
                    })
                })
                .count()
        })
    }

    /// How many blocks of `cells` lie outside the camera cell's baked set
    /// and the pins, as of the latest demand update: blocks only a drawn-cell
    /// demand holds. `None` before the first update. Cells past the map hold
    /// no block. Settling reports it over the mirror-only cells.
    pub(crate) fn blocks_outside_camera_set(
        &self,
        cells: impl IntoIterator<Item = u32>,
    ) -> Option<usize> {
        self.demand_updated.then(|| {
            cells
                .into_iter()
                .flat_map(|cell| self.map.blocks_of_cell(cell))
                .filter(|&block| !self.demand.in_camera_set(&self.map, block))
                .count()
        })
    }

    fn retarget_dirty(&mut self) {
        for index in 0..self.demand.dirty_len() {
            let block = self.demand.dirty_at(index);
            let mut next = self.demand.target(&self.map, block);
            if self.demand.is_held(block) && self.slots[block as usize].phase.holds_pair() {
                next = Some(BlockTarget::held(next));
            }
            self.retarget(block, next);
        }
        self.demand.clear_dirty();
    }

    fn retarget(&mut self, block: u32, next: Option<BlockTarget>) {
        let index = block as usize;
        let previous = self.slots[index].target;
        if previous == next {
            return;
        }
        let mandatory = |target: Option<BlockTarget>| {
            target.is_some_and(|t| t.class == LightmapBlockClass::Mandatory)
        };
        match (mandatory(previous), mandatory(next)) {
            (false, true) => self.residency.add_mandatory(self.map.facts(block)),
            (true, false) => self.residency.remove_mandatory(self.map.facts(block)),
            _ => {}
        }
        self.slots[index].target = next;
        if next.is_some_and(|target| target.class != LightmapBlockClass::Band) {
            self.promote_in_hand(block);
        }
        self.targets
            .set(block, next.map(|target| target.drain_class));
        match (next, self.slots[index].phase) {
            (None, BlockPhase::Refused) => {
                self.refused_blocks -= 1;
                self.slots[index].phase = BlockPhase::Absent;
            }
            (None, BlockPhase::Failed) if self.slots[index].failures < MAX_BLOCK_FAILURES => {
                self.slots[index].phase = BlockPhase::Absent;
            }
            (None, BlockPhase::Ready) => {
                // Left demand before its drain: release its buffers now.
                self.ready.remove(&block);
                self.release_in_hand(block);
                self.slots[index].phase = BlockPhase::Absent;
                self.counters.departed_reads += 1;
            }
            (Some(target), BlockPhase::Refused) if target.class != LightmapBlockClass::Band => {
                self.refused_blocks -= 1;
                self.slots[index].phase = BlockPhase::Absent;
            }
            // In flight: the issuer cancels it, or admission discards it.
            // In a drain or installed: the renderer frees it at the drain
            // that carries the removal.
            _ => {}
        }
        if !self.slots[index].pending_delta {
            self.slots[index].pending_delta = true;
            self.pending_delta.push(block);
        }
        self.request_order_stale = true;
        self.requests_due = true;
    }
}
