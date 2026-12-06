// One work item's rays: a patch bucket's later-bounce rays or a probe brick's gather rays, from records or traced.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// An item reads its bucket's one chunk, judges each recorded ray, traces the
// rest, and hands each sample's answers back in the cold bake's ray order.
// It writes a new chunk only when it traced a ray; otherwise the baseline's
// chunk is referenced again. Where no triangle changed and every sample's
// records read, the records stand as they are, unjudged: the ray-chunk memo
// keys on them before any ray resolves. At most one chunk read and one
// being built are resident per worker.

mod probe;

pub(crate) use probe::{ResolvedBrick, resolved_brick_bytes};

use super::super::patches::PatchSet;
use super::buckets::Bucket;
use super::locality::RayCounts;
#[cfg(test)]
use super::locality::SampleKind;
use super::record::{PATCH_KEY_BYTES, PatchSampleKey, RayRecord};
use super::resolve::reevaluate;
use super::resolved::{ItemAnswers, ResolvedPatchRays, ResolvedRay};
use super::retrace::{RetraceReason, judge};
use super::session::{ChunkState, RecordSession, lookup};
use crate::cache::{ChunkRef, RayRecordChunk};
use crate::sh_bake::{RaytracingCtx, bounce_hit};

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
    fn to_chunk(&self, session: &RecordSession<'_>) -> RayRecordChunk {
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

/// A patch bucket's records after its first later bounce: each member's
/// rays in member order, and per member whether a ray of it traced.
pub(crate) struct BucketRecords {
    pub(crate) records: Vec<u32>,
    pub(crate) fresh: Vec<bool>,
}

impl RecordSession<'_> {
    /// Whether no triangle changed against the baseline: every recorded
    /// ray's segment then stands, so a record is this build's as read.
    fn geometry_unchanged(&self) -> bool {
        self.changed.added() + self.changed.removed() == 0
    }

    /// The baseline's chunk of patch bucket `item`, read once.
    pub(crate) fn read_patch_chunk(&self, item: usize) -> ChunkState {
        if self.baseline_has_patch_records() {
            self.read_baseline_chunk(false, self.patch_plan[item].coord)
        } else {
            ChunkState::Unusable(self.missing_reason())
        }
    }

    /// Patch bucket `item`'s records in member order as `state` holds
    /// them, when they are this build's without a judge: no triangle
    /// changed and every member's records read. `None` otherwise.
    pub(crate) fn kept_patch_records(
        &self,
        patches: &PatchSet,
        item: usize,
        state: &ChunkState,
    ) -> Option<Vec<u32>> {
        if !self.geometry_unchanged() || !matches!(state, ChunkState::Served(_)) {
            return None;
        }
        let bucket: &Bucket = &self.patch_plan[item];
        let mut records = Vec::with_capacity(bucket.members.len() * self.patch_rays.per_patch());
        for &index in &bucket.members {
            let key = PatchSampleKey::of(self.geometry, &patches.patches()[index as usize]);
            if !self.baseline_face(key.face_geometry) {
                return None;
            }
            records.extend_from_slice(state.records(&key.to_bytes()).ok()?);
        }
        Some(records)
    }

    /// The first later bounce's answers for patch bucket `item`, with
    /// `state` its baseline chunk as read: each patch's rays re-evaluated
    /// from the baseline's records, or traced where the edit's re-trace set
    /// or a missing record names them, each once. Their answers fill the
    /// bucket's slot in `resolved`, which every later bounce reads. The
    /// bucket's chunk for this build is written when a ray traced, else the
    /// baseline's is carried. Returns this build's records and which
    /// members traced.
    pub(crate) fn resolve_patch_bucket(
        &self,
        ctx: &RaytracingCtx<'_>,
        patches: &PatchSet,
        item: usize,
        state: ChunkState,
        resolved: &ResolvedPatchRays,
    ) -> BucketRecords {
        let bucket: &Bucket = &self.patch_plan[item];
        let per = self.patch_rays.per_patch();
        #[cfg(test)]
        let _held = crate::live_bytes::hold(
            "ray-record chunks",
            item_bytes(bucket.members.len(), PATCH_KEY_BYTES, per),
        );
        let mut built = ItemRecords::<PATCH_KEY_BYTES>::new(bucket.members.len(), per);
        let mut answers = ItemAnswers::with_capacity(bucket.members.len() * per);
        let mut fresh = Vec::with_capacity(bucket.members.len());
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
            let mut in_set = false;
            let mut member_traced = false;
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
                        member_traced = true;
                        #[cfg(test)]
                        traced.push((SampleKind::Patch, index, ray as u32, reason));
                        (hit, RayRecord::of_hit(self.geometry, hit.as_ref()))
                    }
                };
                answers.push(ResolvedRay::of(hit.as_ref()));
                built.records.push(record.0);
            }
            built.keys.push(bytes);
            fresh.push(member_traced);
            counts.samples += 1;
            counts.rays += per as u64;
            counts.retraced_samples += u64::from(in_set);
        }
        drop(state);
        resolved.fill(item, answers);
        let chunk = self.settle(
            false,
            bucket.coord,
            traced_any.then(|| built.to_chunk(self)),
        );
        let _ = self.patch_refs[item].set(chunk);
        let mut tally = self.lock();
        tally.patch.merge(&counts);
        #[cfg(test)]
        tally.traced.extend(traced);
        BucketRecords {
            records: built.records,
            fresh,
        }
    }

    /// Patch bucket `item` served whole by the ray-chunk memo from records
    /// kept as read: no ray resolves, and the baseline's chunk is carried as
    /// this build's, before any later bounce reads it or the manifest is
    /// written, so a later miss re-evaluates from it and traces nothing.
    /// Its slot in the resolved form stays empty.
    pub(crate) fn serve_patch_bucket(&self, item: usize) {
        let bucket: &Bucket = &self.patch_plan[item];
        let rays = (bucket.members.len() * self.patch_rays.per_patch()) as u64;
        let chunk = self.settle(false, bucket.coord, None);
        let _ = self.patch_refs[item].set(chunk);
        let mut tally = self.lock();
        tally.patch.samples += bucket.members.len() as u64;
        tally.patch.rays += rays;
        tally.patch.served += rays;
    }

    /// A later bounce past the first over patch bucket `item`: every
    /// patch's answers, members in plan order, read from the bucket's slot
    /// in `resolved`, with no record read and no ray resolved again, and
    /// per member whether a ray of it traced here. A slot the first bounce
    /// left empty is resolved here, once, from the chunk the first bounce
    /// filed for this build; a ray whose chunk does not read back at this
    /// build's key width and ray count, or whose record no current triangle
    /// accepts, traces.
    pub(crate) fn later_patch_answers<'r>(
        &self,
        ctx: &RaytracingCtx<'_>,
        patches: &PatchSet,
        item: usize,
        resolved: &'r ResolvedPatchRays,
    ) -> (&'r [ResolvedRay], Vec<bool>) {
        match resolved.item(item) {
            Some(answers) => (answers, Vec::new()),
            None => {
                let (answers, fresh) = self.resolve_from_chunk(ctx, patches, item);
                (resolved.fill(item, answers), fresh)
            }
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
        let mut later_reevaluated = 0u64;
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
                let hit = match kept {
                    Some(hit) => {
                        later_reevaluated += 1;
                        hit
                    }
                    None => {
                        later_traced += 1;
                        traced = true;
                        bounce_hit(ctx, origin, dir)
                    }
                };
                answers.push(ResolvedRay::of(hit.as_ref()));
            }
            fresh.push(traced);
        }
        let mut tally = self.lock();
        tally.patch.later_traced += later_traced;
        tally.patch.later_reevaluated += later_reevaluated;
        drop(tally);
        (answers, fresh)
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
