// Test infrastructure for the SH ray-record suites: the lit room fixture, the production
// SH base bake warm and cold, the independent re-trace oracle, and cache helpers.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use bvh::aabb::{Aabb, IntersectsAabb};
use glam::Vec3;
use nalgebra::Point3;
use postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES;

use super::bounce::{
    BOUNCE_RAYS_PER_PATCH, DEFAULT_BOUNCE_FILL, cosine_directions, patch_frame, patch_ray_direction,
};
use super::patches::PatchSet;
use super::ray_record::{RayRecordLocality, RetraceReason, SampleKind, manifest_identity};
use super::test_scene::{Scene, point};
use super::tests::polygon_geometry;
use super::{ShBase, bake_sh_base_with_movers, plan_sh_base, ray_record_price};
use crate::bake_control::BakeControl;
use crate::cache::{ChunkRef, RayRecordManifest, RayRecordVerdict, StageCache};
use crate::geometry::{GeometryResult, StableFaceId};
use crate::map_data::MapLight;
use crate::mover_probe_channel::MoverBounceRequest;
use crate::ray_traversal::{TRACER_EPOCH, TraceRay, box_pad, pad_box, triangle_points};
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, ShConfig, animation_table_bytes, bounce_hit, gather_hit,
    lifted_origin, probe_gather_directions, probe_grid_layout, static_light_refs,
};
use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

// ---------------------------------------------------------------------
// Fixture: a lit room with a crate, its faces named by their corners.

/// A quad facing +Y at height `y` over `[x, x + w] × [z, z + d]`.
pub(super) fn floor(x: f32, z: f32, w: f32, d: f32, y: f32) -> Vec<Vec3> {
    [[x, y, z], [x, y, z + d], [x + w, y, z + d], [x + w, y, z]]
        .into_iter()
        .map(Vec3::from)
        .collect()
}

/// Hand geometry over `polygons`, each face's stable id taken from its
/// corners, as extraction takes it from the fragment: an edit changes only
/// the edited face's id, and renumbering changes none.
pub(super) fn geometry_of(polygons: &[Vec<Vec3>]) -> GeometryResult {
    let mut geometry = polygon_geometry(polygons);
    geometry.face_ids = polygons
        .iter()
        .map(|polygon| {
            let mut hasher = blake3::Hasher::new();
            for corner in polygon {
                for c in corner.to_array() {
                    hasher.update(&c.to_le_bytes());
                }
            }
            StableFaceId {
                geometry: u128::from_le_bytes(
                    hasher.finalize().as_bytes()[..16].try_into().unwrap(),
                ),
                variant: 0,
            }
        })
        .collect();
    geometry
}

/// An 8 × 6 m floor, a 3 m wall along its far edge facing in, and a 1 m
/// crate top at `crate_y`; `prefix` faces come first, renumbering the rest,
/// and `suffix` faces last.
pub(super) fn room(crate_y: f32, prefix: &[Vec<Vec3>], suffix: &[Vec<Vec3>]) -> Scene {
    let mut polygons = prefix.to_vec();
    polygons.extend([
        floor(0.0, 0.0, 8.0, 6.0, 0.0),
        [
            [0.0, 0.0, 6.0],
            [0.0, 3.0, 6.0],
            [8.0, 3.0, 6.0],
            [8.0, 0.0, 6.0],
        ]
        .into_iter()
        .map(Vec3::from)
        .collect(),
        floor(3.0, 2.5, 1.0, 1.0, crate_y),
    ]);
    polygons.extend(suffix.iter().cloned());
    Scene::of(geometry_of(&polygons))
}

pub(super) fn lights() -> Vec<MapLight> {
    let mut light = point([3.5, 2.5, 3.0], 0.3, 9.0);
    light.color = [1.0, 0.85, 0.7];
    vec![light]
}

pub(super) fn tinted(lights: &[MapLight], green: f32) -> Vec<MapLight> {
    let mut lights = lights.to_vec();
    lights[0].color[1] = green;
    lights
}

pub(super) const SPACING: f32 = 1.0;

