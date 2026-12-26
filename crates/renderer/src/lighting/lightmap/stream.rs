// Streamed lightmap and mask pools, GPU half: the placement model, each pool's
// live and retiring texture generations, the vertex block table, and each drain.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

mod awaited;
#[cfg(test)]
mod compaction_timing_measurement;
mod counters;
mod drain_phases;
mod execute;
mod first_generation;
mod growth;
#[cfg(test)]
mod growth_ledger;
#[cfg(test)]
mod install_cost_measurement;
mod install_job;
#[cfg(test)]
mod install_timing_measurement;
mod landing;
mod plan_worker;
mod planning;
mod pool_rows;
mod resize;
#[cfg(test)]
mod tests;
mod textures;

use crate::render::gpu_create::GpuCreate;
use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture, LevelSetId};
use std::fmt;
use std::sync::Arc;

use postretro_level_format::lightmap::{LIGHTMAP_POOL_LAYER_EDGE, LightmapHeader};
use postretro_level_loader::{LightmapDrainBatch, LightmapDrainOutcome};
use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits};
use postretro_render_cpu::lightmap_pool::{
    BLOCK_TABLE_ENTRY_BYTES, GrowthHold, LightmapBudgetLimits, LightmapBudgetStep,
    LightmapPoolModel, PerPool, PoolKind, RESET_CLEARS_PER_DRAIN, payload_mismatch,
};
use postretro_render_cpu::streaming_ledger::LIGHTMAP_DRAIN_SHARE;

use awaited::RoomChanges;
pub(crate) use counters::LightmapDrainWork;
pub use counters::LightmapStreamCounters;
pub use drain_phases::LightmapDrainPhase;
use growth::GrowthLane;
use landing::LightmapStream;
use plan_worker::PlanWorker;
#[cfg(test)]
pub(crate) use planning::PlanLanding;
use pool_rows::PoolPeaks;
use resize::PlannedResizes;
pub use resize::{
    LightmapPoolResize, LightmapPoolResizeEnd, LightmapPoolStep, LightmapPoolStepCause,
};
use textures::{PoolGeneration, PoolTextures};

use super::StreamingPoolPlan;
use super::pool::{PoolFormat, PoolPlane};
use crate::render::StagingPool;

/// Bytes each warmed staging buffer holds: the largest install drain measured
/// on the stress map, about 3.5 MiB, rounded up to its 4 MiB size class.
const WARM_STAGING_BYTES: u64 = 4 * 1024 * 1024;
/// Staging buffers warmed at level install: the most the pool held free at
/// once at an acquire on the measured runs.
const WARM_STAGING_BUFFERS: usize = 4;
/// What a level that streams its lightmap keeps for that from its install.
pub(crate) const WARM_STAGING_TOTAL_BYTES: u64 = WARM_STAGING_BYTES * WARM_STAGING_BUFFERS as u64;

/// A play drain's frame-thread time for its budgeted steps: the lightmap's
/// 1.7 ms CPU share of the frame's streaming budget, less the 1.14 ms worst
/// frame-thread work outside those steps (Mac, the slower machine), which the
/// frame's ledger allows a drain's fixed work. The
/// figures are in the brief's plan.md (Measurements, "Figures for part 2",
/// under "Checkpoint 2, permit returned at placement"):
/// `context/plans/done/streaming-frame-bounds--lightmap-and-probes/plan.md`.
/// A lifted drain, preload's or capture's, has none.
pub const LIGHTMAP_DRAIN_TIME_BUDGET: std::time::Duration = LIGHTMAP_DRAIN_SHARE.budget;

// The clearing ceiling is one warmed staging buffer of entries.
const _: () =
    assert!(WARM_STAGING_BYTES as usize / BLOCK_TABLE_ENTRY_BYTES == RESET_CLEARS_PER_DRAIN);

