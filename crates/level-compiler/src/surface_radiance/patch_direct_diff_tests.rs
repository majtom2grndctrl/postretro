// The SH patch-direct layer's warm diff through the SH base stage: after a brush edit
// inside a light's reach, that light re-traces exactly the samples on changed patches
// and those whose segment meets a changed triangle; a light whose reach excludes the
// edit hits; a tint edit or an embedded-emitter flip re-shades its layer whole. Every
// warm build equals its cold build, id 34 and the layer entries alike.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::{BTreeSet, HashSet};

use bvh::aabb::IntersectsAabb;
use glam::Vec3;
use nalgebra::Point3;
use postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::bounce::DEFAULT_BOUNCE_FILL;
use super::layer::LightDigest;
use super::layer_diff::{LayerLocality, LayerOutcome, PatchDirectLocality, WholeReason};
use super::patches::{PatchSet, Side};
use super::test_scene::{Scene, point};
use super::tests::polygon_geometry;
use super::{bake_sh_base_with_movers, plan_sh_base};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::geometry::{GeometryResult, StableFaceId};
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, soft_visibility_early_out};
use crate::map_data::MapLight;
use crate::mover_probe_channel::MoverBounceRequest;
use crate::ray_traversal::{AtSky, ShadowSegment, box_pad, pad_box, triangle_points};
use crate::sh_bake::{
    ShConfig, animation_table_bytes, bounce_contribution, light_reaches_point,
    soft_visibility_seed, static_light_refs,
};
use crate::texel_footprint::{EmbeddedEmitters, NO_EMBEDDED_EMITTERS, ProbeEarlyOut};

/// A quad facing +Y at height `y` over `[x, x + w] × [z, z + d]`.
fn floor(x: f32, z: f32, w: f32, d: f32, y: f32) -> Vec<Vec3> {
    [[x, y, z], [x, y, z + d], [x + w, y, z + d], [x + w, y, z]]
        .into_iter()
        .map(Vec3::from)
        .collect()
}