/// The production SH base bake of `lights` over `scene`, keeping ray
/// records unless `verdict` says the gate priced them past the ceiling.
pub(super) fn bake_with(
    scene: &Scene,
    lights: &[MapLight],
    cache: Option<&StageCache>,
    verdict: RayRecordVerdict,
) -> (ShBase, RayRecordLocality) {
    scene.with_ctx(lights, |ctx| {
        let (mut handoff, _) = plan_sh_base(
            &scene.geometry,
            &static_light_refs(ctx),
            animation_table_bytes(ctx.animated_lights, ctx.total_light_count),
            SPACING,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced");
        handoff.ray_records = verdict;
        let digests = cache.map(|_| {
            crate::digest::GeometryDigests::of(ctx.geometry, crate::digest::GeometryState::PreAtlas)
                .expect("geometry digests")
        });
        let (base, outcome) = bake_sh_base_with_movers(
            ctx,
            &ShConfig {
                probe_spacing: SPACING,
            },
            &crate::sh_bake::probe_grid_layout(
                ctx,
                &ShConfig {
                    probe_spacing: SPACING,
                },
            ),
            handoff,
            &NO_EMBEDDED_EMITTERS,
            crate::surface_radiance::ShBaseCache::of(cache, digests.as_ref()),
            &BakeControl::unrestricted(),
            MAX_PROBE_DEPTH_TILES,
            &MoverBounceRequest::default(),
        );
        (base, outcome.ray_records)
    })
}

/// A warm bake through `cache` checked against a cold bake: id 34, its
/// depth moments and id 59 equal byte for byte.
pub(super) fn warm_equals_cold(
    scene: &Scene,
    lights: &[MapLight],
    cache: &StageCache,
    case: &str,
) -> RayRecordLocality {
    warm_equals_cold_with(scene, lights, cache, RayRecordVerdict::Fits, case)
}

pub(super) fn warm_equals_cold_with(
    scene: &Scene,
    lights: &[MapLight],
    cache: &StageCache,
    verdict: RayRecordVerdict,
    case: &str,
) -> RayRecordLocality {
    let (warm, records) = bake_with(scene, lights, Some(cache), verdict);
    let (cold, _) = bake_with(scene, lights, None, RayRecordVerdict::Fits);
    assert_eq!(warm.section, cold.section, "{case}: id 34 equals cold");
    assert_eq!(
        warm.depth_tiles, cold.depth_tiles,
        "{case}: id 59 equals cold"
    );
    records
}

pub(super) fn layout(scene: &Scene, lights: &[MapLight]) -> ProbeGridLayout {
    scene.with_ctx(lights, |ctx| {
        probe_grid_layout(
            ctx,
            &ShConfig {
                probe_spacing: SPACING,
            },
        )
    })
}

pub(super) fn ray_ctx(scene: &Scene) -> RaytracingCtx<'_> {
    RaytracingCtx {
        bounce_materials: None,
        bvh: &scene.bvh,
        primitives: &scene.primitives,
        geometry: &scene.geometry,
    }
}

pub(super) type RayId = (SampleKind, u32, u32);

/// The rays a build traced for the edit's re-trace set.
pub(super) fn retraced(records: &RayRecordLocality) -> BTreeSet<RayId> {
    records
        .traced
        .iter()
        .filter(|(.., reason)| reason.in_retrace_set())
        .map(|&(kind, sample, ray, _)| (kind, sample, ray))
        .collect()
}

/// Rays traced fresh at their first pass for reasons outside the re-trace
/// set, by reason.
pub(super) fn traced_outside_the_set(records: &RayRecordLocality) -> Vec<(RetraceReason, u64)> {
    RetraceReason::ALL
        .iter()
        .filter(|reason| !reason.in_retrace_set())
        .map(|&reason| {
            (
                reason,
                records.patch.traced_for(reason) + records.probe.traced_for(reason),
            )
        })
        .filter(|&(_, count)| count > 0)
        .collect()
}

