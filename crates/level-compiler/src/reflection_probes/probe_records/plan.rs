// Reflection-probe work plan: per probe, serve its entry, judge or re-shade from its records, or capture it whole.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)
//
// A summary under this build's identity key means the probe's rays read as
// they did when it was filed: an entry miss then is a light edit, a mip
// flip up or a lost entry, which re-shades and never consults the dense
// cutoff. No summary means a geometry edit (or a lost summary): the records
// are judged against the triangles changed since their stamp, after the
// dense cutoff.

use super::record::ProbeRecordSet;
use super::snapshot::Stamp;
use crate::cache::ProbePart;
use crate::reach_geometry::{DenseSignal, bakes_whole};
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::probe_cache::{Lookup, ProbeCache, Served};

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
    Served(Box<Served>),
    /// Capture whole, writing records when admitted.
    Capture(CaptureWhy),
    /// Re-shade from records valid at this build's geometry.
    Reshade(RecordedProbe),
    /// Judge records valid at an earlier geometry, or whose summary is
    /// lost, then serve or re-shade. `summary_hit`: the summary under this
    /// build's key read, so only the entry is missing and the probe re-shades
    /// whatever the verdict.
    Judge {
        records: RecordedProbe,
        summary_hit: bool,
    },
}

impl ProbeCache<'_> {
    /// Look the probe at `index` (placement order) up and plan its work.
    pub(in crate::reflection_probes) fn plan(
        &self,
        index: usize,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> (Lookup, Plan) {
        let lookup = self.look_up(probe, exclusion);
        let plan = self.plan_of(index, &lookup);
        (lookup, plan)
    }

    fn plan_of(&self, index: usize, lookup: &Lookup) -> Plan {
        // A probe that keeps its record set unread may hold it at any
        // earlier stamp: no earlier snapshot is removed this build. A served
        // probe whose set this build already re-filed (its twin's, judged in
        // an earlier window) holds it at this build's stamp.
        if let Some(served) = self.serve(lookup) {
            if !self.snapshots.refiled(&lookup.ray_key) {
                self.snapshots.note_unread();
            }
            return Plan::Served(Box::new(served));
        }
        if !self.admission.admits(index) {
            self.snapshots.note_unread();
            return Plan::Capture(CaptureWhy::PricedOff);
        }
        let Some(bytes) = self
            .cache
            .get_probe_part(ProbePart::Records, &lookup.ray_key)
        else {
            return Plan::Capture(CaptureWhy::NoRecords);
        };
        let Some(set) = ProbeRecordSet::from_bytes(&bytes, self.tile.interior()) else {
            log::warn!("[cache] corrupt reflection-probe records; capturing the probe whole");
            return Plan::Capture(CaptureWhy::Lost);
        };
        let stamp = self.snapshots.stamp(self.cache, &self.current, set.stamp);
        if matches!(stamp, Stamp::Since(_)) {
            self.snapshots.note_read(set.stamp, &lookup.ray_key);
        }
        let summary_hit = lookup.summary.is_some();
        match &stamp {
            Stamp::Lost => Plan::Capture(CaptureWhy::Lost),
            Stamp::Current if summary_hit => Plan::Reshade(RecordedProbe { set, stamp }),
            Stamp::Since(diff)
                if !summary_hit
                    && bakes_whole(self.cache, DenseSignal::ReflectionProbeMap, diff.share)
                        .is_some() =>
            {
                Plan::Capture(CaptureWhy::Dense)
            }
            Stamp::Current | Stamp::Since(_) => Plan::Judge {
                records: RecordedProbe { set, stamp },
                summary_hit,
            },
        }
    }
}
