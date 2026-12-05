// One probe brick's gather rays: its baseline chunk, records kept as read, or every valid probe's rays resolved or traced.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::super::buckets::Bucket;
use super::super::locality::RayCounts;
#[cfg(test)]
use super::super::locality::SampleKind;
use super::super::record::{PROBE_KEY_BYTES, ProbeRays, ProbeSampleKey, RayRecord};
use super::super::retrace::{RetraceReason, judge};
use super::super::session::{ChunkState, RecordSession};
use super::ItemRecords;
use crate::sh_bake::{Hit, ProbeGridLayout, RaytracingCtx, gather_hit};

/// A probe brick's gather rays answered: each valid member's records and
/// hits in ray order, valid members in brick order, and per valid member
/// whether a ray of it traced.
pub(crate) struct ResolvedBrick {
    pub(crate) records: Vec<u32>,
    pub(crate) hits: Vec<Option<Hit>>,
    pub(crate) fresh: Vec<bool>,
}

impl ResolvedBrick {
    /// Valid member `nth`'s hits, in ray order.
    pub(crate) fn hits_of(&self, nth: usize, per: usize) -> &[Option<Hit>] {
        &self.hits[nth * per..(nth + 1) * per]
    }
}

/// Host bytes one brick's answered rays hold: a record and a hit per ray of
/// every member.
pub(crate) fn resolved_brick_bytes(members: u64, rays: u64) -> Option<u64> {
    members
        .checked_mul(rays)?
        .checked_mul((size_of::<u32>() + size_of::<Option<Hit>>()) as u64)
}

