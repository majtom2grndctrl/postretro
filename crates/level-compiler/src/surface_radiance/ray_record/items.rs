// One work item's rays: a patch bucket's later-bounce rays or a probe brick's gather rays, from records or traced.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// An item reads its bucket's one chunk, judges each recorded ray, traces the
// rest, and hands each sample's hits to the gather in the cold bake's ray
// order. It writes a new chunk only when it traced a ray; otherwise the
// baseline's chunk is referenced again. At most one chunk read and one being
// built are resident per worker.

use super::super::patches::PatchSet;
use super::buckets::Bucket;
use super::locality::RayCounts;
#[cfg(test)]
use super::locality::SampleKind;
use super::record::{PATCH_KEY_BYTES, PROBE_KEY_BYTES, PatchSampleKey, ProbeSampleKey, RayRecord};
use super::resolve::reevaluate;
use super::resolved::{ItemAnswers, ResolvedPatchRays, ResolvedRay};
use super::retrace::{RetraceReason, judge};
use super::session::{ChunkState, RecordSession, lookup};
use crate::cache::{ChunkRef, RayRecordChunk};
use crate::reporter::UnitKind;
use crate::sh_bake::{Hit, ProbeGridLayout, RaytracingCtx, bounce_hit, gather_hit};

/// A probe's hits in ray order, or `None` for an invalid probe.
pub(crate) type ProbeHits<'h> = Option<&'h [Option<Hit>]>;

/// One item's samples as it builds their chunk: each sample's key and its
/// records, in member order.
struct ItemRecords<const KEY: usize> {
    keys: Vec<[u8; KEY]>,
    records: Vec<u32>,
    rays: usize,
}

impl<const KEY: usize> ItemRecords<KEY> {
    fn new(samples: usize, rays: usize) -> Self {
        Self {
            keys: Vec::with_capacity(samples),
            records: Vec::with_capacity(samples * rays),
            rays,
        }
    }

    /// The chunk of these samples, sorted by key, equal keys once (their
    /// rays and so their records are equal).
    fn into_chunk(self, session: &RecordSession<'_>) -> RayRecordChunk {
        let mut order: Vec<usize> = (0..self.keys.len()).collect();
        order.sort_by(|&a, &b| self.keys[a].cmp(&self.keys[b]));
        order.dedup_by(|a, b| self.keys[*a] == self.keys[*b]);
        let mut chunk = session.new_chunk(KEY, self.rays);
        for sample in order {
            chunk.push_sample(
                &self.keys[sample],
                &self.records[sample * self.rays..(sample + 1) * self.rays],
            );
        }
        chunk
    }
}

/// The resident bytes one item of `samples` samples of `rays` rays holds:
/// the chunk read, the records it builds, and the chunk it writes.
#[cfg(test)]
fn item_bytes(samples: usize, key: usize, rays: usize) -> u64 {
    2 * RayRecordChunk::resident_bytes_bound(samples as u64, key as u32, rays as u32)
}

/// A patch pass's callback: each patch's answers in ray order, and whether
/// a ray of it traced (fresh) or every ray re-evaluated (cached).
pub(crate) type EachPatch<'f> = dyn FnMut(u32, &[ResolvedRay], UnitKind) + 'f;

