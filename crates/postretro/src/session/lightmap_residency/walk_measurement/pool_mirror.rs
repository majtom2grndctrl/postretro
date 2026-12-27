//! The renderer's lightmap drain without the GPU, for the residency walks.
//! See: context/lib/rendering_pipeline.md §4

// The real `LightmapPoolModel` plans every batch as the renderer's lightmap
// stream drain does, and the outcome is built the same way. Each pool takes its
// first generation from the plan the runtime makes, and grows and retires
// alone: inside one drain, or, with the walk's growth lever, across drains as
// the engine does (`landing`). Texture work is not executed; its size is
// counted from the plan. The model has no device layer limit, so every
// deferral waits behind a retiring generation (O18).

use std::collections::VecDeque;
use std::time::Instant;

use postretro_level_format::lightmap::{
    LIGHTMAP_POOL_LAYER_EDGE, LightmapBlockPayload, LightmapHeader,
};
use postretro_level_format::lightmap_pool::{
    MASK_POOL_LAYER_BYTES, lightmap_pool_layer_bytes, streamed_pool_bytes,
};
use postretro_level_loader::{
    LevelWorld, LightmapDrainBatch, LightmapDrainOutcome, LightmapStreamManifest,
};
use postretro_render_cpu::lightmap_pool::{
    BlockMasks, LightmapBudgetLimits, LightmapPoolModel, PairLandings, PerPool, PlannedChain,
    PoolDemand, PoolKind, StaticPool, StepOrder, StreamedPoolSizing, payload_mismatch,
    plan_streaming_pool,
};

mod generations;
mod landing;
mod size_changes;
mod stats;

use super::levers::{CREATION_FRAMES, SizeChangeLevers, WALK_NS_PER_TARGET_UNIT};
use generations::GenerationLane;
use landing::Sent;

pub(super) use size_changes::{HoldCause, SizeChangeStats};
pub(super) use stats::{DrainPlacements, PoolRun, PoolStats, first_parting};

/// Ticks a grown-out generation stays alive before its submitted work is
/// reported done. The renderer polls an `on_submitted_work_done` flag at
/// drain start; two frames in flight is the stand-in.
const RETIRE_AFTER_TICKS: u32 = 2;

/// Drains after the one that asked for a repack chain before it lands: the
/// renderer's fixed harness landing, so repeated walks land alike. The
/// chain runs at once, off the measured planning time; the walk has no frame
/// to keep, so it never overruns.
pub(super) const PLAN_LANDING_DRAINS: u64 = 2;

/// Drains after the one that placed a pair before its batch lands: the
/// soonest a play drain can land it, as the renderer's stream does when its
/// thread keeps up.
pub(super) const BATCH_LANDING_DRAINS: u64 = 1;

/// What advances a retiring generation toward release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RetireClock {
    /// Each drain call, at its start: the real-time mode's one drain a frame.
    Drains,
    /// Each frame, at [`PoolMirror::begin_frame`], however many drains the
    /// frame runs (O17): a second drain never brings release forward.
    Frames,
}

/// The level's real texel layout, which every planned upload's payload must
/// fill.
#[derive(Debug, Clone, Copy)]
struct PayloadLayout {
    header: LightmapHeader,
}

/// One pool's grown-out generation, spare layer included.
#[derive(Debug, Clone, Copy)]
struct RetiringGeneration {
    bytes: u64,
    ticks_left: u32,
}