/// The renderer's play-drain limits: the wall clock, the time budget and the
/// structural ceilings.
pub(crate) fn lightmap_drain_limits() -> LightmapBudgetLimits {
    BudgetLimits {
        time: LIGHTMAP_DRAIN_TIME_BUDGET,
        clock: BudgetClock::Wall,
        ceilings: LightmapBudgetStep::CEILINGS,
    }
}

/// A drain the renderer refused. No variant leaves any of the drain's own
/// plan in the pools, the table or the model, and none of it was asked for,
/// unless the stream itself failed. What the drain did for earlier ones before
/// it planned stands: the batch it landed, with its installs, its table writes
/// or a grown generation's whole swap, and any retirement it released. The
/// next drain that succeeds reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LightmapResidencyDrainError {
    /// The set does not stream its lightmap.
    NotStreaming,
    /// No built set holds the key: it was released, or never built. Says
    /// nothing of whether its level streams.
    UnknownSet(LevelSetId),
    /// The batch broke the drain contract: identity, block ids or ordering.
    InvalidBatch(String),
    /// The batch belongs to an older generation: a previous level's, or one
    /// this level has moved past.
    StaleGeneration { current: u64, received: u64 },
    /// A new generation must open with a target reset.
    GenerationResetRequired { current: u64, received: u64 },
    /// Growth needs more array layers (spare included) than the device has.
    /// The model plans within the device limit and defers a pair past it, so
    /// this means the model and the device disagree.
    GpuCapacity {
        required_layers: u32,
        max_layers: u32,
    },
    /// A batch failed to build, or the stream thread is gone. Fatal: no
    /// batch lands after it.
    Stream(String),
}

impl fmt::Display for LightmapResidencyDrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStreaming => write!(f, "the level set does not stream its lightmap"),
            Self::UnknownSet(set) => write!(f, "no built level set holds {set:?}"),
            Self::InvalidBatch(reason) => write!(f, "invalid lightmap drain batch: {reason}"),
            Self::StaleGeneration { current, received } => write!(
                f,
                "lightmap drain generation {received} is stale (renderer is at {current})"
            ),
            Self::GenerationResetRequired { current, received } => write!(
                f,
                "lightmap drain generation {received} (renderer at {current}) must open with a \
                 target reset"
            ),
            Self::GpuCapacity {
                required_layers,
                max_layers,
            } => write!(
                f,
                "lightmap pool growth needs {required_layers} array layers, device allows \
                 {max_layers}"
            ),
            Self::Stream(reason) => write!(f, "lightmap stream failed: {reason}"),
        }
    }
}

impl std::error::Error for LightmapResidencyDrainError {}

/// What a hold's waiters brought in one batch: pairs, and their bytes.
#[derive(Debug, Clone, Copy, Default)]
struct WaiterLoad {
    pairs: u64,
    bytes: u64,
}

impl WaiterLoad {
    fn of(batch: &LightmapDrainBatch) -> Self {
        let mut load = Self::default();
        for prepared in &batch.ready {
            if batch.waiters.binary_search(&prepared.block).is_ok() {
                load.pairs += 1;
                load.bytes += install_job::payload_bytes(&prepared.payload) as u64;
            }
        }
        load
    }
}

/// What a successful drain changed outside the state itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DrainEffects {
    /// A new generation replaced one pool's live textures: group 4 must
    /// rebind.
    pub(crate) pool_replaced: bool,
    /// A shrink replaced the block table with its pool's textures: group 6
    /// must rebind with group 4.
    pub(crate) table_replaced: bool,
    /// The byte meter changed: growth, or a retirement released.
    pub(crate) meter_changed: bool,
}