/// Hand geometry over `polygons` with each face's stable id taken from its
/// corners, as extraction takes it from the fragment: an edit changes only
/// the edited face's id, and renumbering changes none.
fn geometry_of(polygons: &[Vec<Vec3>]) -> GeometryResult {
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

/// Room A: a 6 m floor under a 1 m crate top at `crate_y`, lit by light 0;
/// room B: a 6 m floor 30 m east, lit by light 1. Neither light's reach
/// holds the other room. `prefix` faces come first, renumbering the rest.
fn two_rooms(crate_y: f32, prefix: &[Vec<Vec3>]) -> Scene {
    let mut polygons = prefix.to_vec();
    polygons.extend([
        floor(0.0, 0.0, 6.0, 6.0, 0.0),
        floor(2.0, 2.0, 1.0, 1.0, crate_y),
        floor(30.0, 0.0, 6.0, 6.0, 0.0),
    ]);
    Scene::of(geometry_of(&polygons))
}

fn two_room_lights() -> Vec<MapLight> {
    let mut a = point([3.5, 3.0, 3.5], 0.3, 6.0);
    a.color = [1.0, 0.8, 0.6];
    let mut b = point([33.0, 3.0, 3.0], 0.3, 6.0);
    b.color = [0.6, 0.8, 1.0];
    vec![a, b]
}

/// The production SH base bake of `lights` over `scene` at 1 m spacing:
/// id 34 and its patch-direct locality.
fn bake(
    scene: &Scene,
    lights: &[MapLight],
    embedded: &EmbeddedEmitters,
    cache: Option<&StageCache>,
) -> (OctahedralShVolumeSection, PatchDirectLocality) {
    scene.with_ctx(lights, |ctx| {
        let (handoff, _) = plan_sh_base(
            &scene.geometry,
            &static_light_refs(ctx),
            animation_table_bytes(ctx.animated_lights, ctx.total_light_count),
            1.0,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced");
        let digests = cache.map(|_| {
            crate::digest::GeometryDigests::of(ctx.geometry, crate::digest::GeometryState::PreAtlas)
                .expect("geometry digests")
        });
        let (base, outcome) = bake_sh_base_with_movers(
            ctx,
            &ShConfig { probe_spacing: 1.0 },
            &crate::sh_bake::probe_grid_layout(ctx, &ShConfig { probe_spacing: 1.0 }),
            handoff,
            embedded,
            crate::surface_radiance::ShBaseCache::of(cache, digests.as_ref()),
            &BakeControl::unrestricted(),
            MAX_PROBE_DEPTH_TILES,
            &MoverBounceRequest::default(),
        );
        (base.section, outcome.patch_direct)
    })
}

/// Light `light`'s layer row.
fn row(locality: &PatchDirectLocality, light: usize) -> &LayerLocality {
    locality
        .layers
        .iter()
        .find(|layer| layer.static_light == light)
        .expect("the light has a layer")
}

/// A warm bake of `lights` over `scene` into `dir`, checked against a cold
/// bake: id 34 and every layer entry it wrote or read equal the cold
/// build's.
fn warm_equals_cold(
    scene: &Scene,
    lights: &[MapLight],
    embedded: &EmbeddedEmitters,
    dir: &std::path::Path,
    case: &str,
) -> PatchDirectLocality {
    // These scenes hold a handful of triangles per reach, so any edit
    // passes the dense-change threshold; pin the diff these tests prove
    // (the backstop has its own: `reach_geometry::dense::pipeline_tests`).
    let cache = StageCache::new(dir)
        .expect("cache")
        .with_dense_change_threshold(1.0);
    let (warm, locality) = bake(scene, lights, embedded, Some(&cache));
    let (cold, _) = bake(scene, lights, embedded, None);
    assert_eq!(
        warm.compact_atlas, cold.compact_atlas,
        "{case}: probe tiles"
    );
    assert_eq!(warm.probes, cold.probes, "{case}: depth moments");
    for (key, bytes) in scene.cold_layers(lights, embedded) {
        assert_eq!(
            cache.get(&key).as_ref(),
            Some(&bytes),
            "{case}: a layer entry differs from its cold layer"
        );
    }
    locality
}

// ---------------------------------------------------------------------
// The independent oracle: changed triangles by their corner bits, every
// patch matched by its shading fields, and every sample's every segment
// tested against every changed padded box, with no tree and no prefilter.

/// A triangle's corner bits, which name it, and its exact box.
type TriangleEntry = ([[u32; 3]; 3], ([f32; 3], [f32; 3]));

/// Every triangle's corner bits and exact box.
fn triangles(geometry: &GeometryResult) -> Vec<TriangleEntry> {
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

/// Every sample of `light` over `after` the diff against `before` must
/// re-trace: each lit side of a patch `before` lacks, and each lit side one
/// of whose segments meets a changed triangle's padded box.
fn oracle(before: &Scene, after: &Scene, light: &MapLight) -> BTreeSet<(u32, Side)> {
    let old = triangles(&before.geometry);
    let new = triangles(&after.geometry);
    let old_ids: HashSet<_> = old.iter().map(|t| t.0).collect();
    let new_ids: HashSet<_> = new.iter().map(|t| t.0).collect();
    let changed_exact: Vec<([f32; 3], [f32; 3])> = old
        .iter()
        .filter(|t| !new_ids.contains(&t.0))
        .chain(new.iter().filter(|t| !old_ids.contains(&t.0)))
        .map(|t| t.1)
        .collect();
    let extent = changed_exact
        .iter()
        .flat_map(|(min, max)| min.iter().chain(max))
        .fold(0.0f32, |e, c| e.max(c.abs()));
    let pad = box_pad(extent);
    let changed: Vec<bvh::aabb::Aabb<f32, 3>> = changed_exact
        .iter()
        .map(|&(min, max)| {
            let (min, max) = pad_box(min, max, pad);
            bvh::aabb::Aabb::with_bounds(
                Point3::new(min[0], min[1], min[2]),
                Point3::new(max[0], max[1], max[2]),
            )
        })
        .collect();
    let old_patches = PatchSet::build(&before.geometry);
    let new_patches = PatchSet::build(&after.geometry);
    let axis = LightDigest::of(light).seed_axis();
    let mut expected = BTreeSet::new();
    for (index, patch) in new_patches.patches().iter().enumerate() {
        if !light_reaches_point(light, patch.centroid) {
            continue;
        }
        let kept = old_patches.patches().iter().any(|old| {
            old.centroid == patch.centroid
                && old.normal == patch.normal
                && old.seed == patch.seed
                && old.texture_index == patch.texture_index
        });
        for side in Side::BOTH {
            let normal = side.normal(patch.normal);
            if bounce_contribution(light, patch.centroid, normal).is_none() {
                continue;
            }
            let crosses = std::cell::Cell::new(!kept);
            soft_visibility_early_out(
                patch.centroid,
                normal,
                light,
                soft_visibility_seed(patch.seed, side as u64, axis),
                DEFAULT_AREA_SAMPLE_COUNT,
                ProbeEarlyOut::Off,
                |from, to| {
                    let meets = ShadowSegment::whole(from, to).is_some_and(|segment| {
                        segment.any_query(AtSky::for_light(light), |query| {
                            changed.iter().any(|aabb| query.intersects_aabb(aabb))
                        })
                    });
                    crosses.set(crosses.get() || meets);
                    true
                },
            );
            if crosses.get() {
                expected.insert((index as u32, side));
            }
        }
    }
    expected
}

/// Every lit side of every patch in `light`'s reach over `scene`.
fn every_sample(scene: &Scene, light: &MapLight) -> BTreeSet<(u32, Side)> {
    let patches = PatchSet::build(&scene.geometry);
    let mut all = BTreeSet::new();
    for (index, patch) in patches.patches().iter().enumerate() {
        if !light_reaches_point(light, patch.centroid) {
            continue;
        }
        for side in Side::BOTH {
            if bounce_contribution(light, patch.centroid, side.normal(patch.normal)).is_some() {
                all.insert((index as u32, side));
            }
        }
    }
    all
}

fn retraced(row: &LayerLocality) -> BTreeSet<(u32, Side)> {
    row.retraced.iter().copied().collect()
}

// L4. After the crate top inside light A's reach moves, A's layer re-traces
// exactly the oracle's samples: the crate's own patches and the floor
// samples whose segments meet the crate's old or new triangles; it copies
// the rest, and counts them. Light B, whose reach excludes the edit, keeps
// its key and hits. The warm build equals the cold build, id 34 and layer
// entries alike, and the gate's prediction covers the diff's measured peak.
#[test]
fn a_brush_edit_in_one_lights_reach_retraces_only_the_named_samples_and_the_far_light_hits() {
    let lights = two_room_lights();
    let base = two_rooms(1.0, &[]);
    let edited = two_rooms(1.3, &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    let first = warm_equals_cold(&base, &lights, &NO_EMBEDDED_EMITTERS, dir.path(), "base");
    for layer in &first.layers {
        assert_eq!(
            layer.outcome,
            LayerOutcome::Whole(WholeReason::NoBaseline),
            "an empty cache holds no baseline"
        );
    }
    let key = |scene: &Scene, light: &MapLight| scene.key(light).as_filename();
    assert_eq!(
        key(&base, &lights[1]),
        key(&edited, &lights[1]),
        "B keeps its key"
    );
    assert_ne!(
        key(&base, &lights[0]),
        key(&edited, &lights[0]),
        "A re-keys"
    );

    let locality = warm_equals_cold(
        &edited,
        &lights,
        &NO_EMBEDDED_EMITTERS,
        dir.path(),
        "crate moved",
    );
    let a = row(&locality, 0);
    let b = row(&locality, 1);
    assert_eq!(b.outcome, LayerOutcome::Hit, "{b:?}");
    assert_eq!((b.retraced_samples, b.retraced_patches), (0, 0));

    assert_eq!(a.outcome, LayerOutcome::Diffed, "{a:?}");
    let expected = oracle(&base, &edited, &lights[0]);
    let all = every_sample(&edited, &lights[0]);
    assert_eq!(
        retraced(a),
        expected,
        "A re-traces exactly the oracle's samples"
    );
    let crate_patches = PatchSet::build(&edited.geometry).face_patches(1).len() as u64;
    assert_eq!(
        a.new_patches, crate_patches,
        "the crate's patches are new: {a:?}"
    );
    assert!(
        expected.len() as u64 > 2 * crate_patches,
        "floor samples whose segments meet the crate re-trace too: {}",
        expected.len()
    );
    assert!(expected.len() < all.len(), "most samples copy");
    assert_eq!(a.retraced_samples, expected.len() as u64);
    assert_eq!(
        a.retraced_samples + a.copied_samples,
        all.len() as u64,
        "{a:?}"
    );
    assert_eq!(
        a.changed_triangles, 4,
        "two old and two new crate triangles"
    );
    let patches: BTreeSet<u32> = expected.iter().map(|&(patch, _)| patch).collect();
    assert_eq!(a.retraced_patches, patches.len() as u64);

    // The gate prices a diff's baseline and reach beside the layers.
    let measured_dir = tempfile::tempdir().expect("cache dir");
    let seeded = StageCache::new(measured_dir.path()).expect("cache");
    bake(&base, &lights, &NO_EMBEDDED_EMITTERS, Some(&seeded));
    let predicted = edited.with_ctx(&lights, |ctx| {
        plan_sh_base(
            &edited.geometry,
            &static_light_refs(ctx),
            animation_table_bytes(ctx.animated_lights, ctx.total_light_count),
            1.0,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced")
        .1
        .estimated_peak_bytes
    });
    for threads in [1, 4] {
        let warm = StageCache::new(measured_dir.path()).expect("cache");
        let (_, report) = crate::live_bytes::measured(threads, || {
            bake(&edited, &lights, &NO_EMBEDDED_EMITTERS, Some(&warm))
        });
        assert!(
            predicted >= report.peak,
            "x{threads}: predicted {predicted} under the diff's peak {} ({:?})",
            report.peak,
            report.at_peak
        );
    }
}

// A face added ahead of every other renumbers every patch and triangle
// index, far from both lights: both layers keep their keys and hit, served
// over the new indices, and the warm build equals cold.
#[test]
fn a_far_face_added_ahead_renumbers_every_patch_and_both_layers_hit() {
    let lights = two_room_lights();
    let base = two_rooms(1.0, &[]);
    let renumbered = two_rooms(1.0, &[floor(100.0, 100.0, 2.0, 2.0, 0.0)]);
    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(&base, &lights, &NO_EMBEDDED_EMITTERS, dir.path(), "base");
    let locality = warm_equals_cold(
        &renumbered,
        &lights,
        &NO_EMBEDDED_EMITTERS,
        dir.path(),
        "far face ahead",
    );
    for light in 0..2 {
        assert_eq!(
            row(&locality, light).outcome,
            LayerOutcome::Hit,
            "light {light}"
        );
    }
}

// A tint edit re-shades that light's layer whole: its layer stores radiance,
// so no baseline of another colour serves. The other light hits.
#[test]
fn a_tint_edit_reshades_only_that_lights_layer() {
    let lights = two_room_lights();
    let scene = two_rooms(1.0, &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(&scene, &lights, &NO_EMBEDDED_EMITTERS, dir.path(), "base");
    let mut tinted = lights.clone();
    tinted[0].color = [0.2, 0.9, 0.4];
    let locality = warm_equals_cold(&scene, &tinted, &NO_EMBEDDED_EMITTERS, dir.path(), "tint");
    let a = row(&locality, 0);
    assert_eq!(
        a.outcome,
        LayerOutcome::Whole(WholeReason::NoBaseline),
        "{a:?}"
    );
    assert_eq!(retraced(a), every_sample(&scene, &tinted[0]));
    assert_eq!(a.copied_samples, 0);
    assert_eq!(row(&locality, 1).outcome, LayerOutcome::Hit);

    let mut dimmed = lights.clone();
    dimmed[1].intensity = 0.5;
    let locality = warm_equals_cold(&scene, &dimmed, &NO_EMBEDDED_EMITTERS, dir.path(), "dim");
    assert_eq!(
        row(&locality, 0).outcome,
        LayerOutcome::Hit,
        "the revert of A hits"
    );
    assert_eq!(
        row(&locality, 1).outcome,
        LayerOutcome::Whole(WholeReason::NoBaseline)
    );
}

// A light whose embedded-emitter flag flips finds its baseline under the
// same content but a different flag: it re-shades whole, even with a brush
// edit in its reach, and the warm build equals cold.
#[test]
fn an_embedded_flip_reshades_the_layer_whole() {
    let lights = two_room_lights();
    let base = two_rooms(1.0, &[]);
    let edited = two_rooms(1.3, &[]);
    let dir = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(&base, &lights, &NO_EMBEDDED_EMITTERS, dir.path(), "base");
    let flagged = EmbeddedEmitters::from_flags([(0, 0.5)]);
    let locality = warm_equals_cold(&edited, &lights, &flagged, dir.path(), "flip");
    let a = row(&locality, 0);
    assert_eq!(
        a.outcome,
        LayerOutcome::Whole(WholeReason::EmbeddedFlip),
        "{a:?}"
    );
    assert_eq!(retraced(a), every_sample(&edited, &lights[0]));
    assert_eq!(row(&locality, 1).outcome, LayerOutcome::Hit);
}