pub(super) fn traced_total(records: &RayRecordLocality) -> u64 {
    records.patch.traced.iter().sum::<u64>() + records.probe.traced.iter().sum::<u64>()
}

// ---------------------------------------------------------------------
// The independent oracle: the triangles that changed, by corner bits;
// each current patch matched by its centroid, normal and seed; each
// probe by its lattice coordinate and validity; each kept sample's every
// fixed ray traced in the baseline and its segment tested against every
// changed padded box, with no tree and no record.

/// A triangle's corner bits, which name it, and its exact box.
pub(super) type TriangleEntry = ([[u32; 3]; 3], ([f32; 3], [f32; 3]));

pub(super) fn triangles(geometry: &GeometryResult) -> Vec<TriangleEntry> {
    (0..geometry.geometry.indices.len() / 3)
        .map(|t| {
            let p = triangle_points(geometry, 3 * t);
            (
                p.map(|v| v.to_array().map(f32::to_bits)),
                (
                    p[0].min(p[1]).min(p[2]).to_array(),
                    p[0].max(p[1]).max(p[2]).to_array(),
                ),
            )
        })
        .collect()
}

pub(super) fn oracle(before: &Scene, after: &Scene, lights: &[MapLight]) -> BTreeSet<RayId> {
    let old = triangles(&before.geometry);
    let new = triangles(&after.geometry);
    let old_ids: HashSet<_> = old.iter().map(|t| t.0).collect();
    let new_ids: HashSet<_> = new.iter().map(|t| t.0).collect();
    let extent = old
        .iter()
        .chain(&new)
        .flat_map(|(_, (min, max))| min.iter().chain(max))
        .fold(0.0f32, |e, c| e.max(c.abs()));
    let pad = box_pad(extent);
    let changed: Vec<Aabb<f32, 3>> = old
        .iter()
        .filter(|t| !new_ids.contains(&t.0))
        .chain(new.iter().filter(|t| !old_ids.contains(&t.0)))
        .map(|&(_, (min, max))| {
            let (min, max) = pad_box(min, max, pad);
            Aabb::with_bounds(
                Point3::new(min[0], min[1], min[2]),
                Point3::new(max[0], max[1], max[2]),
            )
        })
        .collect();
    let crosses = |origin: Vec3, dir: Vec3, bound: f32| {
        let query = TraceRay::new(lifted_origin(origin, dir), dir).query(bound);
        changed.iter().any(|aabb| query.intersects_aabb(aabb))
    };
    let baseline = ray_ctx(before);
    let mut expected = BTreeSet::new();

    let old_patches = PatchSet::build(&before.geometry);
    let directions = cosine_directions(BOUNCE_RAYS_PER_PATCH);
    for (index, patch) in PatchSet::build(&after.geometry)
        .patches()
        .iter()
        .enumerate()
    {
        let kept = old_patches.patches().iter().any(|old| {
            old.centroid == patch.centroid && old.normal == patch.normal && old.seed == patch.seed
        });
        let frame = patch_frame(patch.normal, patch.seed_id());
        for (ray, &local) in directions.iter().enumerate() {
            let dir = patch_ray_direction(frame, local);
            let traces = !kept || {
                let hit = bounce_hit(&baseline, patch.centroid, dir);
                crosses(
                    patch.centroid,
                    dir,
                    hit.map_or(f32::INFINITY, |h| h.distance),
                )
            };
            if traces {
                expected.insert((SampleKind::Patch, index as u32, ray as u32));
            }
        }
    }

    let before_layout = layout(before, lights);
    let after_layout = layout(after, lights);
    let gather = probe_gather_directions();
    for probe in 0..after_layout.total_probes() {
        if after_layout.validity[probe] == 0 {
            continue;
        }
        let coord = after_layout.lattice_coord(probe);
        let kept = before_layout
            .probe_of(coord)
            .is_some_and(|old| before_layout.validity[old] != 0);
        let origin = crate::sh_bake::vec3_from(after_layout.probe_positions[probe]);
        for (ray, &dir) in gather.iter().enumerate() {
            let traces = !kept || {
                let hit = gather_hit(&baseline, origin, dir);
                crosses(origin, dir, hit.map_or(f32::INFINITY, |h| h.distance))
            };
            if traces {
                expected.insert((SampleKind::Probe, probe as u32, ray as u32));
            }
        }
    }
    expected
}