impl RecordSession<'_> {
    /// The first later bounce of patch bucket `item`: each patch's rays
    /// re-evaluated from the baseline's records, or traced where the edit's
    /// re-trace set or a missing record names them, each once. Their answers
    /// fill the bucket's slot in `resolved`, which every later bounce reads.
    /// `each` takes every patch's answers in ray order, and whether a ray of
    /// it traced. The bucket's chunk for this build is written when a ray
    /// traced, else the baseline's is carried.
    pub(crate) fn first_patch_pass(
        &self,
        ctx: &RaytracingCtx<'_>,
        patches: &PatchSet,
        item: usize,
        resolved: &ResolvedPatchRays,
        each: &mut EachPatch<'_>,
    ) {
        let bucket: &Bucket = &self.patch_plan[item];
        let per = self.patch_rays.per_patch();
        #[cfg(test)]
        let _held = crate::live_bytes::hold(
            "ray-record chunks",
            item_bytes(bucket.members.len(), PATCH_KEY_BYTES, per),
        );
        let state = if self.baseline_has_patch_records() {
            self.read_baseline_chunk(false, bucket.coord)
        } else {
            ChunkState::Unusable(self.missing_reason())
        };
        let mut built = ItemRecords::<PATCH_KEY_BYTES>::new(bucket.members.len(), per);
        let mut answers = ItemAnswers::with_capacity(bucket.members.len() * per);
        let mut counts = RayCounts::default();
        let mut traced_any = !matches!(state, ChunkState::Served(_));
        #[cfg(test)]
        let mut traced = Vec::new();
        for &index in &bucket.members {
            let patch = &patches.patches()[index as usize];
            let key = PatchSampleKey::of(self.geometry, patch);
            let bytes = key.to_bytes();
            let baseline = if !self.baseline_has_patch_records() {
                Err(self.missing_reason())
            } else if !self.baseline_face(key.face_geometry) {
                Err(RetraceReason::NewSample)
            } else {
                state.records(&bytes)
            };
            let start = answers.len();
            let mut in_set = false;
            let mut kind = UnitKind::Cached;
            for (ray, (origin, dir)) in self.patch_rays.of(patch).enumerate() {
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
                        let hit = bounce_hit(ctx, origin, dir);
                        counts.traced[reason as usize] += 1;
                        in_set |= reason.in_retrace_set();
                        traced_any = true;
                        kind = UnitKind::Fresh;
                        #[cfg(test)]
                        traced.push((SampleKind::Patch, index, ray as u32, reason));
                        (hit, RayRecord::of_hit(self.geometry, hit.as_ref()))
                    }
                };
                answers.push(ResolvedRay::of(hit.as_ref()));
                built.records.push(record.0);
            }
            built.keys.push(bytes);
            counts.samples += 1;
            counts.rays += per as u64;
            counts.retraced_samples += u64::from(in_set);
            each(index, answers.since(start), kind);
        }
        drop(state);
        resolved.fill(item, answers);
        let chunk = self.settle(
            false,
            bucket.coord,
            traced_any.then(|| built.into_chunk(self)),
        );
        let _ = self.patch_refs[item].set(chunk);
        let mut tally = self.lock();
        tally.patch.merge(&counts);
        #[cfg(test)]
        tally.traced.extend(traced);
    }

    /// A later bounce past the first over patch bucket `item`: every patch's
    /// answers read from the bucket's slot in `resolved`, with no record
    /// read and no ray resolved again. A slot the first bounce left empty is
    /// resolved here, once, from the chunk the first bounce filed for this
    /// build; a ray whose chunk does not read back at this build's key width
    /// and ray count, or whose record no current triangle accepts, traces,
    /// and `each` hears whether one of the patch's did.
    pub(crate) fn later_patch_pass(
        &self,
        ctx: &RaytracingCtx<'_>,
        patches: &PatchSet,
        item: usize,
        resolved: &ResolvedPatchRays,
        each: &mut EachPatch<'_>,
    ) {
        let bucket: &Bucket = &self.patch_plan[item];
        let per = self.patch_rays.per_patch();
        let (answers, fresh) = match resolved.item(item) {
            Some(answers) => (answers, Vec::new()),
            None => {
                let (answers, fresh) = self.resolve_from_chunk(ctx, patches, item);
                (resolved.fill(item, answers), fresh)
            }
        };
        for (member, &index) in bucket.members.iter().enumerate() {
            let kind = if fresh.get(member).copied().unwrap_or(false) {
                UnitKind::Fresh
            } else {
                UnitKind::Cached
            };
            each(index, &answers[member * per..(member + 1) * per], kind);
        }
    }

    /// Patch bucket `item`'s answers resolved from the chunk filed for it
    /// this build, and per member whether a ray of it traced: the one
    /// resolve of a bucket whose slot the first later bounce left empty.
    fn resolve_from_chunk(
        &self,
        ctx: &RaytracingCtx<'_>,
        patches: &PatchSet,
        item: usize,
    ) -> (ItemAnswers, Vec<bool>) {
        let bucket: &Bucket = &self.patch_plan[item];
        let per = self.patch_rays.per_patch();
        #[cfg(test)]
        let _held = crate::live_bytes::hold(
            "ray-record chunks",
            item_bytes(bucket.members.len(), PATCH_KEY_BYTES, per),
        );
        let chunk = self.patch_refs[item]
            .get()
            .copied()
            .flatten()
            .and_then(|chunk| self.cache.read_chunk(&chunk).served())
            .filter(|chunk| self.fits_rays(false, chunk));
        let mut later_traced = 0u64;
        let mut answers = ItemAnswers::with_capacity(bucket.members.len() * per);
        let mut fresh = Vec::with_capacity(bucket.members.len());
        for &index in &bucket.members {
            let patch = &patches.patches()[index as usize];
            let bytes = PatchSampleKey::of(self.geometry, patch).to_bytes();
            let records = chunk.as_ref().and_then(|chunk| lookup(chunk, &bytes));
            let mut traced = false;
            for (ray, (origin, dir)) in self.patch_rays.of(patch).enumerate() {
                let kept = records.and_then(|records| {
                    reevaluate(ctx, &self.resolver, RayRecord(records[ray]), origin, dir).ok()
                });
                let hit = kept.unwrap_or_else(|| {
                    later_traced += 1;
                    traced = true;
                    bounce_hit(ctx, origin, dir)
                });
                answers.push(ResolvedRay::of(hit.as_ref()));
            }
            fresh.push(traced);
        }
        if later_traced > 0 {
            self.lock().patch.later_traced += later_traced;
        }
        (answers, fresh)
    }

    /// The gather of probe brick `item`: each valid probe's rays
    /// re-evaluated from the baseline's records or traced, as
    /// [`Self::first_patch_pass`] takes a patch's. `each` takes every probe
    /// of the brick in grid order, with its hits when it is valid, and
    /// whether a ray of it traced (an invalid probe traces none).
    pub(crate) fn probe_pass(
        &self,
        ctx: &RaytracingCtx<'_>,
        layout: &ProbeGridLayout,
        item: usize,
        each: &mut dyn FnMut(usize, ProbeHits<'_>, UnitKind),
    ) {
        let brick: &Bucket = &self.probe_plan[item];
        let per = self.probe_rays.per_probe();
        #[cfg(test)]
        let _held = crate::live_bytes::hold(
            "ray-record chunks",
            item_bytes(brick.members.len(), PROBE_KEY_BYTES, per),
        );
        let valid = |probe: usize| layout.validity[probe] != 0;
        let needs_chunk = brick.members.iter().any(|&probe| {
            valid(probe as usize)
                && self
                    .probe_baseline_gap(layout.lattice_coord(probe as usize))
                    .is_none()
        });
        let state = if needs_chunk {
            self.read_baseline_chunk(true, brick.coord)
        } else {
            ChunkState::Unusable(RetraceReason::Unrecorded)
        };
        let mut built = ItemRecords::<PROBE_KEY_BYTES>::new(brick.members.len(), per);
        let mut counts = RayCounts::default();
        let mut traced_any = false;
        #[cfg(test)]
        let mut traced = Vec::new();
        let mut hits: Vec<Option<Hit>> = Vec::with_capacity(per);
        for &probe in &brick.members {
            let probe = probe as usize;
            if !valid(probe) {
                each(probe, None, UnitKind::Cached);
                continue;
            }
            let key = ProbeSampleKey::of(layout, probe);
            let bytes = key.to_bytes();
            let baseline = match self.probe_baseline_gap(key.0) {
                Some(reason) => Err(reason),
                None => state.records(&bytes),
            };
            let origin = super::record::ProbeRays::origin(layout, probe);
            hits.clear();
            let mut in_set = false;
            let mut kind = UnitKind::Cached;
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
                        kind = UnitKind::Fresh;
                        #[cfg(test)]
                        traced.push((SampleKind::Probe, probe as u32, ray as u32, reason));
                        (hit, RayRecord::of_hit(self.geometry, hit.as_ref()))
                    }
                };
                hits.push(hit);
                built.records.push(record.0);
            }
            built.keys.push(bytes);
            counts.samples += 1;
            counts.rays += per as u64;
            counts.retraced_samples += u64::from(in_set);
            each(probe, Some(&hits), kind);
        }
        drop(state);
        let chunk = if built.keys.is_empty() {
            None
        } else {
            self.settle(
                true,
                brick.coord,
                traced_any.then(|| built.into_chunk(self)),
            )
        };
        let _ = self.probe_refs[item].set(chunk);
        let mut tally = self.lock();
        tally.probe.merge(&counts);
        #[cfg(test)]
        tally.traced.extend(traced);
    }

    /// The chunk an item leaves for this build: `written` published, or the
    /// baseline's chunk at `coord` carried when the item traced no ray.
    fn settle(
        &self,
        probes: bool,
        coord: [i32; 3],
        written: Option<RayRecordChunk>,
    ) -> Option<ChunkRef> {
        match written {
            Some(chunk) => {
                let written = self.cache.write_chunk(&chunk);
                self.lock().chunks_written += u64::from(written.is_some());
                written
            }
            None => {
                let carried = self.baseline_ref(probes, coord);
                self.lock().chunks_carried += u64::from(carried.is_some());
                carried
            }
        }
    }
}