/// One level's streamed lightmap and mask pools.
///
/// Owned by `LightmapResources` for the level's lifetime. Level unload or
/// reload drops it, and with it each pool's textures and the block table. A
/// retiring generation, whether or not its release has fired (the queue
/// callback holds only a flag), and any generation on its way drop on the
/// upload thread's in-play lane.
pub(crate) struct LightmapStreamState {
    model: LightmapPoolModel,
    header: LightmapHeader,
    format: PoolFormat,
    content_tag: [u8; 32],
    first_generation_layers: PerPool<u32>,
    max_array_layers: u32,
    /// Generation of the last accepted batch; 0 before the first. One
    /// generation is one controller: a batch under a new one comes from a
    /// fresh controller that holds nothing resident.
    generation: u64,
    /// Highest generation accepted before these pools were last built, by a
    /// level install or a restore. A batch at or below it is from before then.
    generation_floor: u64,
    /// Each pool's generations, `None` for a pool with nothing to hold: a
    /// mask pool of a level with no id 42, or with no present plane.
    pools: PerPool<Option<PoolGeneration>>,
    /// Each pool's peaks, raised as drains land and reset only by a window
    /// snapshot (`pool_rows.rs`).
    high_water: PerPool<PoolPeaks>,
    /// The block table drawn from: the live pools' addresses.
    table: GpuBuffer,
    /// The table with no block resident, as a shrink's second one starts.
    blank_table: Arc<[u8]>,
    /// The batches out on the renderer's stream thread (`landing.rs`).
    stream: LightmapStream,
    /// Warmed at level install, until the stream lane takes it.
    staging: Option<StagingPool>,
    /// What landings changed outside the state since the last drain that
    /// succeeded.
    landed_effects: DrainEffects,
    /// What the last drain landed and asked of the GPU.
    drain_work: LightmapDrainWork,
    failed_scratch: Vec<u32>,
    counters: LightmapStreamCounters,
    /// Where the drain's phase clock last stopped (`drain_phases.rs`).
    phase_mark: Option<std::time::Instant>,
    /// Each pool whose deferral at the device's layer limit was logged for this
    /// level.
    device_limit_warned: PerPool<bool>,
    /// The last drain ended a level hold: the next batch carries the delta
    /// withheld during it.
    post_hold_due: bool,
    /// The level's planning worker, and when its chains land under test.
    planner: PlanWorker,
    #[cfg(test)]
    landing: PlanLanding,
    /// The worker's result for the request out, held until the landing
    /// policy offers it.
    waiting_chain: Option<postretro_render_cpu::lightmap_pool::PlannedChain>,
    /// `counters.drains` after the drain that asked for the chain out.
    plan_requested_at: u64,
    /// The planning worker died: the level plans its chains in the drain.
    planner_lost: bool,
    /// Each pool's next generation on its way from the upload thread, and
    /// the drops of those that leave.
    growth: GrowthLane,
    /// What the level's caller asked of each pool's size (`resize.rs`).
    resizes: PlannedResizes,
    /// Room that changed in steps no drain reported (`awaited.rs`).
    owed_room: PerPool<RoomChanges>,
    /// The next execution refuses its plan before asking for it, as a pool
    /// past the device limit would.
    #[cfg(test)]
    fail_next_execute: bool,
}

