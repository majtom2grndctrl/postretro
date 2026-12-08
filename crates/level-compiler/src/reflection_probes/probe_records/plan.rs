// Reflection-probe work plan: per probe, serve its entry, judge or re-shade from its records, or capture it whole.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)
//
// A summary under this build's identity key means the probe's rays read as
// they did when it was filed: an entry miss then is a light edit, a shadow
// segment edit past a clipped reach, a mip flip up or a lost entry, which
// re-shades and never consults the dense cutoff. No summary means a
// geometry edit in the probe's scope (or a lost summary): the records are
// judged against the triangles changed since their stamp, after the dense
// cutoff. At `low` a clipped probe first reads its full-reach entry
// (`probe_reach::high_first`).

use super::record::ProbeRecordSet;
use super::snapshot::Stamp;
use crate::cache::ProbePart;
use crate::reach_geometry::{DenseSignal, bakes_whole};
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::probe_cache::{Lookup, ProbeCache, Served};
use crate::reflection_probes::probe_reach::reach_share;

/// Why a probe captured whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureWhy {
    /// No cache: `--release` or `--no-cache`.
    Uncached,
    /// No record set under its ray key.
    NoRecords,
    /// Its records are priced off this build.
    PricedOff,
    /// The triangles changed since its records' stamp passed the dense
    /// cutoff.
    Dense,
    /// Its record set or its stamp's snapshot is missing, corrupt or
    /// oversized.
    Lost,
}

/// What one probe's capture cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeWork {
    /// Served from its entry.
    Hit,
    /// Served from its entry after its records were judged: no edit reaches
    /// its rays or their shadow segments.
    HitJudged,
    /// Re-shaded from its records, no primary ray traced.
    Reshaded,
    /// Re-shaded from its records with `rays` primary rays traced again.
    PartlyRetraced {
        rays: u64,
    },
    CapturedWhole(CaptureWhy),
}

/// A probe's record set and how its stamp stands against this build.
pub(in crate::reflection_probes) struct RecordedProbe {
    pub(in crate::reflection_probes) set: ProbeRecordSet,
    pub(in crate::reflection_probes) stamp: Stamp,
}

/// What a probe does this build, before any ray.
pub(in crate::reflection_probes) enum Plan {
    /// Served from an entry: [`ProbeWork::Hit`], or [`ProbeWork::HitJudged`]
    /// after its records were judged.
    Served(Box<Served>, ProbeWork),
    /// Capture whole; `superseded` is the stamp of records it replaces.
    Capture {
        why: CaptureWhy,
        superseded: Option<[u8; 32]>,
    },
    /// Re-shade from records traced against this build's geometry.
    Reshade(RecordedProbe),
    /// Judge records traced against an earlier geometry, or whose summary
    /// is lost, then serve the entry filed under their stamp's keys when the
    /// verdict is clean, or re-shade.
    Judge { records: RecordedProbe },
}

impl ProbeCache<'_> {
    /// Look the probe at `index` (placement order) up and plan its work. A
    /// clipped probe is served from its full-reach entry when one holds,
    /// as a `high` build would serve it, and planned at its reach otherwise.
    pub(in crate::reflection_probes) fn plan(
        &self,
        index: usize,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> (Lookup, Plan) {
        if exclusion.reach().clips()
            && let Some((lookup, served, work)) = self.serve_full_reach(index, probe, exclusion)
        {
            return (lookup, Plan::Served(served, work));
        }
        let lookup = self.look_up(probe, exclusion);
        let plan = self.plan_of(index, &lookup);
        (lookup, plan)
    }

    fn plan_of(&self, index: usize, lookup: &Lookup) -> Plan {
        if let Some(served) = self.serve(lookup) {
            return Plan::Served(Box::new(served), ProbeWork::Hit);
        }
        let capture = |why| Plan::Capture {
            why,
            superseded: None,
        };
        if !self.admission.admits(index) {
            return capture(CaptureWhy::PricedOff);
        }
        let Some(bytes) = self
            .cache
            .get_probe_part(ProbePart::Records, &lookup.ray_key)
        else {
            return capture(CaptureWhy::NoRecords);
        };
        let Some(set) = ProbeRecordSet::from_bytes(&bytes, self.tile.interior()) else {
            log::warn!("[cache] corrupt reflection-probe records; capturing the probe whole");
            return capture(CaptureWhy::Lost);
        };
        let stamp = self.snapshots.stamp(self.cache, &self.current, set.stamp);
        let superseded = Some(set.stamp);
        let summary_hit = lookup.summary.is_some();
        match &stamp {
            Stamp::Lost => Plan::Capture {
                why: CaptureWhy::Lost,
                superseded,
            },
            Stamp::Current if summary_hit => Plan::Reshade(RecordedProbe { set, stamp }),
            // The share over the map at full reach, over the reach box when
            // clipped: an edit past every ray changes no share of it.
            Stamp::Since(diff)
                if !summary_hit
                    && bakes_whole(
                        self.cache,
                        DenseSignal::ReflectionProbeReach,
                        reach_share(&diff.baseline, self.current.set(), &lookup.scope)
                            .unwrap_or(diff.share),
                    )
                    .is_some() =>
            {
                Plan::Capture {
                    why: CaptureWhy::Dense,
                    superseded,
                }
            }
            Stamp::Current | Stamp::Since(_) => Plan::Judge {
                records: RecordedProbe { set, stamp },
            },
        }
    }
}