/// Assert a warm build after an edit re-traced exactly the oracle's rays,
/// re-evaluated every other one, and traced nothing outside the set.
pub(super) fn assert_retraces_exactly_the_oracle(
    before: &Scene,
    after: &Scene,
    lights: &[MapLight],
    records: &RayRecordLocality,
    case: &str,
) -> BTreeSet<RayId> {
    let expected = oracle(before, after, lights);
    assert!(!expected.is_empty(), "{case}: the edit reaches some ray");
    assert_eq!(retraced(records), expected, "{case}: re-trace set");
    assert_eq!(
        traced_outside_the_set(records),
        [],
        "{case}: nothing traces outside the set"
    );
    assert_eq!(records.retrace_set(), expected.len() as u64, "{case}");
    for (kind, counts) in [("patch", &records.patch), ("probe", &records.probe)] {
        assert_eq!(
            counts.reevaluated + counts.retrace_set(),
            counts.rays,
            "{case}: every {kind} ray re-evaluates or re-traces"
        );
        assert!(
            counts.reevaluated > counts.retrace_set(),
            "{case}: {kind} rays mostly re-evaluate"
        );
        assert_eq!(counts.later_traced, 0, "{case}: later bounces re-evaluate");
    }
    expected
}

/// The manifest the map's identity last wrote or hit.
pub(super) fn newest_manifest(cache: &StageCache) -> RayRecordManifest {
    cache
        .find_baseline_manifest(&manifest_identity(cache, TRACER_EPOCH))
        .expect("a manifest")
        .value
}

/// Copy the cache at `from` to a fresh directory.
pub(super) fn copy_cache(from: &Path) -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let path = entry.path();
            let target = to.join(entry.file_name());
            if path.is_dir() {
                copy(&path, &target);
            } else {
                std::fs::copy(&path, &target).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().expect("cache dir");
    copy(from, dir.path());
    dir
}

pub(super) fn chunk_path(cache_dir: &Path, chunk: &ChunkRef) -> PathBuf {
    let name: String = chunk.digest.iter().map(|b| format!("{b:02x}")).collect();
    cache_dir.join("ray-records").join("chunks").join(name)
}
/// An empty map file named `name` under `root`, as a cached build opens
/// its cache for.
pub(super) fn map_file(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    std::fs::write(&path, b"// map").unwrap();
    path
}

/// The gate's ray-record verdict for a bake of `lights` over `scene`
/// through `cache` under `budget`.
pub(super) fn footprint(
    scene: &Scene,
    lights: &[MapLight],
    cache: &StageCache,
    budget: u64,
) -> crate::cache::RayRecordFootprint {
    let grid = layout(scene, lights);
    let valid = grid.validity.iter().filter(|&&v| v != 0).count() as u64;
    scene.with_ctx(lights, |ctx| {
        let (handoff, _) = plan_sh_base(
            &scene.geometry,
            &static_light_refs(ctx),
            0,
            SPACING,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced");
        cache.check_ray_record_footprint(budget, ray_record_price(&handoff, valid))
    })
}

/// One cached build of `lights` over `scene` against the map at `map`, its
/// cache swept to `budget` at open, recorded as the map's last success;
/// its records and Build Summary cache lines.
pub(super) fn recorded_build(
    cache_dir: &Path,
    map: &Path,
    budget: u64,
    scene: &Scene,
    lights: &[MapLight],
    case: &str,
) -> (RayRecordLocality, Vec<String>) {
    let cache = StageCache::open_for_build(cache_dir, map, budget).unwrap();
    let records = warm_equals_cold(scene, lights, &cache, case);
    let lines = cache.summary_lines(u64::MAX);
    cache.finish_successful_build(u64::MAX);
    (records, lines)
}