impl LightmapStreamState {
    /// Build the model and each pool's first generation: `layers() + 1` array
    /// layers for a pool that has layers (the spare included, never a second
    /// pool; a pool with none has no generation and no spare), and the whole table,
    /// every real block non-resident and entry 0 the "none" entry. Every pool
    /// layer is zeroed through `writes`, so on the upload thread no frame
    /// clears one.
    pub(crate) fn new(
        device: &GpuDevice,
        writes: &dyn QueueWrites,
        plan: &StreamingPoolPlan,
        generation_floor: u64,
    ) -> Self {
        // The spare layer takes one of the device's array layers. Level data
        // cannot reach the `expect` below: only `plan_streaming_pool` builds a
        // `StreamingPoolPlan`, after its `place_pool` placed these same
        // extents with this same alignment (`block_alignment()` is at least 4,
        // so the model's `max(1)` changes nothing) and refused the level
        // otherwise. `with_layer_limit` fails only when that placement does,
        // or a mask plane misses a layer, which its all-resident pack of each
        // plane at its own extent refused first.
        let mut model = LightmapPoolModel::with_layer_limit(
            plan.demand.clone(),
            LIGHTMAP_POOL_LAYER_EDGE,
            plan.first_generation_layers,
            plan.max_array_layers.saturating_sub(1),
        )
        .expect("plan_streaming_pool checked that every block fits a pool layer");
        // Repack and growth chains run on the level's planning worker, and
        // each growth spreads across drains behind the upload thread. Until
        // told otherwise (`hold_growth`) the level streams alone, and holds
        // from a growth's plan to its swap.
        model.plan_off_thread();
        model.spread_growth();
        model.land_slices_later();
        // Play drains run on the frame's time budget.
        model.budget_drains(lightmap_drain_limits());
        let format = PoolFormat::from_header(&plan.header);
        let pools = PerPool::from_fn(|kind| {
            let pool = model.pool(kind);
            (pool.layers() > 0).then(|| {
                let array_layers = pool.spare_layer() + 1;
                let textures = PoolTextures::new(device, kind, format, array_layers);
                textures.zero_layers(0, array_layers, writes);
                PoolGeneration::new(textures)
            })
        });
        let blank_table: Arc<[u8]> = model.table_bytes().into();
        let table = block_table(device, &blank_table);
        let counters = LightmapStreamCounters {
            pool_texture_sets: PerPool::from_fn(|kind| model.pool(kind).texture_allocations()),
            pool_layers: PerPool::from_fn(|kind| model.pool(kind).layers()),
            active_pool_bytes: PerPool::from_fn(|kind| {
                pools[kind]
                    .as_ref()
                    .map_or(0, |generation| generation.live.bytes())
            }),
            table_entries_written: (blank_table.len() / BLOCK_TABLE_ENTRY_BYTES) as u64,
            ..LightmapStreamCounters::default()
        };
        log::info!(
            "[Renderer] Lightmap pools (streamed): {} cell block(s), first generation {} lightmap \
             layer(s) and {} mask layer(s) of {}², each pool with layers plus a spare, shadowmask {}",
            plan.demand.block_count(),
            model.pool(PoolKind::Lightmap).layers(),
            model.pool(PoolKind::Mask).layers(),
            LIGHTMAP_POOL_LAYER_EDGE,
            if pools.mask.is_some() {
                "resident"
            } else {
                "placeholder"
            },
        );
        Self {
            model,
            header: plan.header,
            format,
            content_tag: plan.content_tag,
            first_generation_layers: plan.first_generation_layers,
            max_array_layers: plan.max_array_layers,
            generation: 0,
            generation_floor,
            pools,
            high_water: PerPool::from_fn(|_| PoolPeaks::default()),
            table,
            blank_table,
            stream: LightmapStream::default(),
            staging: Some(StagingPool::new(device)),
            landed_effects: DrainEffects::default(),
            drain_work: LightmapDrainWork::default(),
            failed_scratch: Vec::new(),
            counters,
            phase_mark: None,
            device_limit_warned: PerPool::both(false),
            post_hold_due: false,
            planner: PlanWorker::spawn(),
            #[cfg(test)]
            landing: PlanLanding::FirstReady,
            waiting_chain: None,
            plan_requested_at: 0,
            planner_lost: false,
            growth: GrowthLane::new(),
            resizes: PlannedResizes::new(plan),
            owed_room: PerPool::default(),
            #[cfg(test)]
            fail_next_execute: false,
        }
    }

    /// Fill the staging pool at level install, so the install pays buffer
    /// creation off the frame and play's drains reuse instead of creating (a
    /// drain after a hold stages its waiters whole).
    pub(crate) fn warm_staging(&mut self, device: &GpuDevice) {
        if let Some(staging) = self.staging.as_mut() {
            staging.warm(device, WARM_STAGING_BYTES, WARM_STAGING_BUFFERS);
        }
    }

