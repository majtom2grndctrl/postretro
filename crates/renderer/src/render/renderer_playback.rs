// Camera-route playback's renderer seams beside the frame mark: the GPU
// timestamp ring and the drain counters a per-frame record reads.
// See: context/lib/rendering_pipeline.md §12

use std::time::Duration;

use postretro_render_cpu::lightmap_pool::{DrainStep, PoolKind};

use super::*;

/// Cumulative drain-side counters of the installed level, read before and
/// after a frame: the difference says what that frame's drains did. Only the
/// lightmap and SH drains' own staging pools count; the probe lane's staging
/// is not counted, and the per-frame uploads pool is apart, so a buffer
/// created for a per-frame upload is never a cold drain.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackDrainCounters {
    pub lightmap_staging_created: u64,
    pub sh_staging_created: u64,
    pub lightmap_pool: PlaybackPoolCounters,
    pub mask_pool: PlaybackPoolCounters,
    /// Lightmap drains after which the level's pools were held: a repack
    /// plan out on the worker, a repack spreading its copies, or a growth
    /// pending its swap.
    pub lightmap_held_drains: u64,
    /// Target changes the first batch after each lightmap hold carried.
    pub lightmap_post_hold_target_deltas: u64,
    /// Payload bytes of lightmap pairs that waited a hold and rode a later
    /// batch uncharged, counted as they ride, whether or not they install.
    pub lightmap_waiter_bytes: u64,
    /// Lightmap drains after which a repack chain was out on the planning
    /// worker, not yet landed.
    pub lightmap_plan_in_flight_drains: u64,
    /// Repack chains landed, and the drains, not frames, the last one took
    /// from its request to its landing.
    pub lightmap_plans_landed: u64,
    pub lightmap_last_plan_drains: u64,
    /// Lightmap pairs installed, and pairs that waited a hold and rode a
    /// later batch uncharged.
    pub lightmap_installs: u64,
    pub lightmap_waiter_pairs: u64,
    /// The lightmap drain's bounded steps; `None` when the level's lightmap
    /// does not stream.
    pub lightmap_steps: Option<PlaybackStepCounters>,
    /// The lightmap drain's fixed work, in nanoseconds by phase; `None` when
    /// the level's lightmap does not stream.
    pub lightmap_phases_ns: Option<[u64; LightmapDrainPhase::COUNT]>,
    /// Target units the lightmap drains applied.
    pub lightmap_target_units: u64,
    /// Mandatory and visible pairs the lightmap drains' time budget cut,
    /// each time, and band pairs it cut.
    pub lightmap_cut_pairs: u64,
    pub lightmap_band_cuts: u64,
    /// A reset's old lightmap table entries cleared, and the buffer writes
    /// the table's entries took (a run of contiguous entries is one).
    pub lightmap_entries_cleared: u64,
    pub lightmap_table_write_runs: u64,
    /// Gauge: lightmap pairs whose batch is out, and those batches; `None`
    /// when the level's lightmap does not stream.
    pub lightmap_stream_wait: Option<PlaybackStreamWait>,
    /// Probe-class records installed and evicted; zero when probes do not
    /// stream.
    pub probes: ProbeDrainCounters,
    /// Gauge: probe-class installs whose batch is out, and those batches,
    /// from the renderer's batches out; `None` when probes do not stream.
    pub probe_stream_wait: Option<PlaybackStreamWait>,
    /// The SH drain's facts and phase times; `None` when the level's SH
    /// does not stream.
    pub sh_drain: Option<ShDrainCounters>,
}

/// What waits on one resource's write stream after a drain, from the
/// renderer's batches out: items placed whose batch has not landed, the
/// stream-wait count, and those batches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackStreamWait {
    pub items: u64,
    pub batches: u64,
}

/// The lightmap drain's bounded steps, by [`DrainStep`]: frame-thread
/// nanoseconds, and the drains in which a count stopped each with work left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackStepCounters {
    pub ns: [u64; DrainStep::COUNT],
    pub ceiling_stops: [u64; DrainStep::COUNT],
}