impl RecordSession<'_> {
    /// The baseline's chunk of probe brick `item`, read once, when a valid
    /// probe of it should have records there.
    pub(crate) fn read_probe_chunk(&self, layout: &ProbeGridLayout, item: usize) -> ChunkState {
        let brick: &Bucket = &self.probe_plan[item];
        let needs_chunk = brick.members.iter().any(|&probe| {
            layout.validity[probe as usize] != 0
                && self
                    .probe_baseline_gap(layout.lattice_coord(probe as usize))
                    .is_none()
        });
        if needs_chunk {
            self.read_baseline_chunk(true, brick.coord)
        } else {
            ChunkState::Unusable(RetraceReason::Unrecorded)
        }
    }

    /// Probe brick `item`'s records, valid members in brick order, as
    /// `state` holds them, when they are this build's without a judge: no
    /// triangle changed and every valid member's records read. `None`
    /// otherwise.
    pub(crate) fn kept_probe_records(
        &self,
        layout: &ProbeGridLayout,
        item: usize,
        state: &ChunkState,
    ) -> Option<Vec<u32>> {
        if !self.geometry_unchanged() || !matches!(state, ChunkState::Served(_)) {
            return None;
        }
        let brick: &Bucket = &self.probe_plan[item];
        let mut records = Vec::with_capacity(brick.members.len() * self.probe_rays.per_probe());
        for &probe in &brick.members {
            let probe = probe as usize;
            if layout.validity[probe] == 0 {
                continue;
            }
            let key = ProbeSampleKey::of(layout, probe);
            if self.probe_baseline_gap(key.0).is_some() {
                return None;
            }
            records.extend_from_slice(state.records(&key.to_bytes()).ok()?);
        }
        Some(records)
    }

    /// The gather rays of probe brick `item`, with `state` its baseline
    /// chunk as read: each valid probe's rays re-evaluated from the
    /// baseline's records or traced, each once, as a patch bucket's are.
    /// The brick's chunk for this build is written when a ray traced, else
    /// the baseline's is carried; a brick with no valid probe leaves none.
    pub(crate) fn resolve_probe_brick(
        &self,
        ctx: &RaytracingCtx<'_>,
        layout: &ProbeGridLayout,
        item: usize,
        state: ChunkState,
    ) -> ResolvedBrick {
        let brick: &Bucket = &self.probe_plan[item];
        let per = self.probe_rays.per_probe();
        #[cfg(test)]
        let _held = crate::live_bytes::hold(
            "ray-record chunks",
            super::item_bytes(brick.members.len(), PROBE_KEY_BYTES, per),
        );
        let valid = |probe: usize| layout.validity[probe] != 0;
        let valid_count = brick.members.iter().filter(|&&p| valid(p as usize)).count();
        let mut built = ItemRecords::<PROBE_KEY_BYTES>::new(valid_count, per);
        let mut hits: Vec<Option<Hit>> = Vec::with_capacity(valid_count * per);
        #[cfg(test)]
        let _hits = crate::live_bytes::hold_vec("ray-record chunks", &hits);
        let mut fresh = Vec::with_capacity(valid_count);
        let mut counts = RayCounts::default();
        let mut traced_any = false;
        #[cfg(test)]
        let mut traced = Vec::new();
        for &probe in &brick.members {
            let probe = probe as usize;
            if !valid(probe) {
                continue;
            }
            let key = ProbeSampleKey::of(layout, probe);
            let bytes = key.to_bytes();
            let baseline = match self.probe_baseline_gap(key.0) {
                Some(reason) => Err(reason),
                None => state.records(&bytes),
            };
            let origin = ProbeRays::origin(layout, probe);
            let mut in_set = false;
            let mut member_traced = false;
            for (ray, (origin, dir)) in self.probe_rays.of(origin).enumerate() {
                let verdict = baseline.and_then(|records| {
                    let record = RayRecord(records[ray]);
                    judge(ctx, &self.resolver, &self.changed, record, origin, dir)
                        .map(|hit| (hit, record))
                });
                let (hit, record) = match verdict {
                    Ok(kept) => {
                        counts.reevaluated += 1;
                        kept
                    }
                    Err(reason) => {
                        let hit = gather_hit(ctx, origin, dir);
                        counts.traced[reason as usize] += 1;
                        in_set |= reason.in_retrace_set();
                        traced_any = true;
                        member_traced = true;
                        #[cfg(test)]
                        traced.push((SampleKind::Probe, probe as u32, ray as u32, reason));
                        (hit, RayRecord::of_hit(self.geometry, hit.as_ref()))
                    }
                };
                hits.push(hit);
                built.records.push(record.0);
            }
            built.keys.push(bytes);
            fresh.push(member_traced);
            counts.samples += 1;
            counts.rays += per as u64;
            counts.retraced_samples += u64::from(in_set);
        }
        drop(state);
        let chunk = if built.keys.is_empty() {
            None
        } else {
            self.settle(true, brick.coord, traced_any.then(|| built.to_chunk(self)))
        };
        let _ = self.probe_refs[item].set(chunk);
        let mut tally = self.lock();
        tally.probe.merge(&counts);
        #[cfg(test)]
        tally.traced.extend(traced);
        ResolvedBrick {
            records: built.records,
            hits,
            fresh,
        }
    }

    /// Probe brick `item` served whole by the ray-chunk memo from records
    /// kept as read: no ray resolves, and the baseline's chunk is carried as
    /// this build's before the manifest is written.
    pub(crate) fn serve_probe_brick(&self, layout: &ProbeGridLayout, item: usize) {
        let brick: &Bucket = &self.probe_plan[item];
        let valid = brick
            .members
            .iter()
            .filter(|&&probe| layout.validity[probe as usize] != 0)
            .count() as u64;
        let rays = valid * self.probe_rays.per_probe() as u64;
        let chunk = self.settle(true, brick.coord, None);
        let _ = self.probe_refs[item].set(chunk);
        let mut tally = self.lock();
        tally.probe.samples += valid;
        tally.probe.rays += rays;
        tally.probe.served += rays;
    }

    /// Probe brick `item` holds no valid probe: no ray, no chunk.
    pub(crate) fn skip_probe_brick(&self, item: usize) {
        let _ = self.probe_refs[item].set(None);
    }
}