    fn live_texture(&self, plane: PoolPlane) -> Option<&GpuTexture> {
        self.pools[plane.pool()]
            .as_ref()
            .map(|generation| generation.live.plane(plane))
    }

    pub(crate) fn irradiance(&self) -> &GpuTexture {
        self.live_texture(PoolPlane::Irradiance)
            .expect("a streamed level keeps its lightmap pool")
    }

    pub(crate) fn direction(&self) -> &GpuTexture {
        self.live_texture(PoolPlane::Direction)
            .expect("a streamed level keeps its lightmap pool")
    }

    /// The mask pool's live texture, `None` where the placeholder binds.
    pub(crate) fn shadowmask(&self) -> Option<&GpuTexture> {
        self.live_texture(PoolPlane::Shadowmask)
    }

    pub(crate) fn table(&self) -> &GpuBuffer {
        &self.table
    }

    /// The highest generation this level or an earlier one accepted; the
    /// next level install or restore rejects batches at or below it.
    pub(crate) fn generation_high_water(&self) -> u64 {
        self.generation.max(self.generation_floor)
    }

    /// Both pools' retiring bytes: one pool's release leaves the other's.
    pub(crate) fn retiring_bytes(&self) -> u64 {
        self.counters.retiring_pool_bytes.total()
    }

    pub(crate) fn counters(&self) -> LightmapStreamCounters {
        let (stream_wait_pairs, batches_out) = self.stream.wait();
        LightmapStreamCounters {
            stream_wait_pairs,
            batches_out,
            ..self.counters
        }
    }

    /// Run one drain: validate, land what the stream thread built for an
    /// earlier one, release each pool's completed retirement, plan, then ask
    /// for the plan's batch (repack moves through each pool's spare layer,
    /// pair uploads, table writes, and a size change's slice). The frame thread
    /// stages no byte and records no copy. A pair is installed, and its entry
    /// repoints, in the later drain that lands its batch.
    ///
    /// A pair whose payload does not match its block fails whole: none of its
    /// planes upload and its entry stays non-resident. It is reported in
    /// `failed`, its payload dropped. Deferred pairs are returned owned.
    ///
    /// A batch under a new generation, after the first, comes from a new
    /// controller, which holds nothing resident. Its drain starts from an
    /// empty residency, with no eviction reported, while the textures and
    /// any retiring generation stand: its pairs may take any rect. The old
    /// entries turn non-resident over the drains that follow, a bounded
    /// slice a drain, and in the submission whose upload takes a rect one
    /// addresses; until then each samples its own texels. The app keeps one
    /// controller per level install where it can; this keeps the pool in
    /// step when it replaces one mid-level.
    pub(crate) fn drain(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        mut batch: LightmapDrainBatch,
    ) -> Result<(LightmapDrainOutcome, DrainEffects), LightmapResidencyDrainError> {
        self.run_drain(device, queue, &mut batch)?;
        // What landed stands even in a drain that failed after it, so a
        // failed drain leaves its effects to the next.
        let effects = std::mem::take(&mut self.landed_effects);
        self.end_phase(LightmapDrainPhase::Other);
        let outcome = self.outcome(batch);
        self.end_phase(LightmapDrainPhase::Outcome);
        Ok((outcome, effects))
    }

