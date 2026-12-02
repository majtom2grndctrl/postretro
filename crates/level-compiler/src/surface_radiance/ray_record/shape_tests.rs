// Which rays a record answers for: the ray-constant digest the manifest folds, its stage
// version, and baseline chunks of another key width or ray count read as lost.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::Vec3;

use super::super::bounce::{BOUNCE_RAYS_PER_PATCH, cosine_directions, patch_frame};
use super::super::ray_record_test_fixtures::{lights, newest_manifest, room, warm_equals_cold};
use super::record::{PATCH_KEY_BYTES, PatchRays, ProbeRays, digest_rays, ray_constants_digest};
use super::retrace::RetraceReason;
use super::session::{SH_RAY_RECORDS_STAGE_VERSION, manifest_identity, manifest_key};
use crate::cache::{ChunkRef, RayRecordChunk, RayRecordManifest, StageCache};
use crate::ray_traversal::TRACER_EPOCH;
use crate::sh_bake::probe_gather_directions;

/// `directions` with one component of `directions[at]` one f32 step up.
fn nudged(mut directions: Vec<Vec3>, at: usize) -> Vec<Vec3> {
    directions[at].x = f32::from_bits(directions[at].x.to_bits() + 1);
    directions
}

/// The digest moves with every table a record's ray reads: a direction one
/// f32 step off in either set, either ray count, or the patch frame. The
/// production digest is the one over the sets the records enumerate, so a
/// table change can never keep a baseline recorded under the old rays.
#[test]
fn the_ray_constant_digest_moves_with_every_direction_table_and_the_patch_frame() {
    let patch = cosine_directions(BOUNCE_RAYS_PER_PATCH);
    let probe = probe_gather_directions();
    let digest = |patch: &[Vec3], probe: &[Vec3], frame: &dyn Fn(Vec3, u64) -> [Vec3; 3]| {
        digest_rays(
            &PatchRays::with_directions(patch.to_vec()),
            &ProbeRays::with_directions(probe.to_vec()),
            frame,
        )
    };
    let current = digest(&patch, &probe, &patch_frame);
    assert_eq!(
        current,
        ray_constants_digest(),
        "the digest folds the sets the records enumerate"
    );
    let last = patch.len() - 1;
    let turned = |normal: Vec3, seed: u64| {
        let [tangent, bitangent, normal] = patch_frame(normal, seed);
        [bitangent, -tangent, normal]
    };
    for (what, moved) in [
        (
            "a probe direction",
            digest(&patch, &nudged(probe.clone(), 7), &patch_frame),
        ),
        (
            "a later-bounce direction",
            digest(&nudged(patch.clone(), last), &probe, &patch_frame),
        ),
        (
            "the probe ray count",
            digest(&patch, &probe[1..], &patch_frame),
        ),
        (
            "the later-bounce ray count",
            digest(&patch[..last], &probe, &patch_frame),
        ),
        ("the patch frame", digest(&patch, &probe, &turned)),
    ] {
        assert_ne!(moved, current, "{what} changed and the digest did not");
    }
}

/// The manifest's stage version, pinned: from 2 the identity and key fold
/// the ray-constant digest. A change here must be deliberate, made with a
/// change to the manifest, its body, its chunks or what a record answers
/// for.
#[test]
fn the_sh_ray_record_stage_version_is_pinned() {
    assert_eq!(SH_RAY_RECORDS_STAGE_VERSION, 2);
}

/// A baseline whose chunks hold another ray count (patch chunks one ray
/// short) or key width (probe chunks a byte wider) serves no record: each
/// such chunk reads as lost, its rays trace, and the build equals cold
/// rather than indexing past a sample's records.
#[test]
fn a_baseline_chunk_of_another_ray_count_or_key_width_is_lost_and_traces() {
    let lights = lights();
    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(
        &room(1.0, &[], &[]),
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "base",
    );
    let cache = StageCache::new(dir.path()).unwrap();
    let baseline = newest_manifest(&cache);
    let misshapen: Vec<ChunkRef> = baseline
        .chunks
        .iter()
        .map(|reference| {
            let chunk = cache.read_chunk(reference).served().expect("chunk serves");
            let rays = chunk.rays_per_sample() as usize;
            let patch = chunk.key_width() as usize == PATCH_KEY_BYTES;
            let mut out = if patch {
                RayRecordChunk::new(chunk.baseline_geometry, chunk.key_width(), rays as u32 - 1)
            } else {
                RayRecordChunk::new(chunk.baseline_geometry, chunk.key_width() + 1, rays as u32)
            };
            for (key, records) in chunk.samples() {
                if patch {
                    out.push_sample(key, &records[..rays - 1]);
                } else {
                    let mut wide = key.to_vec();
                    wide.push(0);
                    out.push_sample(&wide, records);
                }
            }
            cache.write_chunk(&out).expect("chunk written")
        })
        .collect();
    cache.put_manifest(
        &manifest_key(&[0x5a; 32]),
        &manifest_identity(&cache, TRACER_EPOCH),
        &RayRecordManifest {
            chunks: misshapen,
            body: baseline.body,
        },
    );

    let records = warm_equals_cold(
        &room(1.3, &[], &[]),
        &lights,
        &StageCache::new(dir.path()).unwrap(),
        "misshapen baseline",
    );
    assert!(
        records.patch.traced_for(RetraceReason::ChunkLost) > 0,
        "{:?}",
        records.patch
    );
    assert!(
        records.probe.traced_for(RetraceReason::ChunkLost) > 0,
        "{:?}",
        records.probe
    );
    assert_eq!(
        records.patch.reevaluated + records.probe.reevaluated,
        0,
        "no record of another shape serves"
    );
}