pub(super) struct PoolMirror {
    model: LightmapPoolModel,
    /// `None` for a test source, whose payloads carry no texel layout.
    layout: Option<PayloadLayout>,
    content_tag: [u8; 32],
    /// Bytes of one array layer of each pool.
    layer_bytes: PerPool<u64>,
    clock: RetireClock,
    /// Each pool's grown-out generation: a pool grows and retires alone.
    retiring: PerPool<Option<RetiringGeneration>>,
    /// Frames begun; 0 before the first, so a preload drain marks nothing.
    frame: u64,
    /// Per block: the frame whose latest drain carrying it deferred it, else
    /// 0. A later drain that carries it and places it clears the mark.
    deferred_on: Vec<u64>,
    /// Per block, likewise: the frame that left its pair waiting for a swap,
    /// the level unheld.
    awaiting_swap_on: Vec<u64>,
    /// Per block: its texel area, width × height, the bake-gap gate's unit.
    block_texels: Vec<u64>,
    /// Drains run, preload included.
    drains_run: u64,
    /// Drains a batch takes to land in play; a preload's land in their own.
    landing_drains: u64,
    /// Each drain's jobs out.
    out: VecDeque<Sent>,
    /// The generations out on the upload thread.
    generations: GenerationLane,
    pairs: PairLandings,
    /// Per block: its pair landed and is not evicted, as the controller
    /// heard.
    landed: Vec<bool>,
    /// The chain the worker planned, and the drain that asked for it.
    chain: Option<(PlannedChain, u64)>,
    pub(super) stats: PoolStats,
}

/// Each block's texel area from its extent.
fn texel_areas(extents: &[(u32, u32)]) -> Vec<u64> {
    extents
        .iter()
        .map(|&(width, height)| u64::from(width) * u64::from(height))
        .collect()
}

/// How the runtime sizes `world`'s pools, each `pool_layers` figure standing in
/// for that pool's first generation: the seam a capture scene's override takes.
pub(super) fn pool_sizing(
    world: &LevelWorld,
    pool_layers: PerPool<Option<u32>>,
) -> StreamedPoolSizing {
    let streaming = crate::render::level_world_to_geometry(world, &[])
        .lightmap_streaming
        .expect("the level streams its lightmap");
    StreamedPoolSizing {
        first_generation_override: pool_layers,
        ..streaming.pool_sizing
    }
}

impl PoolMirror {
    /// The model over the plan the runtime makes for `manifest`, at no device
    /// limit, so a walk starts from the first generation the level allocates.
    pub(super) fn new(
        manifest: &LightmapStreamManifest,
        sizing: StreamedPoolSizing,
        clock: RetireClock,
    ) -> Self {
        let index = manifest.lightmap_index();
        let header = index.header;
        let StaticPool::Streaming(plan) = plan_streaming_pool(
            Some(index),
            manifest.shadowmask_index(),
            manifest.content_tag(),
            sizing,
            LIGHTMAP_POOL_LAYER_EDGE,
            u32::MAX,
        ) else {
            panic!("the loader checked that the level's blocks stream");
        };
        let block_texels = texel_areas(plan.demand.extents());
        // A pool that starts at all-resident grows only if compaction fails,
        // so a walk's growth reads against this figure.
        if let Some(all_resident) = plan.demand.all_resident(LIGHTMAP_POOL_LAYER_EDGE) {
            println!(
                "all-resident {} lightmap and {} mask layers; first generation {} and {}",
                all_resident.lightmap,
                all_resident.mask,
                plan.first_generation_layers.lightmap,
                plan.first_generation_layers.mask,
            );
        }
        let model = LightmapPoolModel::with_layer_limit(
            plan.demand,
            LIGHTMAP_POOL_LAYER_EDGE,
            plan.first_generation_layers,
            plan.max_array_layers.saturating_sub(1),
        )
        .expect("the plan checked every block fits a pool layer");
        let layer_bytes = PerPool {
            lightmap: lightmap_pool_layer_bytes(&header).expect("a streamed level's formats"),
            mask: MASK_POOL_LAYER_BYTES,
        };
        Self::with_model(
            model,
            block_texels,
            Some(PayloadLayout { header }),
            manifest.content_tag(),
            layer_bytes,
            clock,
            true,
        )
    }