    /// [`Self::drain`] up to what it reports.
    fn run_drain(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        batch: &mut LightmapDrainBatch,
    ) -> Result<(), LightmapResidencyDrainError> {
        // Every byte of lightmap streaming work this drain does on the frame
        // thread counts here (tests); the stream thread counts its own.
        #[cfg(test)]
        let _streaming = crate::render::uploads::work_counters::scope();
        self.drain_work = LightmapDrainWork::default();
        self.open_phases();
        batch
            .validate_contract(self.model.block_count(), self.content_tag)
            .map_err(|error| LightmapResidencyDrainError::InvalidBatch(error.to_string()))?;
        self.check_generation(batch)?;
        let from_empty = self.generation != 0 && batch.generation != self.generation;
        // While the level holds still the controller sends nothing for the
        // pools; a new generation's reset ends the hold instead.
        if !from_empty && self.model.level_held() && batch.carries_work() {
            return Err(LightmapResidencyDrainError::InvalidBatch(
                "a target or pair reached the level while its pools are held".into(),
            ));
        }

        // What the stream thread built lands first, in request order, each
        // batch whole. An old controller's batches land too, ahead of the
        // new one's reset, and report nothing to it.
        if from_empty {
            self.stream.forget_controller();
            self.owed_room = PerPool::default();
        }
        let was_held = self.model.level_held();
        self.end_phase(LightmapDrainPhase::Other);
        self.land_stream(queue, batch.bounds)?;
        if was_held && !from_empty {
            self.model.hold_through_next_drain();
        }

        self.release_retirements();

        // A chain the worker returned lands in this drain, as the landing
        // policy allows, and a generation the upload thread finished is
        // offered. Nothing here waits on either.
        self.offer_plan_results();
        let given_up = self
            .growth
            .poll(&mut self.model, &mut self.counters, batch.bounds);
        self.resizes.note_given_up(given_up);
        self.end_phase(LightmapDrainPhase::PoolGrowth);
        let plans_before = self.model.plan_counts();
        let started = std::time::Instant::now();
        if from_empty {
            self.model.plan_batch_from_empty(batch);
        } else {
            self.model.plan_batch(batch);
        }
        self.end_plan_phase();
        self.fail_mismatched_payloads(batch);
        let waiters = WaiterLoad::of(batch);
        let held = (was_held && !from_empty) || self.model.level_held();
        self.end_phase(LightmapDrainPhase::Other);
        let executed = match self.execute(device, queue, &mut batch.ready, held) {
            Ok(executed) => executed,
            Err(error) => {
                self.model.abort_drain();
                return Err(error);
            }
        };
        self.end_phase(LightmapDrainPhase::StreamSend);
        self.generation = batch.generation;
        self.record_drain(executed, started);
        self.end_phase(LightmapDrainPhase::Other);
        // Nothing can fail the drain now: its chain and growth requests go out,
        // never before. The peaks read first, so they hold a generation this
        // drain received and then drops.
        self.hand_out_plan(plans_before);
        self.observe_pool_high_water();
        self.hand_out_growth(device, queue);
        self.note_resize_ends(from_empty);
        self.note_drain_work();
        self.end_phase(LightmapDrainPhase::PoolGrowth);
        self.record_hold(batch, waiters, was_held && !from_empty);
        self.warn_device_limit_once();
        Ok(())
    }

    /// Each replaced generation the GPU is done with leaves.
    fn release_retirements(&mut self) {
        for kind in PoolKind::ALL {
            let Some(generation) = self.pools[kind].as_mut() else {
                continue;
            };
            // Its drop queues on the upload thread's in-play lane, ahead of
            // the pool's next creation.
            if let Some(retired) = generation.take_completed() {
                self.growth.retire(kind, retired);
                self.model.release_retirement(kind);
                self.counters.retiring_pool_bytes[kind] = 0;
                self.landed_effects.meter_changed = true;
            }
            debug_assert_eq!(self.model.retiring(kind), generation.retiring.is_some());
        }
    }

