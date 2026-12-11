// The SH ray-record manifest's stage id, identity and key, and the past-ceiling manifest.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::super::manifest_body::ManifestBody;
use super::super::record::{geometry_digest, ray_constants_digest};
use crate::cache::{CacheKey, EntryIdentity, RayRecordManifest, StageCache};
use crate::geometry::GeometryResult;
use crate::reach_geometry::{TriangleBox, triangle_boxes};
use crate::sh_bake::ProbeGridLayout;

/// Build-cache stage id of the SH ray-record manifest.
pub(crate) const SH_RAY_RECORDS_STAGE_ID: &str = "sh_ray_records";
/// Epoch of the manifest, its body and its chunks' layout; bump when any
/// changes, or when what a record answers for does.
/// 1: per-bucket chunks under a manifest naming its triangles, probes and
/// buckets.
/// 2: the identity and key fold the ray-constant digest.
/// 3: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub(crate) const SH_RAY_RECORDS_STAGE_VERSION: u32 = 3;

/// The identity every manifest of this map files under: its nearest
/// baseline is the build before it, recorded under the same fixed rays
/// ([`ray_constants_digest`]). A manifest from other rays files elsewhere
/// and is never found, so a direction-table change re-traces cold.
pub(crate) fn manifest_identity(cache: &StageCache, tracer_epoch: u32) -> EntryIdentity {
    let mut stable = cache.map_identity().to_vec();
    stable.push(0);
    stable.extend_from_slice(&ray_constants_digest());
    EntryIdentity::new(
        SH_RAY_RECORDS_STAGE_ID,
        SH_RAY_RECORDS_STAGE_VERSION,
        tracer_epoch,
        &stable,
    )
}

/// The cache key of the manifest whose key input is `input`.
pub(crate) fn manifest_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(SH_RAY_RECORDS_STAGE_ID, SH_RAY_RECORDS_STAGE_VERSION, input)
}

/// What a manifest's records answer for: the triangle set's digest, the
/// probe grid (spacing, lattice box, every probe's validity), whether the
/// later bounces traced, the fixed rays and every constant that places one
/// ([`ray_constants_digest`], the bucket shape among them) and the tracer
/// epoch.
pub(super) fn manifest_input(
    geometry: &[u8; 32],
    layout: &ProbeGridLayout,
    probe_spacing: f32,
    patch_records: bool,
    tracer_epoch: u32,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh ray records\0");
    hasher.update(geometry);
    hasher.update(&probe_spacing.to_bits().to_le_bytes());
    for c in layout.lattice_min {
        hasher.update(&c.to_le_bytes());
    }
    for d in layout.dims {
        hasher.update(&d.to_le_bytes());
    }
    hasher.update(&(layout.validity.len() as u64).to_le_bytes());
    hasher.update(&layout.validity);
    hasher.update(&[u8::from(patch_records)]);
    hasher.update(&ray_constants_digest());
    hasher.update(&tracer_epoch.to_le_bytes());
    *hasher.finalize().as_bytes()
}

/// The key input of the manifest a build past its ceiling writes: it holds
/// no chunk, so it never stands for a full manifest's content.
fn past_ceiling_input(
    geometry: &[u8; 32],
    layout: &ProbeGridLayout,
    probe_spacing: f32,
) -> [u8; 32] {
    let full = manifest_input(
        geometry,
        layout,
        probe_spacing,
        false,
        crate::ray_traversal::TRACER_EPOCH,
    );
    let mut hasher = blake3::Hasher::new();
    hasher.update(&full);
    hasher.update(b"past the ray-record ceiling");
    *hasher.finalize().as_bytes()
}

/// The digest of `geometry`'s triangle set, and its triangles.
pub(super) fn current_geometry(geometry: &GeometryResult) -> (Vec<TriangleBox>, [u8; 32]) {
    let triangles = triangle_boxes(geometry);
    let ids: Vec<_> = triangles.iter().map(|t| t.id).collect();
    #[cfg(test)]
    let _ids = crate::live_bytes::hold_vec("ray-record session", &ids);
    let digest = geometry_digest(&ids);
    (triangles, digest)
}

/// Write the manifest of a build priced past its ceiling: no chunk, so the
/// first build back under the ceiling finds a baseline with no record and
/// traces whole, as the pin RW-11 expects. Returns its key input, which the
/// gathered volume lists.
pub(crate) fn write_past_ceiling_manifest(
    cache: &StageCache,
    geometry: &GeometryResult,
    layout: &ProbeGridLayout,
    probe_spacing: f32,
) -> [u8; 32] {
    let (_, digest) = current_geometry(geometry);
    let input = past_ceiling_input(&digest, layout, probe_spacing);
    let identity = manifest_identity(cache, crate::ray_traversal::TRACER_EPOCH);
    cache.put_manifest(
        &manifest_key(&input),
        &identity,
        &RayRecordManifest {
            chunks: Vec::new(),
            body: ManifestBody::past_ceiling().encode(),
        },
    );
    input
}
