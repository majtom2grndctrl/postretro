// Recorded later bounces: each patch bucket's hits taken from its ray records, its values from the ray-chunk memo when its key holds.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[cfg(debug_assertions)]
use glam::Vec3;
use rayon::prelude::*;

use super::super::patches::PatchSet;
#[cfg(debug_assertions)]
use super::super::ray_record::PatchRays;
use super::super::ray_record::{
    BucketKey, BucketKeys, BucketRecords, ChunkPass, FaceSources, RecordSession, ResolvedPatchRays,
    ResolvedRay, decode_patch, encode_patch,
};
use super::{BOUNCE_RAYS_PER_PATCH, BounceSource, cosine_directions, gather_patch};
use crate::bake_control::BakeControl;
use crate::reporter::UnitKind;
use crate::sh_bake::RaytracingCtx;

/// Host bytes the recorded later bounces hold beside [`later_bounce_buffer_bytes`]:
/// each patch's gathered value collected by bucket before it lands in
/// patch order, and its [`FreshMarks`] bit.
pub(crate) fn recorded_bounce_bytes(patch_count: u64) -> Option<u64> {
    patch_count
        .checked_mul(size_of::<(u32, [f32; 3])>() as u64)?
        .checked_add(FreshMarks::bytes(patch_count))
}

/// One bit per patch: whether the first recorded later bounce traced a ray
/// of it. A later bounce reads every patch's answers from the resolved
/// form, so the bit carries the first bounce's verdict to its progress
/// unit: a record this build traced is fresh work, a baseline's is not.
pub(super) struct FreshMarks(Vec<AtomicU64>);

impl FreshMarks {
    pub(super) fn new(patch_count: usize) -> Self {
        Self(
            (0..patch_count.div_ceil(64))
                .map(|_| AtomicU64::new(0))
                .collect(),
        )
    }

    pub(super) fn bytes(patch_count: u64) -> u64 {
        patch_count.div_ceil(64) * size_of::<AtomicU64>() as u64
    }

    fn mark(&self, patch: u32) {
        self.0[patch as usize / 64].fetch_or(1 << (patch % 64), Ordering::Relaxed);
    }

    fn kind(&self, patch: u32) -> UnitKind {
        if self.0[patch as usize / 64].load(Ordering::Relaxed) & (1 << (patch % 64)) != 0 {
            UnitKind::Fresh
        } else {
            UnitKind::Cached
        }
    }
}

/// One recorded later bounce: the session, the first bounce's fresh marks,
/// the resolved form and the buckets' memo keys the first bounce fills and
/// the rest read, and which bounce this is.
pub(super) struct RecordedPass<'r, 's> {
    pub(super) records: &'r RecordSession<'s>,
    pub(super) marks: &'r FreshMarks,
    pub(super) resolved: &'r ResolvedPatchRays,
    pub(super) keys: &'r BucketKeys,
    pub(super) bounce: u32,
}

/// [`gather_bounce`] with every hit from the ray records: one work item per
/// patch bucket, each taking a governor permit and advancing progress by
/// one unit per patch. Each bucket's values come from the ray-chunk memo
/// when its entry for this bounce holds, else each patch gathers exactly as
/// the cold bake gathers it, over the same hits, and the values are filed.
///
/// Later bounce 0 settles each bucket's records: kept as read where no
/// triangle changed and every patch has records, else resolved or traced
/// once into the bucket's slot of the resolved form. A memo hit on kept
/// records resolves nothing and carries the bucket's chunk; its slot stays
/// empty, and a later bounce that misses resolves it from that chunk. A
/// patch is fresh when this build traced one of its rays, in this bounce or
/// the first.
pub(super) fn gather_recorded_bounce(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    source: BounceSource<'_>,
    out: &mut [[f32; 3]],
    pass: &RecordedPass<'_, '_>,
    control: &BakeControl,
) {
    let RecordedPass {
        records,
        marks,
        bounce,
        ..
    } = *pass;
    debug_assert_eq!(out.len(), patches.len());
    let chunk_pass = ChunkPass::LaterBounce(bounce);
    let started = Instant::now();
    let sources = FaceSources::of(
        patches,
        chunk_pass.sides(),
        |patch, side| source.read(patch, side),
        control,
    );
    records.memo.note_face_sources(started.elapsed());
    let directions = cosine_directions(BOUNCE_RAYS_PER_PATCH);
    #[cfg(test)]
    let _directions = crate::live_bytes::hold_vec("later-bounce buffers", &directions);
    #[cfg(test)]
    let _gathered = crate::live_bytes::hold(
        "later-bounce buffers",
        recorded_bounce_bytes(patches.len() as u64).unwrap_or(0),
    );
    let bucket = BucketPass {
        ctx,
        patches,
        source,
        directions: &directions,
        sources: &sources,
        pass,
        chunk_pass,
    };
    let gathered: Vec<Vec<(u32, [f32; 3])>> = (0..records.patch_items())
        .into_par_iter()
        .map(|item| {
            let _permit = control.governor().enter();
            let members = records.patch_members(item);
            let (values, fresh) = if bounce == 0 {
                bucket.first(item)
            } else {
                bucket.later(item)
            };
            members
                .iter()
                .zip(values)
                .enumerate()
                .map(|(member, (&index, value))| {
                    let traced = fresh.get(member).copied().unwrap_or(false);
                    let kind = match (traced, bounce) {
                        (true, 0) => {
                            marks.mark(index);
                            UnitKind::Fresh
                        }
                        (true, _) => UnitKind::Fresh,
                        (false, _) => marks.kind(index),
                    };
                    control.advance(kind, 1);
                    (index, value)
                })
                .collect()
        })
        .collect();
    for (index, value) in gathered.into_iter().flatten() {
        out[index as usize] = value;
    }
}