    /// Count the level hold this drain left, and what the first batch after
    /// one carried: the withheld target delta and the waiters' uncharged
    /// bytes. `was_held`: the level was held before this drain, and no new
    /// generation's reset ended the hold.
    fn record_hold(&mut self, batch: &LightmapDrainBatch, waiters: WaiterLoad, was_held: bool) {
        let held = self.model.level_held();
        let c = &mut self.counters;
        c.held_drains += u64::from(held);
        if std::mem::take(&mut self.post_hold_due) {
            let reset = batch.target_reset.as_ref().map_or(0, Vec::len);
            c.post_hold_target_deltas +=
                (reset + batch.target_set.len() + batch.target_remove.len()) as u64;
        }
        c.waiter_pairs += waiters.pairs;
        c.waiter_bytes += waiters.bytes;
        self.post_hold_due = was_held && !held;
    }

    /// A deferral at the device limit repeats every drain the same blocks
    /// stay wanted, so it is logged once per pool per level, as the lasting
    /// miss it is; `deferred_pairs` still counts each one. A pool held at its
    /// live layers after a given-up growth defers the same way, and its
    /// give-up was logged instead.
    fn warn_device_limit_once(&mut self) {
        for kind in PoolKind::ALL {
            let limited =
                self.model.plan().pools[kind].device_limited && !self.model.growth_abandoned(kind);
            if !limited || self.device_limit_warned[kind] {
                continue;
            }
            self.device_limit_warned[kind] = true;
            self.log_device_limit(kind);
        }
    }

    /// Whether a pool can grow no further on this device while blocks wait
    /// for it: at the array-layer limit, or its growth given up. The gate
    /// says so between plans, when the last plan's own flag may not.
    pub(super) fn past_device_limit(&self) -> bool {
        PoolKind::ALL.into_iter().any(|kind| {
            self.model.gated_at_device_limit(kind) || self.model.plan().pools[kind].device_limited
        })
    }

    fn log_device_limit(&self, kind: PoolKind) {
        log::warn!(
            "[Renderer] Streamed lightmap: the {} pool holds all {} usable array layer(s) the \
             device allows (maxTextureArrayLayers {}, one kept as the repack spare) and \
             mandatory or visible cell blocks still do not fit; they stay missing, a permanent \
             miss rather than a transient one, until fewer blocks are wanted. Logged once per \
             pool per level",
            kind.name(),
            self.model.pool(kind).layers(),
            self.max_array_layers,
        );
    }

    fn check_generation(
        &self,
        batch: &LightmapDrainBatch,
    ) -> Result<(), LightmapResidencyDrainError> {
        let received = batch.generation;
        let current = self.generation_high_water();
        if received <= self.generation_floor || received < self.generation {
            return Err(LightmapResidencyDrainError::StaleGeneration { current, received });
        }
        if received != self.generation && batch.target_reset.is_none() {
            return Err(LightmapResidencyDrainError::GenerationResetRequired { current, received });
        }
        Ok(())
    }

    /// Fail every planned upload whose payload cannot fill its block, before
    /// anything is recorded, so a pair uploads whole or not at all.
    fn fail_mismatched_payloads(&mut self, batch: &LightmapDrainBatch) {
        let mut failed = std::mem::take(&mut self.failed_scratch);
        failed.clear();
        for upload in &self.model.plan().uploads {
            // A linear scan per upload: the drain's byte budget bounds the
            // batch, so this stays small beside the uploads themselves.
            let reason = match batch.ready.iter().find(|p| p.block == upload.block) {
                Some(prepared) => payload_mismatch(
                    &self.header,
                    (upload.width, upload.height),
                    self.model.masks(upload.block),
                    &prepared.payload,
                ),
                None => Some("no payload arrived".to_string()),
            };
            if let Some(reason) = reason {
                log::error!(
                    "[Renderer] Lightmap block {} pair rejected: {reason}; it stays non-resident",
                    upload.block
                );
                failed.push(upload.block);
            }
        }
        for &block in &failed {
            self.model
                .fail_install(block)
                .expect("a failed block is one of this drain's planned uploads");
        }
        self.failed_scratch = failed;
    }