impl PlaybackStepCounters {
    /// The work done after `before`: each count's difference.
    pub fn since(self, before: Self) -> Self {
        let diff = |after: [u64; DrainStep::COUNT], before: [u64; DrainStep::COUNT]| {
            std::array::from_fn(|step| after[step].saturating_sub(before[step]))
        };
        Self {
            ns: diff(self.ns, before.ns),
            ceiling_stops: diff(self.ceiling_stops, before.ceiling_stops),
        }
    }
}

/// One lightmap-family pool's cumulative repack and growth work, read from
/// the lightmap drain's counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackPoolCounters {
    /// Drains that repacked the pool, by either pass: each counts in the
    /// drain its plan applies in, however many drains its copies spread over.
    pub repacks: u64,
    /// Of those, drains that compacted it.
    pub compactions: u64,
    /// Compactions that found no copy order, counted in the drain their plan
    /// lands in; in play the search ran before, on the planning worker. The
    /// layout stood, and the drain fell back to the downward pass, then
    /// growth. Not counted in `compactions`.
    pub compaction_rollbacks: u64,
    /// Block copies the pool's repacks made, each in the drain that lands it,
    /// a spread's slices included; each records once per texture of the pool.
    pub repack_copies: u64,
    /// Drains whose swap made a grown generation of the pool live.
    pub growths: u64,
    /// Live layers growth slices copied into new generations, each in the
    /// drain that lands it.
    pub growth_layers_copied: u64,
    /// Layers of new generations the upload thread zeroed, counted in the
    /// drain that takes their job's report.
    pub growth_layers_zeroed: u64,
}

impl PlaybackPoolCounters {
    fn of(counters: &LightmapStreamCounters, kind: PoolKind) -> Self {
        Self {
            repacks: counters.repacks[kind],
            compactions: counters.compactions[kind],
            compaction_rollbacks: counters.compaction_rollbacks[kind],
            repack_copies: counters.repack_copy_commands[kind],
            growths: counters.growths[kind],
            growth_layers_copied: counters.growth_layers_copied[kind],
            growth_layers_zeroed: counters.growth_layers_zeroed[kind],
        }
    }

    /// The work done after `before`: each count's difference.
    pub fn since(self, before: Self) -> Self {
        Self {
            repacks: self.repacks.saturating_sub(before.repacks),
            compactions: self.compactions.saturating_sub(before.compactions),
            compaction_rollbacks: self
                .compaction_rollbacks
                .saturating_sub(before.compaction_rollbacks),
            repack_copies: self.repack_copies.saturating_sub(before.repack_copies),
            growths: self.growths.saturating_sub(before.growths),
            growth_layers_copied: self
                .growth_layers_copied
                .saturating_sub(before.growth_layers_copied),
            growth_layers_zeroed: self
                .growth_layers_zeroed
                .saturating_sub(before.growth_layers_zeroed),
        }
    }
}

impl PlaybackDrainCounters {
    /// From the lightmap drain's staging-pool count and counters, and the SH
    /// residency uploads' staging-pool count and drain counters, and the probe
    /// drains' counts; a resource
    /// that does not stream reads zero, and its SH drain counters `None`.
    pub(crate) fn of_parts(
        lightmap: Option<(u64, LightmapStreamCounters)>,
        sh_staging_created: Option<u64>,
        sh_drain: Option<ShDrainCounters>,
        probes: ProbeDrainCounters,
        probe_stream_wait: Option<PlaybackStreamWait>,
    ) -> Self {
        let lightmap_steps = lightmap.map(|(_, counters)| PlaybackStepCounters {
            ns: counters.step_ns,
            ceiling_stops: counters.step_ceiling_stops,
        });
        let lightmap_phases_ns = lightmap.map(|(_, counters)| counters.phase_ns);
        let lightmap_stream_wait = lightmap.map(|(_, counters)| PlaybackStreamWait {
            items: counters.stream_wait_pairs,
            batches: counters.batches_out,
        });
        let (lightmap_staging_created, counters) = lightmap.unwrap_or_default();
        Self {
            lightmap_staging_created,
            sh_staging_created: sh_staging_created.unwrap_or(0),
            lightmap_pool: PlaybackPoolCounters::of(&counters, PoolKind::Lightmap),
            mask_pool: PlaybackPoolCounters::of(&counters, PoolKind::Mask),
            lightmap_held_drains: counters.held_drains,
            lightmap_post_hold_target_deltas: counters.post_hold_target_deltas,
            lightmap_waiter_bytes: counters.waiter_bytes,
            lightmap_plan_in_flight_drains: counters.plan_in_flight_drains,
            lightmap_plans_landed: counters.plans_landed,
            lightmap_last_plan_drains: counters.last_plan_drains,
            lightmap_installs: counters.installs,
            lightmap_waiter_pairs: counters.waiter_pairs,
            lightmap_steps,
            lightmap_phases_ns,
            lightmap_target_units: counters.target_units,
            lightmap_cut_pairs: counters.cut_pairs,
            lightmap_band_cuts: counters.band_cuts,
            lightmap_entries_cleared: counters.entries_cleared,
            lightmap_table_write_runs: counters.table_write_runs,
            lightmap_stream_wait,
            probes,
            probe_stream_wait,
            sh_drain,
        }
    }