/// One recorded bounce's shared inputs, for its work items.
struct BucketPass<'p, 'r, 's> {
    ctx: &'p RaytracingCtx<'p>,
    patches: &'p PatchSet,
    source: BounceSource<'p>,
    directions: &'p [glam::Vec3],
    sources: &'p FaceSources,
    pass: &'p RecordedPass<'r, 's>,
    chunk_pass: ChunkPass,
}

/// A bucket's values in member order, and per member whether a ray of it
/// traced (empty when none did).
type BucketValues = (Vec<[f32; 3]>, Vec<bool>);

impl BucketPass<'_, '_, '_> {
    /// Later bounce 0 over bucket `item`.
    fn first(&self, item: usize) -> BucketValues {
        let RecordedPass {
            records,
            resolved,
            keys,
            ..
        } = *self.pass;
        let state = records.read_patch_chunk(item);
        // Records kept as read key the bucket before any ray resolves.
        let kept = records
            .kept_patch_records(self.patches, item, &state)
            .map(|kept| {
                let key = records.patch_key(self.ctx, self.patches, item, &kept);
                (kept, key)
            });
        let missed = match kept {
            Some((kept, key)) => match self.lookup(item, &key) {
                Ok(values) => {
                    keys.keep(item, key);
                    records.serve_patch_bucket(item);
                    return (values, Vec::new());
                }
                Err(input) => Some((kept, key, input)),
            },
            None => None,
        };
        let BucketRecords {
            records: settled,
            fresh,
        } = records.resolve_patch_bucket(self.ctx, self.patches, item, state, resolved);
        // A kept record always resolves where no triangle changed, so the
        // key it built stands; one that did not is keyed again from what
        // this build settled.
        let (key, input) = match missed {
            Some((kept, key, input)) if kept == settled => (keys.keep(item, key), input),
            _ => {
                let key = keys.keep(
                    item,
                    records.patch_key(self.ctx, self.patches, item, &settled),
                );
                match self.lookup(item, key) {
                    Ok(values) => return (values, fresh),
                    Err(input) => (key, input),
                }
            }
        };
        drop(settled);
        let answers = resolved
            .item(item)
            .expect("the first later bounce filled the bucket's slot");
        (self.evaluate(item, answers, key, &input), fresh)
    }

    /// A later bounce past the first over bucket `item`.
    fn later(&self, item: usize) -> BucketValues {
        let RecordedPass {
            records,
            resolved,
            keys,
            ..
        } = *self.pass;
        let key = keys
            .get(item)
            .expect("the first later bounce keyed every bucket");
        let input = match self.lookup(item, key) {
            Ok(values) => return (values, Vec::new()),
            Err(input) => input,
        };
        let (answers, fresh) = records.later_patch_answers(self.ctx, self.patches, item, resolved);
        (self.evaluate(item, answers, key, &input), fresh)
    }

    /// Bucket `item`'s values for this bounce from the memo, members in
    /// plan order, or on a miss the key input its values file under.
    fn lookup(&self, item: usize, key: &BucketKey) -> Result<Vec<[f32; 3]>, [u8; 32]> {
        let memo = &self.pass.records.memo;
        let input = memo.pass_key(self.chunk_pass, &key.base, self.sources);
        let stored = memo
            .get(
                self.chunk_pass,
                self.pass.records.patch_coord(item),
                &input,
                |bytes| decode_patch(bytes, key.order.len()),
            )
            .ok_or(input)?;
        let mut values = vec![[0.0f32; 3]; stored.len()];
        for (&member, value) in key.order.iter().zip(stored) {
            values[member as usize] = value;
        }
        Ok(values)
    }

    /// Gather every patch of bucket `item` over `answers`, members in plan
    /// order, each member's rays in ray order, and file the values under
    /// `input`, in the key's stored order.
    fn evaluate(
        &self,
        item: usize,
        answers: &[ResolvedRay],
        key: &BucketKey,
        input: &[u8; 32],
    ) -> Vec<[f32; 3]> {
        let records = self.pass.records;
        let per = BOUNCE_RAYS_PER_PATCH as usize;
        #[cfg(debug_assertions)]
        let traced_rays = PatchRays::new();
        let values: Vec<[f32; 3]> = records
            .patch_members(item)
            .iter()
            .enumerate()
            .map(|(member, &index)| {
                let patch = &self.patches.patches()[index as usize];
                let answers = &answers[member * per..(member + 1) * per];
                // The answer is the ray's it was traced or re-evaluated
                // along; the gather weights it by the same direction, to
                // the bit, and rebuilds its point from it.
                #[cfg(debug_assertions)]
                let traced_dirs: Vec<Vec3> = traced_rays.of(patch).map(|(_, dir)| dir).collect();
                gather_patch(
                    self.ctx,
                    self.patches,
                    self.source,
                    self.directions,
                    patch,
                    |ray, dir| {
                        #[cfg(debug_assertions)]
                        debug_assert_eq!(
                            dir.to_array().map(f32::to_bits),
                            traced_dirs[ray].to_array().map(f32::to_bits),
                            "ray {ray} of patch {index} accumulates a direction it was not traced along"
                        );
                        answers[ray].surface(patch.centroid, dir)
                    },
                )
                .to_array()
            })
            .collect();
        let stored: Vec<[f32; 3]> = key
            .order
            .iter()
            .map(|&member| values[member as usize])
            .collect();
        records.memo.put(input, &encode_patch(&stored));
        values
    }
}