    /// A mirror over a test source's blocks and planes in layers of `edge`²
    /// texels, each pool starting at `first_generation`. Payloads are not
    /// checked against a texel layout. `off_thread` lands chains as the walk
    /// does; a test of retirement or admission timing may run them in the
    /// drain that asks.
    #[cfg(test)]
    pub(super) fn for_test_source(
        source: &dyn crate::lightmap_streaming::source::LightmapBlockSource,
        edge: u32,
        first_generation: PerPool<u32>,
        clock: RetireClock,
        off_thread: bool,
    ) -> Self {
        let summaries: Vec<_> = (0..source.block_count())
            .map(|block| source.block_summary(block).expect("block in range"))
            .collect();
        let extents: Vec<(u32, u32)> = summaries
            .iter()
            .map(|summary| (u32::from(summary.width), u32::from(summary.height)))
            .collect();
        let block_texels = texel_areas(&extents);
        let masks = summaries
            .iter()
            .map(|summary| BlockMasks {
                planes: summary.planes,
                extents: summary
                    .plane_extents
                    .map(|(width, height)| (u32::from(width), u32::from(height))),
            })
            .collect();
        let demand = PoolDemand::with_masks(source.block_alignment(), extents, Some(masks));
        let model = LightmapPoolModel::new(demand, edge, first_generation)
            .expect("test blocks fit a layer");
        Self::with_model(
            model,
            block_texels,
            None,
            source.content_tag(),
            PerPool::default(),
            clock,
            off_thread,
        )
    }

    fn with_model(
        mut model: LightmapPoolModel,
        block_texels: Vec<u64>,
        layout: Option<PayloadLayout>,
        content_tag: [u8; 32],
        layer_bytes: PerPool<u64>,
        clock: RetireClock,
        off_thread: bool,
    ) -> Self {
        let blocks = model.block_count() as usize;
        let pools = PerPool::from_fn(|kind| {
            let first_layers = model.pool(kind).layers();
            PoolRun {
                first_layers,
                first_bytes: streamed_pool_bytes(first_layers, layer_bytes[kind]),
                peak_layers: first_layers,
                ..PoolRun::default()
            }
        });
        // As the renderer's stream: repack chains plan off the drain.
        if off_thread {
            model.plan_off_thread();
        }
        // Target units apply at a fixed price, the slower target's measured
        // cost, so the controller's slice sizes repeat exactly.
        model.price_target_units(Some(WALK_NS_PER_TARGET_UNIT));
        let mut mirror = Self {
            model,
            layout,
            content_tag,
            layer_bytes,
            clock,
            retiring: PerPool::default(),
            frame: 0,
            deferred_on: vec![0; blocks],
            awaiting_swap_on: vec![0; blocks],
            block_texels,
            drains_run: 0,
            landing_drains: 0,
            out: VecDeque::new(),
            generations: GenerationLane::new(CREATION_FRAMES),
            pairs: PairLandings::default(),
            landed: vec![false; blocks],
            chain: None,
            stats: PoolStats {
                pools,
                ..PoolStats::default()
            },
        };
        mirror.stats.peak_pool_bytes = mirror.active_bytes();
        mirror
    }

    pub(super) fn model(&self) -> &LightmapPoolModel {
        &self.model
    }

    /// Plan play drains on `limits` from now on: the walk's priced clock.
    /// `None`, the default, lifts the budget, as the bake-gap replay and the
    /// level compiler's dry run plan.
    pub(super) fn budget(mut self, limits: Option<LightmapBudgetLimits>) -> Self {
        self.set_budget(limits);
        self
    }

    /// [`Self::budget`] on a mirror already driven.
    pub(super) fn set_budget(&mut self, limits: Option<LightmapBudgetLimits>) {
        match limits {
            Some(limits) => self.model.budget_drains(limits),
            None => self.model.lift_drain_budget(),
        }
    }

    /// Price each applied target unit at `ns`: the slice cost the
    /// controller reads. The walk scales it with its other prices.
    pub(super) fn price_target_units(mut self, ns: u64) -> Self {
        self.model.price_target_units(Some(ns));
        self
    }

    /// Place drain steps in `order`.
    pub(super) fn step_order(mut self, order: StepOrder) -> Self {
        self.model.set_step_order(order);
        self
    }

    /// Land each play batch `drains` after the drain that asks for it.
    pub(super) fn land_after(mut self, drains: u64) -> Self {
        self.landing_drains = drains;
        if drains > 0 {
            self.model.land_slices_later();
        }
        self
    }