    /// The lightmap drain created a staging buffer after `before`.
    pub fn lightmap_cold_since(self, before: Self) -> bool {
        self.lightmap_staging_created > before.lightmap_staging_created
    }

    /// The SH residency uploads created a staging buffer after `before`.
    pub fn sh_cold_since(self, before: Self) -> bool {
        self.sh_staging_created > before.sh_staging_created
    }
}

impl Renderer {
    /// The installed level's drain counters; zero for a resource that does
    /// not stream.
    pub fn playback_drain_counters(&self) -> PlaybackDrainCounters {
        let level = self.full.as_ref().and_then(|full| full.level.as_ref());
        let sh = level.and_then(|level| level.sh_streaming.as_ref());
        let sh_staging = sh.and_then(|streaming| streaming.staging_buffers_created());
        let sh_drain = sh.map(|streaming| streaming.drain_counters());
        let lightmap = level.and_then(|level| {
            let resources = &level.lightmap_resources;
            resources
                .stream_staging_buffers_created()
                .zip(resources.stream_counters())
        });
        let probe_resources = level.and_then(|level| level.reflection_probes.as_ref());
        let probes = probe_resources
            .map(|probes| probes.drained)
            .unwrap_or_default();
        let probe_stream_wait = probe_resources.and_then(|probes| probes.stream_wait());
        PlaybackDrainCounters::of_parts(lightmap, sh_staging, sh_drain, probes, probe_stream_wait)
    }

    /// Enables the playback timestamp ring when per-pass GPU timing runs on
    /// this device (`POSTRETRO_GPU_TIMING=1` and both timestamp features),
    /// the same gate. Returns that gate's state; the ring exists only when
    /// it reads enabled. Every buffer the ring uses is created here.
    pub fn enable_playback_gpu_timing(&mut self) -> GpuTimingSupport {
        let support = self.gpu_timing_support();
        if support == GpuTimingSupport::Enabled {
            self.queue.enable_playback_timing();
        }
        support
    }

    /// Hands every playback GPU sample whose readback has landed to `sink`.
    /// Never blocks; readbacks advance after each frame's submit.
    pub fn take_playback_gpu_samples(&mut self, mut sink: impl FnMut(PlaybackGpuSample)) {
        if let Some(timing) = self.queue.playback_timing().as_mut() {
            timing.take_samples(&mut sink);
        }
    }

    /// The run's end: waits up to `timeout` for the readbacks still in
    /// flight, hands every sample to `sink`, and removes the ring. Returns
    /// the frames whose readback never returned, and the marked frames that
    /// found the ring full and went untimed.
    pub fn finish_playback_gpu_timing(
        &mut self,
        timeout: Duration,
        mut sink: impl FnMut(PlaybackGpuSample),
    ) -> (usize, u64) {
        let Some(mut timing) = self.queue.playback_timing().take() else {
            return (0, 0);
        };
        let outstanding = timing.finish(&self.device, timeout, &mut sink);
        (outstanding, timing.untimed_frames())
    }
}