    fn outcome(&mut self, batch: LightmapDrainBatch) -> LightmapDrainOutcome {
        let landed = self.stream.pairs.take_report();
        let (room_reserved, room_returned) = self.take_room_changes();
        let plan = self.model.plan();
        // Deferred and cut pairs go back owned; the rest, band cuts among
        // them, drop.
        let (deferred, dropped) = match plan.deferred.is_empty() && plan.cut.is_empty() {
            true => (Vec::new(), batch.ready),
            false => batch
                .ready
                .into_iter()
                .partition(|prepared| plan.owned_back(prepared.block)),
        };
        self.discard_pairs(dropped);
        // Batches land in order, so with any out this drain's is.
        let placed = match self.stream.pairs.has_out() {
            true => plan.installed.clone(),
            false => Vec::new(),
        };
        // Every target unit the batch carried, applied before placing, and
        // the frame-thread time that took: the controller's slice cost.
        let steps = self.model.drain_steps();
        LightmapDrainOutcome {
            installed: landed.installed,
            placed,
            refused: plan.refused.clone(),
            failed: plan.failed.clone(),
            deferred,
            evicted: landed.evicted,
            room_reserved,
            room_returned,
            pool: plan.report,
            held: self.model.level_held(),
            held_for_resize: self.model.held_for_resize(),
            growth_waits: self.model.growth_waits(),
            cut: plan.cut.clone(),
            band_cut: plan.band_cut.clone(),
            target_units_applied: steps.target_units as usize,
            target_apply_ns: steps.target_apply_ns,
        }
    }

    /// How a pool's size change holds the level from now on: one already
    /// open finishes as it began.
    pub(crate) fn hold_growth(&mut self, hold: GrowthHold) {
        assert!(
            hold != GrowthHold::WhilePlanning,
            "the jobs here make no second write, which installs beside a copy need"
        );
        self.model.hold_growth(hold);
    }

    /// Whether a growth sized apart may begin, until said otherwise.
    pub(crate) fn permit_growth(&mut self, permitted: bool) {
        self.model.permit_growth(permitted);
    }

    /// Permit the growths sized now, and none sized later.
    pub(crate) fn permit_sized_growths(&mut self) {
        self.model.permit_sized_growths();
    }

    /// Plan play drains on `limits` from now on, or lifted with `None`.
    #[cfg(test)]
    pub(crate) fn set_drain_limits(&mut self, limits: Option<LightmapBudgetLimits>) {
        match limits {
            Some(limits) => self.model.budget_drains(limits),
            None => self.model.lift_drain_budget(),
        }
    }

    /// Every generation still retiring goes to the upload thread to drop.
    fn retire_replaced(&mut self) {
        for kind in PoolKind::ALL {
            if let Some(retiring) = self.pools[kind]
                .as_mut()
                .and_then(PoolGeneration::take_retiring)
            {
                self.growth.retire(kind, retiring);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn model(&self) -> &LightmapPoolModel {
        &self.model
    }

    #[cfg(test)]
    fn retiring_pool(&self, kind: PoolKind) -> Option<&textures::RetiringPool> {
        self.pools[kind].as_ref()?.retiring.as_ref()
    }

    #[cfg(test)]
    fn retiring_pool_mut(&mut self, kind: PoolKind) -> Option<&mut textures::RetiringPool> {
        self.pools[kind].as_mut()?.retiring.as_mut()
    }
}

/// A streamed level's block table holding `contents`, every entry of it.
fn block_table(device: &GpuDevice, contents: &[u8]) -> GpuBuffer {
    // `COPY_SRC` lets a readback check the table the GPU holds.
    device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Lightmap Block Table (streamed)"),
        contents,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
    })
}

impl Drop for LightmapStreamState {
    /// The level ends: a generation still retiring drops on the upload
    /// thread's in-play lane, as a completed one would, and the growth lane
    /// then drops what is on its way.
    fn drop(&mut self) {
        self.retire_replaced();
    }
}