    /// Change pool sizes across drains, as `levers` say; inside one drain
    /// when they are unset.
    pub(super) fn size_changes(mut self, levers: SizeChangeLevers) -> Self {
        if let Some(growth) = levers.growth {
            growth.apply(&mut self.model);
        }
        self.generations = GenerationLane::new(levers.creation_frames.unwrap_or(CREATION_FRAMES));
        self
    }

    /// No frame has begun: the settled-entry preload waits for every job.
    fn preloading(&self) -> bool {
        self.frame == 0
    }

    /// Whether `block` can be sampled: its batch landed, and the controller
    /// has not heard it evicted.
    pub(super) fn landed(&self, block: u32) -> bool {
        self.landed[block as usize]
    }

    pub(super) fn layer_bytes(&self) -> PerPool<u64> {
        self.layer_bytes
    }

    /// Both pools' active generations, spare layers included.
    pub(super) fn active_bytes(&self) -> u64 {
        PoolKind::ALL
            .iter()
            .map(|&kind| streamed_pool_bytes(self.model.live_layers(kind), self.layer_bytes[kind]))
            .sum()
    }

    /// Both pools' retiring generations.
    fn retiring_bytes(&self) -> u64 {
        PoolKind::ALL
            .iter()
            .filter_map(|&kind| self.retiring[kind])
            .map(|generation| generation.bytes)
            .sum()
    }

    /// Moves the settled-entry preload's drain out of the per-drain figures, so they
    /// describe in-play drains only. Pool shape and peaks carry over.
    pub(super) fn begin_play(&mut self) {
        let s = &mut self.stats;
        s.preload_uploads = s.uploads;
        s.preload_install_bytes = s.install_bytes;
        s.preload_target_units = s.target_units;
        s.preload_target_apply_wall_ns = s.target_apply_wall_ns;
        s.target_units = 0;
        s.target_apply_wall_ns = 0;
        s.largest_target_slice = 0;
        s.drains = 0;
        s.submissions = 0;
        s.installs = 0;
        s.uploads = 0;
        s.install_bytes = 0;
        s.plan_nanos.clear();
        s.drain_install_bytes.clear();
    }

