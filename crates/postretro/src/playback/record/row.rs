// A playback row's measured columns: the frame's CPU split, what its drains
// admitted and did, its late counts, and its GPU times. Fixed-size fields, so
// filling a row allocates nothing.
// See: context/lib/rendering_pipeline.md §12

use postretro_render_cpu::lightmap_pool::DrainStep;
use postretro_renderer::cpu_stages::RenderStage;
use postretro_renderer::{
    LightmapDrainPhase, PlaybackDrainCounters, PlaybackGpuSample, PlaybackGpuSpan,
    PlaybackPoolCounters, PlaybackStepCounters, ShDrainCounters, ShDrainPhase, ShLimitedStep,
};
use postretro_stage_timing::{FrameRecord, StageKind, StageSet};
use serde::Serialize;
use serde::ser::SerializeMap;

use crate::cpu_timing::{FrameStage, StreamingStage, derived};
use crate::probe_streaming::plan_budget::{PROBE_PLAN_STEPS, ProbePlanCounters, ProbePlanStep};
use crate::session::level_streaming::DrainAdmission;
use crate::sh_streaming::controller::ShStreamFacts;
use crate::streaming::request::StreamResource;

/// The derived frame split, every top-level time stage but `ticks`, and the
/// four streaming stages.
pub(crate) const CPU_COLUMNS: usize = 6 + 14 + 4;

/// The CPU columns a row copies, in order.
pub(crate) fn cpu_labels() -> impl Iterator<Item = &'static str> {
    [
        derived::TOTAL,
        derived::WORK,
        derived::WAIT,
        derived::WAIT_ACQUIRE,
        derived::WAIT_PRESENT,
        derived::UNATTRIBUTED,
    ]
    .into_iter()
    .chain(
        FrameStage::ALL
            .iter()
            .filter(|stage| stage.kind() == StageKind::Time)
            .map(|stage| stage.label()),
    )
    .chain(StreamingStage::ALL.iter().map(|stage| stage.label()))
    .chain(std::iter::once(RenderStage::ShDrain.label()))
}

/// A fixed selection of the frame's composed CPU record, in nanoseconds;
/// a stage that did not run reads `null`, never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowCpu([Option<u64>; CPU_COLUMNS]);

impl RowCpu {
    pub(crate) fn from_record(record: &FrameRecord) -> Self {
        let mut values = [None; CPU_COLUMNS];
        for (value, label) in values.iter_mut().zip(cpu_labels()) {
            *value = record.value(label);
        }
        Self(values)
    }

    /// A split holding only `values`, by label.
    #[cfg(test)]
    pub(crate) fn with_values(values: &[(&str, u64)]) -> Self {
        let mut out = [None; CPU_COLUMNS];
        for (label, value) in values {
            let index = cpu_labels()
                .position(|column| column == *label)
                .unwrap_or_else(|| panic!("no CPU column `{label}`"));
            out[index] = Some(*value);
        }
        Self(out)
    }

    /// One column by its label; `None` when the stage did not run or no
    /// column has that label.
    pub(crate) fn value(&self, label: &str) -> Option<u64> {
        cpu_labels()
            .position(|column| column == label)
            .and_then(|index| self.0[index])
    }
}

impl Serialize for RowCpu {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(CPU_COLUMNS))?;
        for (label, value) in cpu_labels().zip(self.0) {
            map.serialize_entry(label, &value)?;
        }
        map.end()
    }
}

