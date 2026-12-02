// Later bounces: patch-to-patch gather over every static face, weighted by `_bounce_fill`.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicU64, Ordering};

use glam::Vec3;
use rayon::prelude::*;

use super::patches::{Patch, PatchSet, Side};
#[cfg(debug_assertions)]
use super::ray_record::PatchRays;
use super::ray_record::RecordSession;
use super::sum::PatchRadiance;
use crate::bake_control::BakeControl;
use crate::reporter::UnitKind;
use crate::sh_bake::{Hit, RaytracingCtx, bounce_hit, reflected_radiance};

/// Bounces gathered after bounce one: four. At grey albedo a fifth adds
/// about 1.6% of bounce one.
/// Folded into the id-34 volume key, so changing it re-keys the volume; a
/// change to `cosine_directions` or `patch_frame` needs a
/// `SH_BASE_VOLUME_STAGE_VERSION` bump.
pub(crate) const LATER_BOUNCE_COUNT: u32 = 4;

/// Cosine-distributed rays a patch's front side gathers per later bounce.
pub(crate) const BOUNCE_RAYS_PER_PATCH: u32 = 64;

/// The fill a map without a valid `_bounce_fill` bakes at: 1.0, full physical
/// fill, so every later bounce ships at full strength.
pub(crate) const DEFAULT_BOUNCE_FILL: f32 = 1.0;

/// Patches one governed work item gathers. Chunks split the patch set in a
/// fixed way, so no bounce depends on which worker ran which chunk.
const PATCHES_PER_CHUNK: usize = 256;

/// Whether `fill` is a `_bounce_fill` the bake takes: finite, in [0, 1].
pub(crate) fn is_valid_bounce_fill(fill: f32) -> bool {
    fill.is_finite() && (0.0..=1.0).contains(&fill)
}

/// Progress units the later bounces advance at `fill`: one per patch per
/// bounce, none at fill 0. Traced or recorded, a patch is one unit, so a
/// re-traced patch counts fresh alone.
pub(crate) fn later_bounce_progress_units(patch_count: usize, fill: f32) -> usize {
    if fill == 0.0 {
        return 0;
    }
    LATER_BOUNCE_COUNT as usize * patch_count
}

/// Governed work items the unrecorded later bounces take at `fill`: a
/// permit per patch chunk per bounce, none at fill 0.
#[cfg(test)]
pub(crate) fn later_bounce_work_items(patch_count: usize, fill: f32) -> usize {
    if fill == 0.0 {
        return 0;
    }
    LATER_BOUNCE_COUNT as usize * patch_count.div_ceil(PATCHES_PER_CHUNK)
}

/// Host bytes the recorded later bounces hold beside [`later_bounce_buffer_bytes`]:
/// each patch's gathered value collected by bucket before it lands in
/// patch order, and its [`FreshMarks`] bit.
pub(crate) fn recorded_bounce_bytes(patch_count: u64) -> Option<u64> {
    patch_count
        .checked_mul(size_of::<(u32, [f32; 3])>() as u64)?
        .checked_add(FreshMarks::bytes(patch_count))
}

/// One bit per patch: whether the first recorded later bounce traced a ray
/// of it. A later bounce re-evaluates every patch from this build's chunk,
/// so the bit carries the first bounce's verdict to its progress unit: a
/// record this build traced is fresh work, a baseline's is not.
struct FreshMarks(Vec<AtomicU64>);

impl FreshMarks {
    fn new(patch_count: usize) -> Self {
        Self(
            (0..patch_count.div_ceil(64))
                .map(|_| AtomicU64::new(0))
                .collect(),
        )
    }

