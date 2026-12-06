// What the SH ray records saved and cost one build: rays re-evaluated, re-traced by reason, chunks written.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Progress reporting
//
// A re-evaluated ray is cached work; a traced ray is fresh. The re-trace set
// (new or changed samples, validity changes, crossings) is the edit's own
// cost; eviction and unrecorded rays are counted apart.

use super::chunk_memo::ChunkMemoReport;
use super::retrace::RetraceReason;
use crate::cache::RayEvictionCost;
use crate::geometry::StableFaceId;
use crate::reach_geometry::ChangedShare;

/// How the build's SH rays met their records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RecordOutcome {
    /// No cache, or a stage that gathered nothing: no record read or kept.
    #[default]
    Off,
    /// The gathered volume hit: no ray traced or re-evaluated.
    VolumeHit,
    /// Priced past the ray-record ceiling: SH traced whole, no record kept.
    PastCeiling,
    /// Records read where a baseline held them, and kept.
    Recorded {
        /// The manifest under this build's own key served as the baseline.
        exact: bool,
        /// Any baseline manifest served.
        baseline: bool,
    },
}

/// One ray kind's counts at its first pass: the first later bounce for
/// patch rays, the gather for probe rays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RayCounts {
    /// Samples (patches or valid probes) the pass took.
    pub(crate) samples: u64,
    /// Of those, samples with a ray in the re-trace set.
    pub(crate) retraced_samples: u64,
    pub(crate) rays: u64,
    pub(crate) reevaluated: u64,
    /// Rays whose chunk the ray-chunk memo served from records kept as
    /// read: neither re-evaluated nor traced.
    pub(crate) served: u64,
    /// Rays traced fresh, by [`RetraceReason`] (indexed by its position in
    /// [`RetraceReason::ALL`]).
    pub(crate) traced: [u64; RetraceReason::ALL.len()],
    /// Patch rays traced again at a later bounce past the first: their
    /// chunk could not be read back. Zero for probes.
    pub(crate) later_traced: u64,
    /// Patch rays the memo served at the first later bounce and a later
    /// bounce's miss then re-evaluated from their filed chunk, once each.
    /// Zero for probes.
    pub(crate) later_reevaluated: u64,
}

impl RayCounts {
    pub(crate) fn traced_for(&self, reason: RetraceReason) -> u64 {
        self.traced[reason as usize]
    }

    /// Rays of the edit's re-trace set.
    pub(crate) fn retrace_set(&self) -> u64 {
        RetraceReason::ALL
            .iter()
            .filter(|reason| reason.in_retrace_set())
            .map(|&reason| self.traced_for(reason))
            .sum()
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        self.samples += other.samples;
        self.retraced_samples += other.retraced_samples;
        self.rays += other.rays;
        self.reevaluated += other.reevaluated;
        self.served += other.served;
        for (sum, add) in self.traced.iter_mut().zip(other.traced) {
            *sum += add;
        }
        self.later_traced += other.later_traced;
        self.later_reevaluated += other.later_reevaluated;
    }
}

/// The build's SH ray-record locality: what the Build Summary's cost causes
/// read. Re-evaluated rays count cached; traced rays
/// count fresh.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RayRecordLocality {
    pub(crate) outcome: RecordOutcome,
    pub(crate) patch: RayCounts,
    pub(crate) probe: RayCounts,
    /// Set when the changed set passed the dense-change threshold: every
    /// ray traced whole, as cold, under [`RetraceReason::DenseChange`].
    pub(crate) dense: Option<ChangedShare>,
    /// Triangles in the diff against the baseline, old and new.
    pub(crate) changed_triangles: u64,
    /// Faces holding a changed triangle of the current geometry, sorted,
    /// once each: what the Build Summary names by source brush.
    pub(crate) changed_faces: Vec<StableFaceId>,
    /// Chunks this build wrote: each holds a traced ray.
    pub(crate) chunks_written: u64,
    /// Chunks this build referenced again as the baseline's files.
    pub(crate) chunks_carried: u64,
    /// Rays traced because a sweep evicted their chunks, and the chunks.
    pub(crate) eviction: RayEvictionCost,
    /// What the ray-chunk memo served and cost.
    pub(crate) chunks: ChunkMemoReport,
    /// Test only: every ray traced at its first pass, as (kind, sample
    /// index in the patch set or probe grid, ray index, reason).
    #[cfg(test)]
    pub(crate) traced: Vec<(SampleKind, u32, u32, RetraceReason)>,
}

/// Which sample a traced ray left from.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum SampleKind {
    Patch,
    Probe,
}

impl RayRecordLocality {
    pub(crate) fn with_outcome(outcome: RecordOutcome) -> Self {
        Self {
            outcome,
            ..Self::default()
        }
    }

    /// SH rays of the edit's re-trace set, patch and probe: what the Build
    /// Summary's cost lines read.
    pub(crate) fn retrace_set(&self) -> u64 {
        self.patch.retrace_set() + self.probe.retrace_set()
    }

    /// One `[cache]` line for the build.
    pub(crate) fn log(&self) {
        let rays = |kind: &str, counts: &RayCounts| {
            let mut causes: Vec<String> = RetraceReason::ALL
                .iter()
                .filter(|reason| !reason.in_retrace_set())
                .filter_map(|&reason| {
                    let count = counts.traced_for(reason);
                    (count > 0).then(|| format!("{count} for {}", reason.label()))
                })
                .collect();
            if counts.later_traced > 0 {
                causes.push(format!(
                    "{} at later bounces whose chunk did not read back",
                    counts.later_traced
                ));
            }
            format!(
                "{kind} rays {} re-traced (re-trace set, {} of {} samples), {} re-evaluated of {}, \
                 {} served by the chunk memo{}{}",
                counts.retrace_set(),
                counts.retraced_samples,
                counts.samples,
                counts.reevaluated,
                counts.rays,
                counts.served,
                if counts.later_reevaluated > 0 {
                    format!(
                        " ({} of the served re-evaluated at a later bounce)",
                        counts.later_reevaluated
                    )
                } else {
                    String::new()
                },
                if causes.is_empty() {
                    String::new()
                } else {
                    format!("; also traced: {}", causes.join(", "))
                }
            )
        };
        match self.outcome {
            RecordOutcome::Off => {}
            RecordOutcome::VolumeHit => {
                log::info!("[cache] sh_ray_records: volume hit, no SH ray traced or re-evaluated");
            }
            RecordOutcome::PastCeiling => {
                log::info!(
                    "[cache] sh_ray_records: past the ceiling, every SH ray traced and none kept"
                );
            }
            RecordOutcome::Recorded { exact, baseline } => log::info!(
                "[cache] sh_ray_records: {}; {}; {}; {} changed triangles; chunks {} written, {} carried",
                match self.dense {
                    _ if exact => "own manifest".to_owned(),
                    Some(share) => format!(
                        "traced whole, changed set {}% of the map ({} of {} triangles) past the dense-change threshold",
                        share.percent(),
                        share.changed,
                        share.reach
                    ),
                    None if baseline => "diffed against the nearest baseline".to_owned(),
                    None => "no baseline".to_owned(),
                },
                rays("patch", &self.patch),
                rays("probe", &self.probe),
                self.changed_triangles,
                self.chunks_written,
                self.chunks_carried,
            ),
        }
        if matches!(self.outcome, RecordOutcome::Recorded { .. }) {
            self.chunks.log();
        }
    }
}