/// What a frame's drains did: per-resource admission against the shared
/// budget, whether a drain's staging pool created a buffer (cold), what each
/// lightmap-family pool's repack and growth did, the frame's late counts,
/// what the SH drain evicted, released, staged and installed, with its CPU
/// time per phase, and its write stream: what landed, what waits, and the
/// stream thread's work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct RowDrain {
    // The `*_admitted_*` figures are what the frame's drain was handed; the
    // work lands a frame or more later. Landed figures
    // (`lightmap_installed_pairs`, `probe_installed`, `probe_evicted`, the
    // repack copies and growth layers) count what landed this frame,
    // whichever frame asked.
    pub(crate) lightmap_admitted_items: usize,
    pub(crate) lightmap_admitted_bytes: u64,
    pub(crate) sh_admitted_items: usize,
    pub(crate) sh_admitted_bytes: u64,
    pub(crate) probe_admitted_items: usize,
    pub(crate) probe_admitted_bytes: u64,
    /// Either drain's staging pool created a buffer.
    pub(crate) cold: bool,
    /// The lightmap drain's staging pool created a buffer during the frame's
    /// interval: its created-buffer count rose. The upload pool for per-frame
    /// uploads never counts.
    pub(crate) cold_lightmap: bool,
    /// The SH write stream's staging pool created a buffer during the
    /// frame's interval, on the stream thread: `sh_stream_staging_created`
    /// above zero. Mover depth-tile texels stage in the per-frame upload
    /// pool, which never counts.
    pub(crate) cold_sh: bool,
    /// A lightmap drain grew the lightmap or the mask pool.
    pub(crate) pool_grew: bool,
    pub(crate) lightmap_pool_grew: bool,
    pub(crate) mask_pool_grew: bool,
    pub(crate) lightmap_pool_repack: RowRepack,
    /// A lightmap pool compaction that found no copy order landed this
    /// frame. In play its search ran before, on the planning worker, not in
    /// this frame; the layout stood and the pool fell back to the downward
    /// pass or growth, so the repack kind alone reads `none` or `downward`.
    pub(crate) lightmap_pool_compaction_failed: bool,
    /// Block copies the lightmap pool's repacks recorded in the batch that
    /// landed this frame, a spread's later slices included; each records once
    /// per plane texture. They count on the frame their batch lands, not the
    /// frame that planned them.
    pub(crate) lightmap_pool_repack_copies: u64,
    /// Live layers the lightmap pool's growth slices copied into its new
    /// generation in the batch that landed this frame; a growth spreads them
    /// over several frames, each counted on the frame its batch lands.
    pub(crate) lightmap_pool_growth_layers_copied: u64,
    /// Layers of the lightmap pool's new generation the upload thread zeroed,
    /// counted on the frame whose drain took their report.
    pub(crate) lightmap_pool_growth_layers_zeroed: u64,
    pub(crate) mask_pool_repack: RowRepack,
    pub(crate) mask_pool_compaction_failed: bool,
    pub(crate) mask_pool_repack_copies: u64,
    pub(crate) mask_pool_growth_layers_copied: u64,
    pub(crate) mask_pool_growth_layers_zeroed: u64,
    /// A lightmap drain left the level's pools held: a repack plan was out
    /// on the worker, a repack was spreading its copies, or a growth was
    /// pending its swap. No later batch carries a target or pair until the
    /// hold ends. The drain that begins a hold may still free and seat
    /// blocks before its request, and the drain a plan lands in may evict the
    /// plan's band drop.
    pub(crate) lightmap_held: bool,
    /// Target changes the first lightmap batch after a hold carried: the
    /// delta withheld while the pools held still.
    pub(crate) lightmap_post_hold_delta: u64,
    /// Payload bytes of the lightmap pairs that waited a hold and rode this
    /// frame's batch outside the shared drain budget, whether or not they
    /// installed.
    pub(crate) lightmap_uncharged_bytes: u64,
    /// A lightmap repack plan was out on the planning worker after the
    /// frame's drain, not yet landed.
    pub(crate) lightmap_plan_in_flight: bool,
    /// On the frame a repack plan landed, the lightmap drains from its
    /// request to its landing; 0 on every other frame. It counts drains, so a
    /// frame with no lightmap drain adds nothing.
    pub(crate) lightmap_plan_frames: u64,
    /// Lightmap pairs that became sampleable this frame.
    pub(crate) lightmap_installed_pairs: u64,
    /// Pairs that waited a hold and rode this frame's batch, their bytes in
    /// `lightmap_uncharged_bytes`.
    pub(crate) lightmap_waiter_pairs: u64,
    /// The lightmap drain's frame-thread time per bounded step, and whether
    /// a count stopped each with work left. The rest of `lightmap_drain` is
    /// its fixed work. `null` when the level's lightmap does not stream.
    pub(crate) lightmap_steps_ns: Option<RowByLabel<{ DrainStep::COUNT }, u64>>,
    pub(crate) lightmap_steps_at_ceiling: Option<RowByLabel<{ DrainStep::COUNT }, bool>>,
    /// That fixed work's time per phase, and the target units the drain
    /// applied, whose time is the `targets` phase. `null` phases when the
    /// level's lightmap does not stream.
    pub(crate) lightmap_phases_ns: Option<RowByLabel<{ LightmapDrainPhase::COUNT }, u64>>,
    pub(crate) lightmap_target_units: u64,
    /// Mandatory and visible lightmap pairs the drain's time budget cut,
    /// each time it cut one, and band pairs it cut, which are released.
    pub(crate) lightmap_cut_pairs: u64,
    pub(crate) lightmap_band_cuts: u64,
    /// A reset's old lightmap table entries the frame's drains cleared, and
    /// the table writes the stream thread built from cleared and written
    /// entries, a run of contiguous entries one write, counted as it builds.
    pub(crate) lightmap_entries_cleared: u64,
    pub(crate) lightmap_table_write_runs: u64,
    /// After the frame's drain, from the renderer's batches out: lightmap
    /// pairs placed whose batch has not landed (the stream wait), and those
    /// batches, a drain's requests one. `null` when the level's lightmap
    /// does not stream.
    pub(crate) lightmap_stream_wait: Option<u64>,
    pub(crate) lightmap_batches_out: Option<u64>,
    /// Probe-class records whose install or eviction landed.
    pub(crate) probe_installed: u64,
    pub(crate) probe_evicted: u64,
    /// After the frame's drain, from the renderer's batches out, never the
    /// landed state: probe-class installs placed whose batch has not landed,
    /// and those batches; an eviction out is no batch. `null` when probes
    /// do not stream.
    pub(crate) probe_stream_wait: Option<u64>,
    pub(crate) probe_batches_out: Option<u64>,
    /// The probe plan's budgeted steps over the frame's plans: their
    /// frame-thread time (both classes' departure and install passes, with
    /// the commit of what they reached; the rest of `probe_drain` is outside
    /// them), the ready probes the budget cut, and per step whether a count
    /// stopped it with work left before the clock. `null` when probes do
    /// not stream.
    pub(crate) probe_plan_steps_ns: Option<u64>,
    pub(crate) probe_plan_cut: Option<u64>,
    pub(crate) probe_plan_steps_at_ceiling: Option<RowByLabel<{ PROBE_PLAN_STEPS }, bool>>,
    /// Lightmap blocks the frame drew while not installed; `null` when the
    /// level's lightmap does not stream.
    pub(crate) lightmap_late_block_frames: Option<u32>,
    /// SH clusters the frame drew while not Sampleable; `null` when the
    /// level's SH does not stream.
    pub(crate) sh_late_cluster_frames: Option<u32>,
    /// Clusters the SH drain evicted: departures and capacity victims.
    pub(crate) sh_evicted_clusters: u64,
    /// Probe words whose last reference those evictions released.
    pub(crate) sh_released_words: u64,
    /// Sparse rows whose last reference they released, each clearing its
    /// row pair.
    pub(crate) sh_released_rows: u64,
    /// Bytes the SH write stream's slices staged, each slice counted in the
    /// drain that submits it, a batch's last or not. Mover depth-tile texels
    /// are frame work in the per-frame upload and are not counted.
    pub(crate) sh_staged_bytes: u64,
    /// Copy commands those slices recorded, counted likewise.
    pub(crate) sh_copy_commands: u64,
    /// Ready clusters the SH drain placed, and their payload bytes: the
    /// placement work this frame did. An admitted cluster may instead be
    /// dropped, deferred or refused.
    pub(crate) sh_placed_clusters: u64,
    pub(crate) sh_placed_bytes: u64,
    /// Placed clusters whose writes landed in this frame's drain, placed in
    /// it or earlier, and their payload bytes.
    pub(crate) sh_installed_clusters: u64,
    pub(crate) sh_installed_bytes: u64,
    /// Slices with GPU work the SH drain submitted, each counted in the
    /// drain it lands in, a batch's last or not.
    pub(crate) sh_slices_landed: u64,
    /// The SH drain ended with a request out: sent by it or an earlier drain,
    /// its batch building, waiting to build, or built with slices still to
    /// land.
    pub(crate) sh_batch_out: bool,
    /// Batches whose last slice landed this frame, their build time on the
    /// stream thread, and their staged bytes, each batch whole: all three
    /// counted when the batch lands, so the reducer's build time per MiB
    /// divides like by like.
    pub(crate) sh_stream_batches: u64,
    pub(crate) sh_stream_build_ns: u64,
    pub(crate) sh_stream_batch_bytes: u64,
    /// The stream thread's time building SH batches during the frame's
    /// interval (its two counter reads), a build still running at the
    /// second read counted to it. Non-zero: the stream thread built while
    /// the frame ran.
    pub(crate) sh_stream_busy_ns: u64,
    /// Staging buffers the SH stream's pool created during the frame's
    /// interval, on the stream thread.
    pub(crate) sh_stream_staging_created: u64,
    /// The SH drain asked a pool growth: a mandatory cluster found room
    /// only past the pool's size, with no growth open.
    pub(crate) sh_growth_asked: bool,
    /// An SH pool growth swapped its new generation in this frame. A growth
    /// spreads: its slices copy and the upload thread zeroes on the frames
    /// before.
    pub(crate) sh_grew: bool,
    /// Dense slots and sparse rows the growth's slices copied into its new
    /// generation, counted in the drain each slice lands.
    pub(crate) sh_growth_slots_copied: u64,
    pub(crate) sh_growth_rows_copied: u64,
    /// Bytes of the new generation the upload thread zeroed, counted on the
    /// frame whose drain took its report.
    pub(crate) sh_growth_zeroed_bytes: u64,
    /// The SH controller's view after the frame's drain (`null` when the
    /// level's SH does not stream): departures requested and not yet
    /// evicted, still resident or with their eviction stopped part-way,
    /// carried to the next drain.
    pub(crate) sh_carried_clusters: Option<u32>,
    /// Clusters in the stream wait, the wait miss bucket's causes, and the
    /// longest of their waits so far in drains, over all and over
    /// mandatory-class clusters alone. A cluster waits while placed with its
    /// writes out; while ready and held back by the in-hand cap, held out of
    /// the hand-off by a growth's sizing, or returned to wait (its placement
    /// open, its room being made under the eviction limit, behind another's
    /// open placement, on a growth, or under a replacement clear); or, as a
    /// target, while its own eviction finishes.
    pub(crate) sh_waiting_clusters: Option<u32>,
    pub(crate) sh_longest_wait_drains: Option<u64>,
    pub(crate) sh_longest_mandatory_wait_drains: Option<u64>,
    /// The longest wait a mandatory cluster has spent while mandatory,
    /// counted from the drain it became mandatory: lateness as a player sees
    /// it, without the drains it waited as optional work.
    pub(crate) sh_longest_wait_while_mandatory_drains: Option<u64>,
    /// Placed payload bytes whose writes have not landed: in hand.
    pub(crate) sh_in_hand_bytes: Option<u64>,
    /// The largest cluster the drain installed: its payload bytes, and the
    /// drains from the one that placed it to this one (0: the same drain).
    /// Both 0 when it installed none.
    pub(crate) sh_largest_landed_bytes: Option<u64>,
    pub(crate) sh_largest_landed_drains: Option<u64>,
    /// The waiting budget the SH drain ran under: its time budget for
    /// promotion, eviction and placement, whether that was raised above the
    /// base, and its landing bound in staged bytes. `null` for a drain that
    /// ran unlimited (Settling, capture) and when the level's SH does not
    /// stream.
    pub(crate) sh_budget_ns: Option<u64>,
    pub(crate) sh_budget_raised: Option<bool>,
    pub(crate) sh_landing_bound_bytes: Option<u64>,
    /// The SH drain's CPU time per phase; `null` with CPU timing off, on a
    /// frame whose `render_sh_drain` did not run, and when the level's SH
    /// does not stream.
    pub(crate) sh_phases_ns: Option<RowByLabel<{ ShDrainPhase::COUNT }, u64>>,
    /// Whether a counted ceiling stopped each of the SH drain's limited
    /// steps, work left, before its clock did. `null` when the level's SH
    /// does not stream.
    pub(crate) sh_steps_at_ceiling: Option<RowByLabel<{ ShLimitedStep::COUNT }, bool>>,
}

