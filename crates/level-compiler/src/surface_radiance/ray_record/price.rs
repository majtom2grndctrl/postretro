// The SH base gate's price of the ray records: the session beside the later bounces and the gather.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Compiler pipeline (working-set gate)
//
// Priced from counts the gate holds before any ray: triangles, faces,
// patches and their buckets, probes and their bricks, and the workers. A
// baseline is read only up to twice this build's counts, so its decode is
// priced there; one chunk read and one built per worker.

use std::sync::OnceLock;

use super::buckets::{Bucket, PROBE_BRICK, plan_bytes};
use super::manifest_body::ManifestBody;
use super::record::{PATCH_KEY_BYTES, PROBE_KEY_BYTES};
use super::resolve::resolver_bytes;
use super::session::changed_bytes;
use crate::cache::{ChunkRef, RayRecordChunk, RayRecordManifest};
use crate::geometry::StableTriangleId;
use crate::reach_geometry::TriangleBox;
use crate::sh_bake::Hit;

/// The counts the ray-record price reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RecordCounts {
    pub(crate) triangles: u64,
    pub(crate) faces: u64,
    pub(crate) patches: u64,
    pub(crate) patch_buckets: u64,
    /// Patches in the largest bucket: one chunk's samples.
    pub(crate) largest_patch_bucket: u64,
    pub(crate) probes: u64,
    /// A bound on the probe bricks the grid spans.
    pub(crate) probe_bricks: u64,
    /// Workers that may each hold one item.
    pub(crate) workers: u64,
}

impl RecordCounts {
    /// The probe bricks a grid of `dims` spans at most: a brick boundary may
    /// cut each axis once more than its length divides.
    pub(crate) fn bricks_spanning(dims: [u32; 3]) -> u64 {
        dims.iter()
            .map(|&d| u64::from(d) / PROBE_BRICK as u64 + 2)
            .product()
    }
}

/// Host bytes the build's ray-record session holds at most, beside the
/// later bounces and the gather, or `None` on overflow:
/// - this build's triangles, their ids while digested, and the resolver;
/// - the baseline manifest, its body raw and decoded, at twice this build's
///   counts plus 64 of each, and the change against it;
/// - both bucket plans and the chunk each bucket leaves;
/// - one item per worker, up to the phase's items: a chunk read, the
///   records built and the chunk written, and one sample's hits;
/// - the manifest this build writes, its body raw and stored.
pub(crate) fn session_bytes(counts: RecordCounts) -> Option<u64> {
    let RecordCounts {
        triangles,
        faces,
        patches,
        patch_buckets,
        largest_patch_bucket,
        probes,
        probe_bricks,
        workers,
    } = counts;
    let twice = |n: u64| n.checked_mul(2)?.checked_add(64);
    let triangle_box = size_of::<TriangleBox>() as u64;
    let buckets = patch_buckets.checked_add(probe_bricks)?;

    let current = triangles.checked_mul(triangle_box)?;
    let ids = triangles.checked_mul(size_of::<StableTriangleId>() as u64)?;
    let resolver = resolver_bytes(triangles)?;

    let baseline_raw = ManifestBody::raw_bytes(
        twice(faces)?,
        twice(triangles)?,
        twice(probes)?,
        twice(buckets)?,
    )?;
    let baseline_manifest = RayRecordManifest::payload_bytes(twice(buckets)?, baseline_raw)?;
    let baseline_decoded = twice(triangles)?
        .checked_mul(triangle_box)?
        .checked_add(twice(faces)?.checked_mul(size_of::<u128>() as u64)?)?
        .checked_add(twice(probes)?.checked_mul(12)?)?
        .checked_add(twice(buckets)?.checked_mul(size_of::<([i32; 3], ChunkRef)>() as u64)?)?;
    // The id sets the diff builds over both geometries, and the changed
    // boxes with their tree, at worst every triangle of both.
    let both = twice(triangles)?.checked_add(triangles)?;
    let changed = both
        .checked_mul(2 * (size_of::<StableTriangleId>() as u64 + 8))?
        .checked_add(changed_bytes(both))?;

    let plans = plan_bytes(patches, patch_buckets)?
        .checked_add(plan_bytes(probes, probe_bricks)?)?
        .checked_add(buckets.checked_mul(size_of::<OnceLock<Option<ChunkRef>>>() as u64)?)?
        .checked_add(buckets.checked_mul(size_of::<Bucket>() as u64)?)?;

    let patch_item = 2 * RayRecordChunk::resident_bytes_bound(
        largest_patch_bucket,
        PATCH_KEY_BYTES as u32,
        super::super::bounce::BOUNCE_RAYS_PER_PATCH,
    );
    let probe_item = 2 * RayRecordChunk::resident_bytes_bound(
        (PROBE_BRICK * PROBE_BRICK * PROBE_BRICK) as u64,
        PROBE_KEY_BYTES as u32,
        crate::sh_bake::RAYS_PER_PROBE,
    );
    // The later bounces run patch items and the gather probe items, never
    // both at once; each phase holds at most one item per worker, and no
    // more items than it has.
    let hit = size_of::<Option<Hit>>() as u64;
    let patch_hits = u64::from(super::super::bounce::BOUNCE_RAYS_PER_PATCH) * hit;
    let probe_hits = u64::from(crate::sh_bake::RAYS_PER_PROBE) * hit;
    let items = workers
        .min(patch_buckets)
        .checked_mul(patch_item.checked_add(patch_hits)?)?
        .max(
            workers
                .min(probe_bricks)
                .checked_mul(probe_item.checked_add(probe_hits)?)?,
        );

    let written_raw = ManifestBody::raw_bytes(faces, triangles, probes, buckets)?;
    let written = written_raw.checked_mul(2)?.checked_add(baseline_manifest)?;

    [
        current,
        ids,
        resolver,
        baseline_manifest,
        baseline_raw,
        baseline_decoded,
        changed,
        plans,
        items,
        written,
    ]
    .into_iter()
    .try_fold(0u64, |total, term| total.checked_add(term))
}