    /// Starts a frame: under [`RetireClock::Frames`], advances each retiring
    /// generation once. Deferral marks from earlier frames lapse.
    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
        if self.clock == RetireClock::Frames {
            self.tick_retirement();
        }
    }

    /// Whether either pool's grown-out generation is still retiring.
    pub(super) fn retiring(&self) -> bool {
        PoolKind::ALL
            .iter()
            .any(|&kind| self.retiring[kind].is_some())
    }

    /// `block`'s texel area, width × height.
    pub(super) fn block_texels(&self, block: u32) -> u64 {
        self.block_texels[block as usize]
    }

    /// Whether this frame's latest drain carrying `block` deferred it.
    pub(super) fn deferred_this_frame(&self, block: u32) -> bool {
        self.frame != 0 && self.deferred_on[block as usize] == self.frame
    }

    /// After a frame's last drain: `blocks` drawn blocks waited on a hold.
    pub(super) fn late_on_hold(&mut self, blocks: u64) {
        self.stats.size_changes.late_on_hold(blocks);
    }

    /// Whether this frame's latest drain carrying `block` left its pair to
    /// wait for a swap.
    pub(super) fn awaits_swap_this_frame(&self, block: u32) -> bool {
        self.frame != 0 && self.awaiting_swap_on[block as usize] == self.frame
    }

    /// As the renderer's drain start: each pool releases its own generation
    /// once its work is done, and the other pool's stands.
    fn tick_retirement(&mut self) {
        for kind in PoolKind::ALL {
            match &mut self.retiring[kind] {
                Some(generation) if generation.ticks_left == 0 => {
                    self.model.release_retirement(kind);
                    self.retiring[kind] = None;
                }
                Some(generation) => generation.ticks_left -= 1,
                None => {}
            }
        }
    }

    pub(super) fn drain(&mut self, batch: LightmapDrainBatch) -> LightmapDrainOutcome {
        batch
            .validate_contract(self.model.block_count(), self.content_tag)
            .expect("the controller's batch honours the drain contract");
        assert!(
            !self.model.level_held() || !batch.carries_work(),
            "the controller sent a target or pair while the level's pools are held"
        );
        if self.clock == RetireClock::Drains {
            self.tick_retirement();
        }
        self.drains_run += 1;
        let was_held = self.model.level_held();
        self.land_due(batch.bounds.lifted());
        if was_held {
            self.model.hold_through_next_drain();
        }
        self.offer_landing_chain();
        self.offer_generations();

        let started = Instant::now();
        self.model.plan_batch(&batch);
        let mut failed = Vec::new();
        for upload in &self.model.plan().uploads {
            let fits = batch
                .ready
                .iter()
                .find(|p| p.block == upload.block)
                .is_some_and(|p| self.payload_fits(upload.block, &p.payload));
            if !fits {
                failed.push(upload.block);
            }
        }
        for &block in &failed {
            self.model
                .fail_install(block)
                .expect("a failed block is one of this drain's planned uploads");
        }
        let plan_nanos = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.run_plan_request();
        let planned = self
            .stats
            .size_changes
            .drain(&self.model, self.frame, plan_nanos);
        self.request_generations();
        self.send_batch(was_held);
        // Slices just sent hold the level until they land.
        let held = self.model.level_held();
        self.stats.size_changes.drain_hold(planned, held);

        let plan = self.model.plan();
        debug_assert!(
            !plan.pools.lightmap.device_limited && !plan.pools.mask.device_limited,
            "the mirror's model has no device layer limit"
        );
        for prepared in &batch.ready {
            self.deferred_on[prepared.block as usize] = 0;
            self.awaiting_swap_on[prepared.block as usize] = 0;
        }
        for &block in &plan.awaiting_swap {
            self.awaiting_swap_on[block as usize] = self.frame;
        }
        for &block in &plan.deferred {
            self.deferred_on[block as usize] = self.frame;
        }
        let submitted = !plan.uploads.is_empty()
            || !plan.table_writes.is_empty()
            || PoolKind::ALL.iter().any(|&kind| {
                let pool = &plan.pools[kind];
                pool.growth.is_some()
                    || !pool.copies.is_empty()
                    || pool.growth_slice.is_some()
                    || pool.shrink_slice.is_some()
            });
        let mut drain_install_bytes = 0;
        for upload in &plan.uploads {
            let Some(prepared) = batch.ready.iter().find(|p| p.block == upload.block) else {
                continue;
            };
            let payload = &prepared.payload;
            drain_install_bytes += payload_bytes(payload);
            let [mask_a, mask_b] = payload
                .shadowmask
                .as_ref()
                .map_or([&[][..], &[][..]], |[a, b]| [&a[..], &b[..]]);
            self.stats.payload_hash.add(
                upload.block,
                upload.placement,
                upload.planes,
                &[&payload.irradiance, &payload.direction, mask_a, mask_b],
            );
        }
        let steps = self.model.drain_steps();
        let s = &mut self.stats;
        s.drains += 1;
        for step in 0..steps.ns.len() {
            // A drain whose step took no unit pays the step's fixed cost
            // alone: left out, so the figure is the cost of a unit.
            if steps.units[step] > 0 {
                s.step_ns[step] += steps.ns[step];
                s.step_units[step] += steps.units[step];
            }
        }
        let units: u64 = steps.units.iter().sum();
        if units > 0 {
            s.drain_units.push(units);
        }
        s.target_units += steps.target_units;
        s.target_apply_wall_ns += steps.target_apply_wall_ns;
        s.largest_target_slice = s.largest_target_slice.max(steps.target_units);
        s.cut_pairs += plan.cut.len() as u64;
        s.band_cuts += plan.band_cut.len() as u64;
        s.drain_log.push(DrainPlacements {
            placed: plan.installed.clone(),
            cut: plan.cut.clone(),
            band_cut: plan.band_cut.clone(),
        });
        s.installs += plan.installed.len() as u64;
        if submitted {
            s.submissions += 1;
            s.plan_nanos.push(plan_nanos);
            s.drain_install_bytes.push(drain_install_bytes);
        }
        s.uploads += plan.uploads.len() as u64;
        s.install_bytes += drain_install_bytes;
        s.deferred += plan.deferred.len() as u64;
        s.evictions += plan.evicted.len() as u64;
        s.refusals += plan.refused.len() as u64;
        s.failed += plan.failed.len() as u64;
        let mut grew = false;
        let mut grown_out = PerPool::default();
        for kind in PoolKind::ALL {
            let pool = &plan.pools[kind];
            let live = self.model.pool(kind);
            let run = &mut self.stats.pools[kind];
            run.record_repack(pool, self.layer_bytes[kind], plan_nanos);
            run.peak_occupied_layers = run.peak_occupied_layers.max(live.occupied_layers());
            run.peak_layers = run.peak_layers.max(live.layers());
            if pool.growth_request.is_some() && !self.model.regrows(kind) {
                run.growths += 1;
                grew = true;
            }
            if let Some(growth) = pool.growth {
                run.growths += 1;
                grew = true;
                grown_out[kind] = Some(growth.from_layers);
            }
        }
        for kind in PoolKind::ALL {
            if let Some(layers) = grown_out[kind] {
                self.retire(kind, layers);
            }
        }
        let held = self.active_bytes() + self.next_bytes() + self.retiring_bytes();
        let s = &mut self.stats;
        s.peak_pool_bytes = s.peak_pool_bytes.max(held);
        if grew {
            s.growth_transient_peak_bytes = s.growth_transient_peak_bytes.max(held);
        }
        self.outcome(batch)
    }

    /// Offer the chain out once [`PLAN_LANDING_DRAINS`] drains have passed
    /// since the drain that asked; the model lands it in this drain. A stale
    /// chain, its level reset since, drops.
    fn offer_landing_chain(&mut self) {
        let Some((chain, asked)) = self.chain.take() else {
            return;
        };
        if self.drains_run - asked < PLAN_LANDING_DRAINS {
            self.chain = Some((chain, asked));
            return;
        }
        let _stale = self.model.offer_plan(chain);
    }

    /// Run the chain the drain asked for, as the planning worker would.
    fn run_plan_request(&mut self) {
        if let Some(request) = self.model.take_plan_request()
            && let Some(chain) = request.run()
        {
            self.chain = Some((chain, self.drains_run));
        }
        drop(self.model.take_retired_plan_state());
        self.stats.plans = self.model.plan_counts();
    }

    fn payload_fits(&self, block: u32, payload: &LightmapBlockPayload) -> bool {
        let Some(layout) = &self.layout else {
            return true;
        };
        let (extent, masks) = (self.model.extent(block), self.model.masks(block));
        payload_mismatch(&layout.header, extent, masks, payload).is_none()
    }

    /// As `LightmapStreamState::outcome`.
    fn outcome(&mut self, batch: LightmapDrainBatch) -> LightmapDrainOutcome {
        let landed = self.pairs.take_report();
        for &block in &landed.installed {
            self.landed[block as usize] = true;
        }
        for &block in &landed.evicted {
            self.landed[block as usize] = false;
        }
        let plan = self.model.plan();
        let steps = self.model.drain_steps();
        let deferred = if plan.deferred.is_empty() && plan.cut.is_empty() {
            Vec::new()
        } else {
            batch
                .ready
                .into_iter()
                .filter(|prepared| plan.owned_back(prepared.block))
                .collect()
        };
        LightmapDrainOutcome {
            installed: landed.installed,
            placed: match self.pairs.has_out() {
                true => plan.installed.clone(),
                false => Vec::new(),
            },
            refused: plan.refused.clone(),
            failed: plan.failed.clone(),
            deferred,
            evicted: landed.evicted,
            room_reserved: PerPool {
                lightmap: plan.pools.lightmap.room_reserved.clone(),
                mask: plan.pools.mask.room_reserved.clone(),
            },
            room_returned: PerPool {
                lightmap: plan.pools.lightmap.room_returned.clone(),
                mask: plan.pools.mask.room_returned.clone(),
            },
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
}

fn payload_bytes(payload: &LightmapBlockPayload) -> u64 {
    (payload.irradiance.len()
        + payload.direction.len()
        + payload
            .shadowmask
            .as_ref()
            .map_or(0, |[a, b]| a.len() + b.len())) as u64
}