/// One value per phase or step of a drain, serialized as an object keyed by
/// its label, in order. A phase the drain never entered reads zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowByLabel<const N: usize, T> {
    labels: [&'static str; N],
    values: [T; N],
}

impl<const N: usize, T: Copy> RowByLabel<N, T> {
    fn new(labels: [&'static str; N], values: [T; N]) -> Self {
        Self { labels, values }
    }

    /// The value under `label`.
    #[cfg(test)]
    pub(crate) fn value(&self, label: &str) -> Option<T> {
        self.labels
            .iter()
            .position(|known| *known == label)
            .map(|at| self.values[at])
    }
}

impl<const N: usize, T: Serialize> Serialize for RowByLabel<N, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(N))?;
        for (label, value) in self.labels.iter().zip(&self.values) {
            map.serialize_entry(label, value)?;
        }
        map.end()
    }
}

/// The repack whose plan a frame's lightmap drain applied on one pool: the
/// strongest, should the frame drain twice. Its later copy slices read
/// `none`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RowRepack {
    #[default]
    None,
    /// Blocks moved only to the same or a lower layer.
    Downward,
    /// The pool packed its demand from scratch.
    Compaction,
}

impl RowRepack {
    fn of(work: PlaybackPoolCounters) -> Self {
        if work.compactions > 0 {
            Self::Compaction
        } else if work.repacks > 0 {
            Self::Downward
        } else {
            Self::None
        }
    }
}

