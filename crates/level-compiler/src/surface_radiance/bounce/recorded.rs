// Recorded later bounces: each patch bucket's hits taken from its ray records.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(debug_assertions)]
use glam::Vec3;
use rayon::prelude::*;

use super::super::patches::PatchSet;
#[cfg(debug_assertions)]
use super::super::ray_record::PatchRays;
use super::super::ray_record::{RecordSession, ResolvedPatchRays, ResolvedRay};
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
/// the resolved form the first bounce fills and the rest read, and which
/// bounce this is.
pub(super) struct RecordedPass<'r, 's> {
    pub(super) records: &'r RecordSession<'s>,
    pub(super) marks: &'r FreshMarks,
    pub(super) resolved: &'r ResolvedPatchRays,
    pub(super) bounce: u32,
}

/// [`gather_bounce`] with every hit from the ray records: one work item per
/// patch bucket, each taking a governor permit and advancing progress by
/// one unit per patch. Later bounce `bounce` 0 re-evaluates or traces each
/// ray once, leaves the bucket's chunk and fills its slot of the resolved
/// form; each later one reads that slot. Each patch gathers exactly as the
/// cold bake gathers it, over the same hits. A patch is fresh when this
/// build traced one of its rays, in this bounce or the first.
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
        resolved,
        bounce,
    } = *pass;
    debug_assert_eq!(out.len(), patches.len());
    let directions = cosine_directions(BOUNCE_RAYS_PER_PATCH);
    #[cfg(test)]
    let _directions = crate::live_bytes::hold_vec("later-bounce buffers", &directions);
    #[cfg(test)]
    let _gathered = crate::live_bytes::hold(
        "later-bounce buffers",
        recorded_bounce_bytes(patches.len() as u64).unwrap_or(0),
    );
    #[cfg(debug_assertions)]
    let traced_rays = PatchRays::new();
    let gathered: Vec<Vec<(u32, [f32; 3])>> = (0..records.patch_items())
        .into_par_iter()
        .map(|item| {
            let _permit = control.governor().enter();
            let mut values = Vec::new();
            let mut each = |index: u32, answers: &[ResolvedRay], traced: UnitKind| {
                let patch = &patches.patches()[index as usize];
                // The answer is the ray's it was traced or re-evaluated
                // along; the gather weights it by the same direction, to
                // the bit, and rebuilds its point from it.
                #[cfg(debug_assertions)]
                let traced_dirs: Vec<Vec3> = traced_rays.of(patch).map(|(_, dir)| dir).collect();
                let value = gather_patch(ctx, patches, source, &directions, patch, |ray, dir| {
                    #[cfg(debug_assertions)]
                    debug_assert_eq!(
                        dir.to_array().map(f32::to_bits),
                        traced_dirs[ray].to_array().map(f32::to_bits),
                        "ray {ray} of patch {index} accumulates a direction it was not traced along"
                    );
                    answers[ray].surface(patch.centroid, dir)
                });
                values.push((index, value.to_array()));
                let kind = match (traced, bounce) {
                    (UnitKind::Fresh, 0) => {
                        marks.mark(index);
                        UnitKind::Fresh
                    }
                    (UnitKind::Fresh, _) => UnitKind::Fresh,
                    (UnitKind::Cached, _) => marks.kind(index),
                };
                control.advance(kind, 1);
            };
            if bounce == 0 {
                records.first_patch_pass(ctx, patches, item, resolved, &mut each);
            } else {
                records.later_patch_pass(ctx, patches, item, resolved, &mut each);
            }
            values
        })
        .collect();
    for (index, value) in gathered.into_iter().flatten() {
        out[index as usize] = value;
    }
}
