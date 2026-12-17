// A playback row's measured columns: the frame's CPU split, what its drains
// admitted and did, its late counts, and its GPU times. Fixed-size fields, so
// filling a row allocates nothing.
// See: context/lib/rendering_pipeline.md §12

use postretro_renderer::cpu_stages::RenderStage;
use postretro_renderer::{
    PlaybackDrainCounters, PlaybackGpuSample, PlaybackGpuSpan, PlaybackPoolCounters,
    ShDrainCounters, ShDrainPhase,
};
use postretro_stage_timing::{FrameRecord, StageKind, StageSet};
use serde::Serialize;
use serde::ser::SerializeMap;

use crate::cpu_timing::{FrameStage, StreamingStage, derived};
use crate::session::level_streaming::DrainAdmission;
use crate::streaming::request::StreamResource;

/// The derived frame split, every top-level time stage but `ticks`, and the
/// three streaming stages.
pub(crate) const CPU_COLUMNS: usize = 6 + 14 + 3;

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
/// lightmap-family pool's repack and growth did, the frame's late counts, and
/// what the SH drain evicted, released, staged and installed, with its CPU
/// time per phase.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct RowDrain {
    pub(crate) lightmap_admitted_items: usize,
    pub(crate) lightmap_admitted_bytes: u64,
    pub(crate) sh_admitted_items: usize,
    pub(crate) sh_admitted_bytes: u64,
    /// Either drain's staging pool created a buffer.
    pub(crate) cold: bool,
    pub(crate) cold_lightmap: bool,
    /// The SH drain's staging pool created a buffer, the mover depth-tile
    /// flushes made at the SH drain included.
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
    /// Block copies the lightmap pool's repacks recorded this frame, a
    /// spread's later slices included; each records once per plane texture.
    pub(crate) lightmap_pool_repack_copies: u64,
    /// Live layers the lightmap pool's growth slices copied into its new
    /// generation this frame; a growth spreads them over several frames.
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
    /// Bytes the SH drain's upload batches staged, the mover depth-tile
    /// flush's included, as `cold_sh` counts it.
    pub(crate) sh_staged_bytes: u64,
    /// Copy commands those batches recorded.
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
    /// The SH drain's CPU time per phase; `null` with CPU timing off, on a
    /// frame whose `render_sh_drain` did not run, and when the level's SH
    /// does not stream.
    pub(crate) sh_phases_ns: Option<RowShPhases>,
}

/// One SH drain's CPU nanoseconds per phase, keyed by phase label in phase
/// order. A phase the drain never entered reads zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowShPhases([u64; ShDrainPhase::COUNT]);

impl RowShPhases {
    pub(crate) fn value(&self, phase: ShDrainPhase) -> u64 {
        self.0[phase as usize]
    }
}

impl Serialize for RowShPhases {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(ShDrainPhase::COUNT))?;
        for phase in ShDrainPhase::ALL {
            map.serialize_entry(phase.label(), &self.value(phase))?;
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
        Self {
            lightmap_admitted_items: admission[StreamResource::LightmapBlock].admitted,
            lightmap_admitted_bytes: admission[StreamResource::LightmapBlock].bytes,
            sh_admitted_items: admission[StreamResource::Sh].admitted,
            sh_admitted_bytes: admission[StreamResource::Sh].bytes,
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
            sh_phases_ns: sh.map(|counts: ShDrainCounters| RowShPhases(counts.phase_ns)),
        }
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
    /// The SH upload copies' span, likewise, the mover depth-tile flushes
    /// made at the SH drain included.
    pub(crate) sh_upload_us: Option<f64>,
    /// Spans that decoded malformed.
    #[serde(skip)]
    pub(crate) malformed: u8,
}

impl From<PlaybackGpuSample> for RowGpu {
    fn from(sample: PlaybackGpuSample) -> Self {
        let spans = [sample.whole_frame, sample.lightmap_drain, sample.sh_upload];
        let micros = |span: PlaybackGpuSpan| match span {
            PlaybackGpuSpan::Nanos(ns) => Some(ns as f64 / 1_000.0),
            PlaybackGpuSpan::Absent | PlaybackGpuSpan::Malformed => None,
        };
        Self {
            frame_us: micros(sample.whole_frame),
            lightmap_drain_us: micros(sample.lightmap_drain),
            sh_upload_us: micros(sample.sh_upload),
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