impl RowDrain {
    pub(crate) fn new(
        admission: DrainAdmission,
        before: PlaybackDrainCounters,
        after: PlaybackDrainCounters,
        late: (Option<u32>, Option<u32>),
    ) -> Self {
        let cold_lightmap = after.lightmap_cold_since(before);
        let cold_sh = after.sh_cold_since(before);
        let lightmap = after.lightmap_pool.since(before.lightmap_pool);
        let mask = after.mask_pool.since(before.mask_pool);
        let lightmap_pool_grew = lightmap.growths > 0;
        let mask_pool_grew = mask.growths > 0;
        let sh = after.sh_drain.zip(before.sh_drain).map(|(a, b)| a.since(b));
        let sh_counts = sh.unwrap_or_default();
        // A gauge: the latest drain's, kept through the difference.
        let budget = sh.and_then(|counts| counts.budget);
        let steps = after.lightmap_steps.map(|steps: PlaybackStepCounters| {
            steps.since(before.lightmap_steps.unwrap_or_default())
        });
        let step_labels = DrainStep::ALL.map(DrainStep::label);
        Self {
            lightmap_admitted_items: admission[StreamResource::LightmapBlock].admitted,
            lightmap_admitted_bytes: admission[StreamResource::LightmapBlock].bytes,
            sh_admitted_items: admission[StreamResource::Sh].admitted,
            sh_admitted_bytes: admission[StreamResource::Sh].bytes,
            probe_admitted_items: admission[StreamResource::ReflectionProbe].admitted,
            probe_admitted_bytes: admission[StreamResource::ReflectionProbe].bytes,
            cold: cold_lightmap || cold_sh,
            cold_lightmap,
            cold_sh,
            pool_grew: lightmap_pool_grew || mask_pool_grew,
            lightmap_pool_grew,
            mask_pool_grew,
            lightmap_pool_repack: RowRepack::of(lightmap),
            lightmap_pool_compaction_failed: lightmap.compaction_rollbacks > 0,
            lightmap_pool_repack_copies: lightmap.repack_copies,
            lightmap_pool_growth_layers_copied: lightmap.growth_layers_copied,
            lightmap_pool_growth_layers_zeroed: lightmap.growth_layers_zeroed,
            mask_pool_repack: RowRepack::of(mask),
            mask_pool_compaction_failed: mask.compaction_rollbacks > 0,
            mask_pool_repack_copies: mask.repack_copies,
            mask_pool_growth_layers_copied: mask.growth_layers_copied,
            mask_pool_growth_layers_zeroed: mask.growth_layers_zeroed,
            lightmap_held: after.lightmap_held_drains > before.lightmap_held_drains,
            lightmap_post_hold_delta: after
                .lightmap_post_hold_target_deltas
                .saturating_sub(before.lightmap_post_hold_target_deltas),
            lightmap_uncharged_bytes: after
                .lightmap_waiter_bytes
                .saturating_sub(before.lightmap_waiter_bytes),
            lightmap_plan_in_flight: after.lightmap_plan_in_flight_drains
                > before.lightmap_plan_in_flight_drains,
            lightmap_plan_frames: if after.lightmap_plans_landed > before.lightmap_plans_landed {
                after.lightmap_last_plan_drains
            } else {
                0
            },
            lightmap_installed_pairs: after
                .lightmap_installs
                .saturating_sub(before.lightmap_installs),
            lightmap_waiter_pairs: after
                .lightmap_waiter_pairs
                .saturating_sub(before.lightmap_waiter_pairs),
            lightmap_steps_ns: steps.map(|steps| RowByLabel::new(step_labels, steps.ns)),
            lightmap_steps_at_ceiling: steps.map(|steps| {
                RowByLabel::new(step_labels, steps.ceiling_stops.map(|stops| stops > 0))
            }),
            lightmap_phases_ns: after.lightmap_phases_ns.map(|ns| {
                let earlier = before.lightmap_phases_ns.unwrap_or_default();
                RowByLabel::new(
                    LightmapDrainPhase::ALL.map(LightmapDrainPhase::label),
                    std::array::from_fn(|phase| ns[phase].saturating_sub(earlier[phase])),
                )
            }),
            lightmap_target_units: after
                .lightmap_target_units
                .saturating_sub(before.lightmap_target_units),
            lightmap_cut_pairs: after
                .lightmap_cut_pairs
                .saturating_sub(before.lightmap_cut_pairs),
            lightmap_band_cuts: after
                .lightmap_band_cuts
                .saturating_sub(before.lightmap_band_cuts),
            lightmap_entries_cleared: after
                .lightmap_entries_cleared
                .saturating_sub(before.lightmap_entries_cleared),
            lightmap_table_write_runs: after
                .lightmap_table_write_runs
                .saturating_sub(before.lightmap_table_write_runs),
            lightmap_stream_wait: after.lightmap_stream_wait.map(|wait| wait.items),
            lightmap_batches_out: after.lightmap_stream_wait.map(|wait| wait.batches),
            probe_installed: after
                .probes
                .installed
                .saturating_sub(before.probes.installed),
            probe_evicted: after.probes.evicted.saturating_sub(before.probes.evicted),
            probe_stream_wait: after.probe_stream_wait.map(|wait| wait.items),
            probe_batches_out: after.probe_stream_wait.map(|wait| wait.batches),
            probe_plan_steps_ns: None,
            probe_plan_cut: None,
            probe_plan_steps_at_ceiling: None,
            lightmap_late_block_frames: late.0,
            sh_late_cluster_frames: late.1,
            sh_evicted_clusters: sh_counts.evicted_clusters,
            sh_released_words: sh_counts.released_words,
            sh_released_rows: sh_counts.released_rows,
            sh_staged_bytes: sh_counts.staged_bytes,
            sh_copy_commands: sh_counts.copy_commands,
            sh_placed_clusters: sh_counts.placed_clusters,
            sh_placed_bytes: sh_counts.placed_bytes,
            sh_installed_clusters: sh_counts.installed_clusters,
            sh_installed_bytes: sh_counts.installed_bytes,
            sh_slices_landed: sh_counts.slices_landed,
            sh_batch_out: sh_counts.drains_with_batch_out > 0,
            sh_stream_batches: sh_counts.stream_batches,
            sh_stream_build_ns: sh_counts.stream_build_ns,
            sh_stream_batch_bytes: sh_counts.stream_batch_bytes,
            sh_stream_busy_ns: sh_counts.stream_busy_ns,
            sh_stream_staging_created: after
                .sh_staging_created
                .saturating_sub(before.sh_staging_created),
            sh_growth_asked: sh_counts.growths_asked > 0,
            sh_grew: sh_counts.growths_swapped > 0,
            sh_growth_slots_copied: sh_counts.growth_slots_copied,
            sh_growth_rows_copied: sh_counts.growth_rows_copied,
            sh_growth_zeroed_bytes: sh_counts.growth_zeroed_bytes,
            sh_carried_clusters: None,
            sh_waiting_clusters: None,
            sh_longest_wait_drains: None,
            sh_longest_mandatory_wait_drains: None,
            sh_longest_wait_while_mandatory_drains: None,
            sh_in_hand_bytes: None,
            sh_largest_landed_bytes: None,
            sh_largest_landed_drains: None,
            sh_budget_ns: budget.map(|budget| budget.time_ns),
            sh_budget_raised: budget.map(|budget| budget.raised),
            sh_landing_bound_bytes: budget.map(|budget| budget.landing_bytes),
            sh_phases_ns: sh.map(|counts: ShDrainCounters| {
                RowByLabel::new(ShDrainPhase::ALL.map(ShDrainPhase::label), counts.phase_ns)
            }),
            sh_steps_at_ceiling: sh.map(|counts| {
                RowByLabel::new(
                    ShLimitedStep::ALL.map(ShLimitedStep::label),
                    counts.ceiling_stops.map(|stops| stops > 0),
                )
            }),
        }
    }

