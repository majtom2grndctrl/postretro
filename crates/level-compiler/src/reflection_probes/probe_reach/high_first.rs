// Reflection-probe `low` builds read `high` first: a clipped probe served from its full-reach entry, as a `high` build would serve it, before any clipped part.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity)
//
// As a `low` mover pose reads its `high` entry first. A `high` build keys
// every probe at full reach, so it never reads a clipped part, and a record
// written at one reach is never read at another: the ray key folds reach.

use super::ProbeReach;
use crate::cache::ProbePart;
use crate::reach_geometry::{DenseSignal, bakes_whole};
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::probe_cache::{Lookup, ProbeCache, Served};
use crate::reflection_probes::probe_records::{
    Judgement, ProbeRecordSet, ProbeResolver, ProbeWork, Stamp, judge_row,
};

impl ProbeCache<'_> {
    /// The probe at `index` (placement order) served from its full-reach
    /// entry, or `None`: its entry under the full-reach keys, or, after a
    /// geometry edit, the entry its full-reach records' judge finds no edit
    /// reaches, both exactly what a `high` build serves. Anything a `high`
    /// build would re-shade or capture leaves the probe to its clipped
    /// capture. Its full-reach records are judged here, rows in turn, on the
    /// planning worker.
    pub(in crate::reflection_probes) fn serve_full_reach(
        &self,
        index: usize,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> Option<(Lookup, Box<Served>, ProbeWork)> {
        let full = exclusion.clone().with_reach(ProbeReach::Full);
        let lookup = self.look_up(probe, &full);
        if let Some(served) = self.serve(&lookup) {
            return Some((lookup, Box::new(served), ProbeWork::Hit));
        }
        // A summary with no entry is a light edit: `high` re-shades.
        if lookup.summary.is_some() || !self.admission.admits(index) {
            return None;
        }
        let bytes = self
            .cache
            .get_probe_part(ProbePart::Records, &lookup.ray_key)?;
        let set = ProbeRecordSet::from_bytes(&bytes, self.tile.interior())?;
        let stamp = self.snapshots.stamp(self.cache, &self.current, set.stamp);
        match &stamp {
            Stamp::Since(diff)
                if bakes_whole(self.cache, DenseSignal::ReflectionProbeReach, diff.share)
                    .is_none() => {}
            _ => return None,
        }
        let scene = self.derived.scene();
        let resolver = ProbeResolver::new(&self.current, stamp.clone(), &full);
        let judgement = Judgement::of_rows((0..set.interior).map(|row| {
            judge_row(
                scene,
                &full,
                &resolver,
                &set,
                probe.capture_point_vec3(),
                row,
            )
        }));
        if !judgement.is_clean() {
            return None;
        }
        let served = self.serve_judged(&lookup, &full, &stamp, &judgement.faces)?;
        Some((lookup, Box::new(served), ProbeWork::HitJudged))
    }
}