    fn bytes(patch_count: u64) -> u64 {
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

/// Host bytes the later bounces hold beside the summed bounce one, or
/// `None` on overflow: the previous bounce, the next and the running sum of
/// later bounces, one front side per patch each, and the shared direction
/// set. Fill 0 allocates none of them.
pub(crate) fn later_bounce_buffer_bytes(patch_count: u64, fill: f32) -> Option<u64> {
    if fill == 0.0 {
        return Some(0);
    }
    patch_count
        .checked_mul(3 * size_of::<[f32; 3]>() as u64)?
        .checked_add(u64::from(BOUNCE_RAYS_PER_PATCH) * size_of::<Vec3>() as u64)
}

/// The radiance a later-bounce gather ray reads where it hits.
#[derive(Clone, Copy)]
pub(super) enum BounceSource<'a> {
    /// Bounce one, both sides of every patch.
    First(&'a PatchRadiance),
    /// A later bounce: front sides only. Back sides keep bounce one alone,
    /// so a hit on a back side reads black here.
    Later(&'a [[f32; 3]]),
}

impl BounceSource<'_> {
    fn read(&self, patch: u32, side: Side) -> Vec3 {
        match (self, side) {
            (Self::First(radiance), _) => radiance.get(patch, side),
            (Self::Later(front), Side::Front) => Vec3::from(front[patch as usize]),
            (Self::Later(_), Side::Back) => Vec3::ZERO,
        }
    }

    fn is_zero(&self) -> bool {
        match self {
            Self::First(radiance) => radiance.is_zero(),
            Self::Later(front) => front.iter().flatten().all(|&v| v == 0.0),
        }
    }
}

/// Add `fill` × the later bounces to `radiance`'s front sides, where
/// `radiance` holds bounce one. Bounce k + 1 reads only bounce k, through
/// the probe gather's bilinear patch lookup; their sum, scaled by `fill`
/// once at the end, joins bounce one. Back sides keep bounce one only: they
/// face away from the room a face bounds, so no later bounce gathers there.
/// At fill 0 nothing is traced or allocated, so the result is bounce one bit
/// for bit. Each bounce gathers every patch, lit or not, so a room beyond
/// every light's reach takes fill from its neighbours.
#[cfg(test)]
pub(crate) fn add_later_bounces(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    radiance: &mut PatchRadiance,
    fill: f32,
    control: &BakeControl,
) {
    add_later_bounces_keeping(ctx, patches, radiance, fill, None, None, control);
}

/// [`add_later_bounces`], also handing back each later bounce from index
/// `keep_from` on (0 is bounce two), unscaled, one front side per patch: what
/// the mover probe channel keeps of id 34 past a mover's posed bounces. The
/// sum and its fill are bit for bit [`add_later_bounces`]'s. A bounce past a
/// zero one is zero and is not kept.
///
/// With `records`, each bounce takes its patches' hits from the ray records
/// bucket by bucket ([`RecordSession`]): the first re-evaluates or traces
/// each ray and leaves the bucket's chunk, the rest re-evaluate from it. The
/// directions and the hits are the cold bake's, so the result is too.
pub(crate) fn add_later_bounces_keeping(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    radiance: &mut PatchRadiance,
    fill: f32,
    keep_from: Option<u32>,
    records: Option<&RecordSession<'_>>,
    control: &BakeControl,
) -> Vec<Vec<[f32; 3]>> {
    if fill == 0.0 {
        return Vec::new();
    }
    let (running, kept) = later_bounce_sum(ctx, patches, radiance, keep_from, records, control);
    radiance.add_front_scaled(&running, fill);
    kept
}

/// Id 34's later bounces from index `keep_from` on, gathered from bounce one
/// in `first`, unscaled: the bounces [`add_later_bounces_keeping`] keeps,
/// for a bake whose id 34 came from the cache. Empty at fill 0.
pub(crate) fn later_bounce_layers(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    first: &PatchRadiance,
    fill: f32,
    keep_from: u32,
    control: &BakeControl,
) -> Vec<Vec<[f32; 3]>> {
    if fill == 0.0 {
        return Vec::new();
    }
    later_bounce_sum(ctx, patches, first, Some(keep_from), None, control).1
}

/// The running sum of every later bounce from bounce one in `first`, and the
/// bounces from `keep_from` on.
fn later_bounce_sum(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    first: &PatchRadiance,
    keep_from: Option<u32>,
    records: Option<&RecordSession<'_>>,
    control: &BakeControl,
) -> (Vec<[f32; 3]>, Vec<Vec<[f32; 3]>>) {
    let count = patches.len();
    let marks = records.map(|_| FreshMarks::new(count));
    #[cfg(test)]
    let _marks_held = marks
        .as_ref()
        .map(|_| crate::live_bytes::hold("later-bounce buffers", FreshMarks::bytes(count as u64)));
    let mut running = vec![[0.0f32; 3]; count];
    let mut previous = vec![[0.0f32; 3]; count];
    let mut next = vec![[0.0f32; 3]; count];
    let mut kept = Vec::new();
    #[cfg(test)]
    let _held = [&running, &previous, &next]
        .map(|buffer| crate::live_bytes::hold_vec("later-bounce buffers", buffer));
    #[cfg(test)]
    let mut _kept_held = Vec::new();
    for bounce in 0..LATER_BOUNCE_COUNT {
        let source = if bounce == 0 {
            BounceSource::First(first)
        } else {
            BounceSource::Later(&previous)
        };
        if source.is_zero() {
            // Zero in, zero out: every bounce left is zero too, proven
            // without work.
            control.advance_cached(count * (LATER_BOUNCE_COUNT - bounce) as usize);
            break;
        }
        match records.zip(marks.as_ref()) {
            Some((records, marks)) => {
                let pass = RecordedPass {
                    records,
                    marks,
                    bounce,
                };
                gather_recorded_bounce(ctx, patches, source, &mut next, &pass, control);
            }
            None => gather_bounce(ctx, patches, source, &mut next, control),
        }
        for (sum, value) in running.iter_mut().zip(&next) {
            for (s, v) in sum.iter_mut().zip(value) {
                *s += v;
            }
        }
        if keep_from.is_some_and(|from| bounce >= from) {
            kept.push(next.clone());
            #[cfg(test)]
            _kept_held.push(crate::live_bytes::hold_vec(
                "mover static later bounces",
                &next,
            ));
        }
        std::mem::swap(&mut previous, &mut next);
    }
    (running, kept)
}

/// Each later bounce in order, from bounce one in `first`: what
/// [`add_later_bounces`] sums, kept apart for the convergence tests.
#[cfg(test)]
pub(super) fn later_bounces(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    first: &PatchRadiance,
    control: &BakeControl,
) -> Vec<Vec<[f32; 3]>> {
    let mut bounces: Vec<Vec<[f32; 3]>> = Vec::new();
    for _ in 0..LATER_BOUNCE_COUNT {
        let source = match bounces.last() {
            None => BounceSource::First(first),
            Some(previous) => BounceSource::Later(previous),
        };
        let mut next = vec![[0.0f32; 3]; patches.len()];
        gather_bounce(ctx, patches, source, &mut next, control);
        bounces.push(next);
    }
    bounces
}

/// One later bounce into `out` (one front side per patch): each patch's
/// outgoing radiance under the `source` radiance its fixed rays reach. Each
/// chunk takes a governor permit and advances progress by one.
fn gather_bounce(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    source: BounceSource<'_>,
    out: &mut [[f32; 3]],
    control: &BakeControl,
) {
    debug_assert_eq!(out.len(), patches.len());
    let directions = cosine_directions(BOUNCE_RAYS_PER_PATCH);
    #[cfg(test)]
    let _directions = crate::live_bytes::hold_vec("later-bounce buffers", &directions);
    out.par_chunks_mut(PATCHES_PER_CHUNK)
        .enumerate()
        .for_each(|(chunk, out)| {
            let _permit = control.governor().enter();
            let first = chunk * PATCHES_PER_CHUNK;
            for (patch, slot) in patches.patches()[first..].iter().zip(out.iter_mut()) {
                *slot = gather_patch(ctx, patches, source, &directions, patch, |_, dir| {
                    bounce_hit(ctx, patch.centroid, dir)
                })
                .to_array();
            }
            control.advance_fresh(out.len());
        });
}

/// One recorded later bounce: the session, the first bounce's fresh marks,
/// and which bounce this is.
struct RecordedPass<'r, 's> {
    records: &'r RecordSession<'s>,
    marks: &'r FreshMarks,
    bounce: u32,
}

/// [`gather_bounce`] with every hit from the ray records: one work item per
/// patch bucket, each taking a governor permit and advancing progress by
/// one unit per patch. Later bounce `bounce` 0 re-evaluates or traces each
/// ray and leaves the bucket's chunk; each later one re-evaluates from that
/// chunk. Each patch gathers exactly as the cold bake gathers it, over the
/// same hits. A patch is fresh when this build traced one of its rays, in
/// this bounce or the first.
fn gather_recorded_bounce(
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
            let mut each = |index: u32, hits: &[Option<Hit>], traced: UnitKind| {
                let patch = &patches.patches()[index as usize];
                // The record's hit answers the ray it was traced or
                // re-evaluated along; the gather weights it by the same
                // direction, to the bit.
                #[cfg(debug_assertions)]
                let traced_dirs: Vec<Vec3> = traced_rays.of(patch).map(|(_, dir)| dir).collect();
                let value = gather_patch(ctx, patches, source, &directions, patch, |ray, _dir| {
                    #[cfg(debug_assertions)]
                    debug_assert_eq!(
                        _dir.to_array().map(f32::to_bits),
                        traced_dirs[ray].to_array().map(f32::to_bits),
                        "ray {ray} of patch {index} accumulates a direction it was not traced along"
                    );
                    hits[ray]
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
                records.first_patch_pass(ctx, patches, item, &mut each);
            } else {
                records.later_patch_pass(ctx, patches, item, &mut each);
            }
            values
        })
        .collect();
    for (index, value) in gathered.into_iter().flatten() {
        out[index as usize] = value;
    }
}

/// A patch's front-side outgoing radiance under `source`: with
/// cosine-distributed rays the irradiance is π/N × Σ L, and the patch
/// reflects its albedo over π of it, as bounce one does
/// ([`reflected_radiance`]). A ray that misses reads black, and a hit reads
/// the side it arrives at, through the probe gather's bilinear lookup.
///
/// `hit_of(ray, dir)` answers ray `ray` along `dir`: a fresh trace, or the
/// hit its ray record re-evaluates to. The direction never depends on it.
fn gather_patch(
    ctx: &RaytracingCtx<'_>,
    patches: &PatchSet,
    source: BounceSource<'_>,
    directions: &[Vec3],
    patch: &Patch,
    mut hit_of: impl FnMut(usize, Vec3) -> Option<Hit>,
) -> Vec3 {
    let [tangent, bitangent, normal] = patch_frame(patch.normal, patch.seed_id());
    let mut incoming = Vec3::ZERO;
    for (ray, local) in directions.iter().enumerate() {
        let dir = patch_ray_direction([tangent, bitangent, normal], *local);
        #[cfg(test)]
        crate::bake_counters::record_direction(
            crate::bake_counters::Gather::Patch,
            patch.seed_id(),
            ray as u32,
            dir,
        );
        let Some(hit) = hit_of(ray, dir) else {
            continue;
        };
        if let Some((blend, side)) = patches.lookup_bilinear(hit.triangle, hit.point, dir) {
            for &(hit_patch, weight) in blend.entries() {
                incoming += source.read(hit_patch, side) * weight;
            }
        }
    }
    reflected_radiance(
        ctx.bounce_materials,
        patch.texture_index,
        incoming * (PI / directions.len() as f32),
    )
}

/// A later-bounce ray's world direction: `local`, one of the fixed
/// [`cosine_directions`], turned into the patch's [`patch_frame`]. The cold
/// gather and the ray records enumerate a patch's rays through this alone.
#[inline]
pub(crate) fn patch_ray_direction([tangent, bitangent, normal]: [Vec3; 3], local: Vec3) -> Vec3 {
    tangent * local.x + bitangent * local.y + normal * local.z
}

/// The fixed gather set in a +Z-up frame: a golden-angle spiral of equal
/// area cells on the unit disk, lifted onto the hemisphere (Malley), so the
/// directions are cosine-distributed. No RNG and no input but the count.
pub(crate) fn cosine_directions(count: u32) -> Vec<Vec3> {
    let golden = PI * (3.0 - 5.0f32.sqrt());
    (0..count)
        .map(|i| {
            let r2 = (i as f32 + 0.5) / count as f32;
            let r = r2.sqrt();
            let (sin, cos) = (golden * i as f32).sin_cos();
            Vec3::new(r * cos, r * sin, (1.0 - r2).max(0.0).sqrt())
        })
        .collect()
}

/// The patch's gather frame: its front normal as +Z, and the tangent pair
/// turned about it by an angle from the patch's geometric seed id alone, so
/// neighbouring patches do not share ray directions. No radiance enters it.
pub(crate) fn patch_frame(normal: Vec3, seed_id: u64) -> [Vec3; 3] {
    let (tangent, bitangent) = normal.any_orthonormal_pair();
    let angle = (seed_id >> 40) as f32 * (TAU / (1u32 << 24) as f32);
    let (sin, cos) = angle.sin_cos();
    [
        tangent * cos + bitangent * sin,
        bitangent * cos - tangent * sin,
        normal,
    ]
}