    /// The probe plans' work between the frame's two counter reads; `after`
    /// `None` when probes do not stream. A session new this frame (none at
    /// the frame's start) counts from zero; one replaced mid-frame leaves the
    /// frame reading zero, since the new counters sit below the old read.
    pub(crate) fn with_probe_plan(
        mut self,
        before: Option<ProbePlanCounters>,
        after: Option<ProbePlanCounters>,
    ) -> Self {
        let plans = after.map(|after| after.since(before.unwrap_or_default()));
        self.probe_plan_steps_ns = plans.map(|plans| plans.steps_ns);
        self.probe_plan_cut = plans.map(|plans| plans.cut);
        self.probe_plan_steps_at_ceiling = plans.map(|plans| {
            RowByLabel::new(
                ProbePlanStep::ALL.map(ProbePlanStep::label),
                plans.ceiling_stops.map(|stops| stops > 0),
            )
        });
        self
    }

    /// The SH controller's stream facts after the frame's drain; `None`
    /// when the level's SH does not stream.
    pub(crate) fn with_sh_stream(mut self, facts: Option<ShStreamFacts>) -> Self {
        self.sh_carried_clusters = facts.map(|facts| facts.carried_departures);
        self.sh_waiting_clusters = facts.map(|facts| facts.waiting_clusters);
        self.sh_longest_wait_drains = facts.map(|facts| facts.longest_wait_drains);
        self.sh_longest_mandatory_wait_drains =
            facts.map(|facts| facts.longest_mandatory_wait_drains);
        self.sh_longest_wait_while_mandatory_drains =
            facts.map(|facts| facts.longest_wait_while_mandatory_drains);
        self.sh_in_hand_bytes = facts.map(|facts| facts.in_hand_bytes);
        self.sh_largest_landed_bytes = facts.map(|facts| facts.largest_landed_bytes);
        self.sh_largest_landed_drains = facts.map(|facts| facts.largest_landed_drains);
        self
    }
}

