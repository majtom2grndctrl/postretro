// Reflection-probe cache line: probes hit, re-shaded, partly re-traced and captured whole, with the bytes each probe part moved.
// See: context/lib/build_pipeline.md §Build Cache (Budget observability) · §Progress reporting

use super::plan::{CaptureWhy, ProbeWork};
use crate::cache::{ProbePart, StageCache};
use crate::reflection_probes::STAGE_ID;

/// This build's probe part reads and writes, in bytes, per part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::reflection_probes) struct PartTally {
    /// Per part in [`ProbePart::ALL`] order: bytes read, bytes written.
    parts: [[u64; 2]; 4],
}

impl PartTally {
    pub(in crate::reflection_probes) fn of(cache: &StageCache) -> Self {
        Self {
            parts: ProbePart::ALL.map(|part| {
                let tally = cache.probe_part_tally(part);
                [tally.read_bytes, tally.written_bytes]
            }),
        }
    }

    pub(in crate::reflection_probes) fn since(self, before: Self) -> Self {
        let mut parts = self.parts;
        for (part, earlier) in parts.iter_mut().zip(before.parts) {
            for (value, earlier) in part.iter_mut().zip(earlier) {
                *value -= earlier;
            }
        }
        Self { parts }
    }
}

/// The build's probe work by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::reflection_probes) struct WorkCounts {
    pub(in crate::reflection_probes) hit: usize,
    /// Of `hit`, those served after their records were judged.
    pub(in crate::reflection_probes) judged: usize,
    pub(in crate::reflection_probes) reshaded: usize,
    pub(in crate::reflection_probes) partly_retraced: usize,
    /// Primary rays the partly re-traced probes traced again.
    pub(in crate::reflection_probes) retraced_rays: u64,
    pub(in crate::reflection_probes) whole: usize,
    /// Of `whole`, those past the dense-change cutoff.
    pub(in crate::reflection_probes) dense: usize,
}

impl WorkCounts {
    pub(in crate::reflection_probes) fn of(work: &[ProbeWork]) -> Self {
        let mut counts = Self::default();
        for work in work {
            match *work {
                ProbeWork::Hit => counts.hit += 1,
                ProbeWork::HitJudged => {
                    counts.hit += 1;
                    counts.judged += 1;
                }
                ProbeWork::Reshaded => counts.reshaded += 1,
                ProbeWork::PartlyRetraced { rays } => {
                    counts.partly_retraced += 1;
                    counts.retraced_rays += rays;
                }
                ProbeWork::CapturedWhole(why) => {
                    counts.whole += 1;
                    counts.dense += usize::from(why == CaptureWhy::Dense);
                }
            }
        }
        counts
    }
}

/// The stage's one cache line: a hit when every probe was served, else a
/// miss, then the probes by work and the bytes each part moved.
pub(in crate::reflection_probes) fn log_cache_line(
    counts: &WorkCounts,
    probes: usize,
    tally: &PartTally,
) {
    let part = |part: ProbePart| {
        let [read, written] = tally.parts[part as usize];
        format!("{} {read} B read, {written} B written", part.dir())
    };
    log::info!(
        "[cache] {STAGE_ID} {}: {} of {probes} probe(s) hit ({} after judging records), {} \
         re-shaded, {} partly re-traced ({} rays), {} captured whole ({} past the dense-change \
         cutoff); {}; {}; {}; {}",
        if counts.hit == probes { "hit" } else { "miss" },
        counts.hit,
        counts.judged,
        counts.reshaded,
        counts.partly_retraced,
        counts.retraced_rays,
        counts.whole,
        counts.dense,
        part(ProbePart::Entry),
        part(ProbePart::Summary),
        part(ProbePart::Records),
        part(ProbePart::Geometry),
    );
}