/// Every measured column a row takes from its frame, gathered before the row
/// is pushed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub(crate) struct RowFill {
    /// `null` with CPU timing off, and for a frame the timer excluded (no
    /// surface): its record never composed.
    pub(crate) cpu_ns: Option<RowCpu>,
    /// Fixed ticks the frame ran; absent with `cpu_ns`.
    pub(crate) ticks: Option<u64>,
    pub(crate) drain: RowDrain,
}

impl RowFill {
    pub(crate) fn new(record: Option<&FrameRecord>, mut drain: RowDrain) -> Self {
        // Phase times exist only where the drain stage was timed.
        let sh_drain_timed = record
            .and_then(|record| record.value(RenderStage::ShDrain.label()))
            .is_some();
        if !sh_drain_timed {
            drain.sh_phases_ns = None;
        }
        Self {
            cpu_ns: record.map(RowCpu::from_record),
            ticks: record.and_then(|record| record.value(FrameStage::Ticks.label())),
            drain,
        }
    }
}

/// A frame's GPU times, in microseconds; a span that did not run or
/// decoded malformed reads `null`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct RowGpu {
    /// The first command of the frame's earliest marked encoder (its
    /// lightmap drain, else its SH upload copies, else its frame encoder) to
    /// the last command of its frame encoder: a span, idle gaps between
    /// submissions included, not busy time. The per-frame upload copies
    /// before the first marked encoder and the debug UI after the frame
    /// encoder fall outside it.
    pub(crate) frame_us: Option<f64>,
    /// The lightmap drain's span: its first command to its last, idle gaps
    /// between its submissions included.
    pub(crate) lightmap_drain_us: Option<f64>,
    /// The SH write stream's landed slices' span, likewise, a pool growth's
    /// copies included. Mover depth-tile texels ride the per-frame upload
    /// copies, recorded ahead of the span's mark, so they fall outside it.
    pub(crate) sh_upload_us: Option<f64>,
    /// The landed probe batch's tiles and table rows, its own submission.
    /// Map entries and an eviction's clears ride the frame's upload copies
    /// and fall outside it.
    pub(crate) probe_writes_us: Option<f64>,
    /// Spans that decoded malformed.
    #[serde(skip)]
    pub(crate) malformed: u8,
}

impl From<PlaybackGpuSample> for RowGpu {
    fn from(sample: PlaybackGpuSample) -> Self {
        let spans = [
            sample.whole_frame,
            sample.lightmap_drain,
            sample.sh_upload,
            sample.probe_writes,
        ];
        let micros = |span: PlaybackGpuSpan| match span {
            PlaybackGpuSpan::Nanos(ns) => Some(ns as f64 / 1_000.0),
            PlaybackGpuSpan::Absent | PlaybackGpuSpan::Malformed => None,
        };
        Self {
            frame_us: micros(sample.whole_frame),
            lightmap_drain_us: micros(sample.lightmap_drain),
            sh_upload_us: micros(sample.sh_upload),
            probe_writes_us: micros(sample.probe_writes),
            malformed: spans
                .iter()
                .filter(|span| **span == PlaybackGpuSpan::Malformed)
                .count() as u8,
        }
    }
}

#[cfg(test)]
#[path = "row_hold_tests.rs"]
mod hold_tests;
