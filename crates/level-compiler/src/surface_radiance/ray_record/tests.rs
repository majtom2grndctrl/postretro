// Tests for SH ray records: resolve, the re-trace test and re-evaluation against a fresh trace.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::{BTreeMap, HashMap};

use bvh::bvh::Bvh;
use glam::Vec3;

use super::super::patches::PatchSet;
use super::super::test_scene::Scene;
use super::super::tests::polygon_geometry;
use super::record::{PatchRays, PatchSampleKey, ProbeRays, RayRecord, truncated_triangle_id};
use super::resolve::{TriangleResolver, reevaluate};
use super::retrace::{ChangedTriangles, RetraceReason, judge};
use crate::bake_control::BakeControl;
use crate::bake_counters::{Gather, directions_traced};
use crate::bvh_build::{BvhPrimitive, build_bvh};
use crate::geometry::{GeometryResult, StableFaceId};
use crate::reach_geometry::{extent, triangle_boxes};
use crate::sh_bake::{Hit, RaytracingCtx, bounce_hit};
use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

/// `polygons` as geometry whose face ids are a digest of each polygon's
/// corners, so an unchanged polygon keeps its id wherever it sits in the
/// list, as extraction's content ids do.
fn stable_geometry(polygons: &[Vec<Vec3>]) -> GeometryResult {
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
            let bytes = hasher.finalize();
            StableFaceId {
                geometry: u128::from_le_bytes(bytes.as_bytes()[..16].try_into().unwrap()),
                variant: 0,
            }
        })
        .collect();
    geometry
}

fn quad(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) -> Vec<Vec3> {
    [a, b, c, d].into_iter().map(Vec3::from).collect()
}

/// An 8 × 3 × 6 m room facing inward, and a plate over its floor at `plate_y`.
fn room(plate_y: f32) -> Vec<Vec<Vec3>> {
    let (x, y, z) = (8.0, 3.0, 6.0);
    vec![
        quad([0.0, 0.0, 0.0], [0.0, 0.0, z], [x, 0.0, z], [x, 0.0, 0.0]),
        quad([0.0, y, 0.0], [x, y, 0.0], [x, y, z], [0.0, y, z]),
        quad([0.0, 0.0, 0.0], [0.0, y, 0.0], [0.0, y, z], [0.0, 0.0, z]),
        quad([x, 0.0, 0.0], [x, 0.0, z], [x, y, z], [x, y, 0.0]),
        quad([0.0, 0.0, 0.0], [x, 0.0, 0.0], [x, y, 0.0], [0.0, y, 0.0]),
        quad([0.0, 0.0, z], [0.0, y, z], [x, y, z], [x, 0.0, z]),
        quad(
            [3.0, plate_y, 2.0],
            [5.0, plate_y, 2.0],
            [5.0, plate_y, 4.0],
            [3.0, plate_y, 4.0],
        ),
    ]
}

/// One geometry with its padded bake tree.
struct Traced {
    geometry: GeometryResult,
    bvh: Bvh<f32, 3>,
    primitives: Vec<BvhPrimitive>,
}

impl Traced {
    fn of(polygons: &[Vec<Vec3>]) -> Self {
        let geometry = stable_geometry(polygons);
        let (bvh, primitives, _) = build_bvh(&geometry).expect("bvh");
        Self {
            geometry,
            bvh,
            primitives,
        }
    }

    fn ctx(&self) -> RaytracingCtx<'_> {
        RaytracingCtx {
            bounce_materials: None,
            bvh: &self.bvh,
            primitives: &self.primitives,
            geometry: &self.geometry,
        }
    }

    fn record(&self, origin: Vec3, dir: Vec3) -> RayRecord {
        let ctx = self.ctx();
        RayRecord::of_hit(&self.geometry, bounce_hit(&ctx, origin, dir).as_ref())
    }
}

/// Every judge input for a warm build of `current` over `baseline`'s records.
struct Edit {
    changed: ChangedTriangles,
    resolver: TriangleResolver,
}

impl Edit {
    fn between(baseline: &Traced, current: &Traced) -> Self {
        let old = triangle_boxes(&baseline.geometry);
        let new = triangle_boxes(&current.geometry);
        Self {
            changed: ChangedTriangles::between(&old, &new, extent(&old).max(extent(&new))),
            resolver: TriangleResolver::new(&new),
        }
    }
}

fn assert_same_hit(record: Option<&Hit>, fresh: Option<&Hit>, what: &str) {
    match (record, fresh) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            assert_eq!(a.triangle, b.triangle, "{what}: triangle");
            assert_eq!(
                a.distance.to_bits(),
                b.distance.to_bits(),
                "{what}: distance"
            );
            assert_eq!(a.texture_index, b.texture_index, "{what}: texture");
            let bits = |v: Vec3| v.to_array().map(f32::to_bits);
            assert_eq!(bits(a.point), bits(b.point), "{what}: point");
            assert_eq!(bits(a.normal), bits(b.normal), "{what}: normal");
        }
        _ => panic!(
            "{what}: record {:?} against fresh {:?}",
            record.is_some(),
            fresh.is_some()
        ),
    }
}

// The riskiest premise in miniature: after an edit that moves the plate and
// adds a face ahead of every other (renumbering every triangle offset),
// every patch and probe ray outside the re-trace set re-evaluates from its
// record to exactly the hit a fresh trace finds, distance bits included.
#[test]
fn reevaluated_rays_outside_the_retrace_set_equal_a_fresh_trace_after_an_edit() {
    let baseline = Traced::of(&room(1.2));
    let mut edited_polygons = vec![quad(
        [6.0, 0.5, 5.0],
        [7.0, 0.5, 5.0],
        [7.0, 0.5, 5.5],
        [6.0, 0.5, 5.5],
    )];
    edited_polygons.extend(room(1.3));
    let current = Traced::of(&edited_polygons);
    let edit = Edit::between(&baseline, &current);
    assert_eq!(edit.changed.removed(), 2, "the old plate's two triangles");
    assert_eq!(edit.changed.added(), 4, "the new plate and the added quad");
    let ctx = current.ctx();

    let mut reasons: BTreeMap<RetraceReason, usize> = BTreeMap::new();
    let mut reused = 0;
    let mut check = |record: RayRecord, origin: Vec3, dir: Vec3, what: &str| match judge(
        &ctx,
        &edit.resolver,
        &edit.changed,
        record,
        origin,
        dir,
    ) {
        Ok(answer) => {
            reused += 1;
            assert_same_hit(
                answer.as_ref(),
                bounce_hit(&ctx, origin, dir).as_ref(),
                what,
            );
        }
        Err(reason) => *reasons.entry(reason).or_default() += 1,
    };

    // Patches, filed by face geometry and cell.
    let old_patches = PatchSet::build(&baseline.geometry);
    let patch_rays = PatchRays::new();
    let mut by_key: HashMap<PatchSampleKey, Vec<RayRecord>> = HashMap::new();
    for patch in old_patches.patches() {
        let records = patch_rays
            .of(patch)
            .map(|(o, d)| baseline.record(o, d))
            .collect();
        by_key.insert(PatchSampleKey::of(&baseline.geometry, patch), records);
    }
    let mut new_samples = 0;
    for patch in PatchSet::build(&current.geometry).patches() {
        let key = PatchSampleKey::of(&current.geometry, patch);
        let Some(records) = by_key.get(&key) else {
            new_samples += 1;
            continue;
        };
        for (ray, (origin, dir)) in patch_rays.of(patch).enumerate() {
            check(
                records[ray],
                origin,
                dir,
                &format!("patch {key:?} ray {ray}"),
            );
        }
    }

    // Probes over a lattice in the room.
    let probe_rays = ProbeRays::new();
    for x in [1.0, 4.0, 7.0] {
        for y in [0.6, 1.25, 2.5] {
            for z in [1.0, 3.0, 5.0] {
                let origin = Vec3::new(x, y, z);
                for (ray, (o, d)) in probe_rays.of(origin).enumerate() {
                    check(
                        baseline.record(o, d),
                        o,
                        d,
                        &format!("probe {origin} ray {ray}"),
                    );
                }
            }
        }
    }

    assert!(new_samples > 0, "the moved plate's patches are new samples");
    assert!(reused > 10_000, "most rays re-evaluate: {reused}");
    assert!(
        reasons.get(&RetraceReason::Crossing).copied().unwrap_or(0) > 0,
        "rays across the moved plate re-trace: {reasons:?}"
    );
}

/// A floor, a far wall at x = 10 and, in the edited geometry, a blocker at
/// x = 5 and a face coincident with the wall.
fn corridor(blocker: bool, coincident: bool) -> Traced {
    let mut polygons = vec![
        quad(
            [-20.0, 0.0, -5.0],
            [-20.0, 0.0, 5.0],
            [20.0, 0.0, 5.0],
            [20.0, 0.0, -5.0],
        ),
        quad(
            [10.0, 0.0, -5.0],
            [10.0, 0.0, 5.0],
            [10.0, 4.0, 5.0],
            [10.0, 4.0, -5.0],
        ),
    ];
    if blocker {
        polygons.push(quad(
            [5.0, 0.0, -1.0],
            [5.0, 0.0, 1.0],
            [5.0, 2.0, 1.0],
            [5.0, 2.0, -1.0],
        ));
    }
    if coincident {
        // The wall's corners from another start: coincident, another id.
        polygons.push(quad(
            [10.0, 4.0, 5.0],
            [10.0, 4.0, -5.0],
            [10.0, 0.0, -5.0],
            [10.0, 0.0, 5.0],
        ));
    }
    Traced::of(&polygons)
}

// An edit far from a recorded segment never re-traces it; an edit across
// it always does, including a new face that would tie the recorded hit.
#[test]
fn a_far_edit_never_retraces_a_ray_and_an_edit_across_it_always_does() {
    let baseline = corridor(false, false);
    let current = corridor(true, false);
    let edit = Edit::between(&baseline, &current);
    let ctx = current.ctx();
    let verdict = |origin: Vec3, dir: Vec3| {
        judge(
            &ctx,
            &edit.resolver,
            &edit.changed,
            baseline.record(origin, dir),
            origin,
            dir,
        )
    };
    let origin = Vec3::new(0.0, 1.0, 0.0);

    // Across the blocker to the wall.
    assert_eq!(
        verdict(origin, Vec3::X).err(),
        Some(RetraceReason::Crossing)
    );
    // Away from it: a recorded miss stays a miss, a floor hit stays put.
    assert!(baseline.record(origin, -Vec3::X).is_miss());
    assert!(matches!(verdict(origin, -Vec3::X), Ok(None)));
    let down = verdict(origin, -Vec3::Y).expect("the floor below re-evaluates");
    assert_same_hit(
        down.as_ref(),
        bounce_hit(&ctx, origin, -Vec3::Y).as_ref(),
        "floor",
    );
    // Toward the wall from past the blocker: its segment never meets it.
    let past = Vec3::new(6.0, 1.0, 0.0);
    let wall = verdict(past, Vec3::X).expect("a segment past the edit re-evaluates");
    assert_same_hit(
        wall.as_ref(),
        bounce_hit(&ctx, past, Vec3::X).as_ref(),
        "wall",
    );
    // A recorded miss whose infinite segment meets the blocker re-traces.
    let back = Vec3::new(8.0, 1.0, 0.0);
    assert!(baseline.record(back, -Vec3::X).is_miss());
    assert_eq!(verdict(back, -Vec3::X).err(), Some(RetraceReason::Crossing));

    // A face added coincident with the recorded wall hit may win its tie:
    // the hit lies in the new face's padded box, so the ray re-traces.
    let tied = corridor(false, true);
    let tie_edit = Edit::between(&baseline, &tied);
    let tied_ctx = tied.ctx();
    assert_eq!(
        judge(
            &tied_ctx,
            &tie_edit.resolver,
            &tie_edit.changed,
            baseline.record(past, Vec3::X),
            past,
            Vec3::X,
        )
        .err(),
        Some(RetraceReason::Crossing)
    );
}

// A record that no current triangle folds to names a removed triangle, which
// its recorded segment ends on: it re-traces as a crossing. A record that
// several current triangles fold to re-evaluates to the nearest of them
// that accepts the ray, which is the closest hit whenever the recorded
// triangle is one of them.
#[test]
fn unresolvable_records_retrace_and_shared_ids_keep_the_nearest_candidate() {
    let traced = corridor(false, false);
    let ctx = traced.ctx();
    let current = triangle_boxes(&traced.geometry);
    let edit = Edit::between(&traced, &traced);
    assert_eq!(edit.changed.added() + edit.changed.removed(), 0);
    let origin = Vec3::new(0.0, 1.0, 0.0);

    let wall = traced.record(origin, Vec3::X);
    assert_eq!(edit.resolver.candidates(wall).len(), 1);
    assert!(edit.resolver.candidates(RayRecord::MISS).is_empty());

    // Gone: an id this geometry never held.
    let gone = (1..)
        .map(RayRecord)
        .find(|r| edit.resolver.candidates(*r).is_empty())
        .expect("some value folds from no current triangle");
    assert_eq!(
        judge(&ctx, &edit.resolver, &edit.changed, gone, origin, Vec3::X).err(),
        Some(RetraceReason::Crossing)
    );

    // Shared: every wall triangle filed under the floor's first triangle's
    // value, as distinct ids whose truncations collide would be.
    let floor = current[0];
    let mut forged = current.clone();
    for triangle in &mut forged {
        if triangle.min[0] == 10.0 && triangle.max[0] == 10.0 {
            triangle.id = floor.id;
        }
    }
    let resolver = TriangleResolver::new(&forged);
    assert_eq!(resolver.shared_ids(), 1);
    let shared = RayRecord(truncated_triangle_id(floor.id));
    assert_eq!(
        resolver.candidates(shared).len(),
        3,
        "the floor and both wall triangles"
    );
    for (from, dir) in [(origin, Vec3::X), (origin, -Vec3::Y)] {
        let kept = reevaluate(&ctx, &resolver, shared, from, dir).expect("a candidate accepts");
        assert_same_hit(
            kept.as_ref(),
            bounce_hit(&ctx, from, dir).as_ref(),
            "the nearest shared candidate",
        );
    }
}

// A record whose truncated id a newly added triangle shares resolves to it,
// and its segment ends in that triangle's padded box: it re-traces.
#[test]
fn a_record_resolving_to_an_added_triangle_retraces() {
    let baseline = corridor(false, false);
    let current = corridor(true, false);
    let edit = Edit::between(&baseline, &current);
    let ctx = current.ctx();
    let blocker = triangle_boxes(&current.geometry)
        .into_iter()
        .find(|t| t.min[0] == 5.0 && t.max[0] == 5.0)
        .expect("the blocker's triangle");
    let record = RayRecord(truncated_triangle_id(blocker.id));
    let origin = Vec3::new(0.0, 1.0, 0.0);
    assert_eq!(
        judge(&ctx, &edit.resolver, &edit.changed, record, origin, Vec3::X).err(),
        Some(RetraceReason::Crossing)
    );
}

// A record is one 4 B hit-triangle identity: no distance, sample or light
// value, and no triangle folds to the miss value.
#[test]
fn a_ray_record_is_four_bytes_and_no_triangle_folds_to_miss() {
    assert_eq!(size_of::<RayRecord>(), 4);
    let traced = Traced::of(&room(1.2));
    for triangle in triangle_boxes(&traced.geometry) {
        assert!(!RayRecord::of(Some(triangle.id)).is_miss());
    }
    assert!(RayRecord::of(None).is_miss());
}

// The records answer for the cold bake's own rays: the patch and probe
// enumeration yields exactly the directions a cold SH base bake traces,
// ray index for ray index, so no record chooses or weights a direction.
#[test]
fn ray_record_enumeration_matches_the_cold_gather_directions() {
    let scene = Scene::new();
    let lights = super::super::test_scene::room_lights();
    let traced = directions_traced(4, || {
        scene.bake_with(
            &lights,
            1.0,
            1.0,
            &NO_EMBEDDED_EMITTERS,
            None,
            &BakeControl::unrestricted(),
        )
    })
    .1;
    let cold_patch: std::collections::BTreeSet<(u64, u32, [u32; 3])> = traced
        .iter()
        .filter(|(g, ..)| *g == Gather::Patch)
        .map(|&(_, seed, ray, dir)| (seed, ray, dir))
        .collect();
    let cold_probe: std::collections::BTreeSet<(u32, [u32; 3])> = traced
        .iter()
        .filter(|(g, ..)| *g == Gather::Probe)
        .map(|&(_, _, ray, dir)| (ray, dir))
        .collect();

    let bits = |v: Vec3| v.to_array().map(f32::to_bits);
    let patch_rays = PatchRays::new();
    let enumerated_patch: std::collections::BTreeSet<(u64, u32, [u32; 3])> =
        PatchSet::build(&scene.geometry)
            .patches()
            .iter()
            .flat_map(|patch| {
                patch_rays
                    .of(patch)
                    .enumerate()
                    .map(|(ray, (_, dir))| (patch.seed_id(), ray as u32, bits(dir)))
                    .collect::<Vec<_>>()
            })
            .collect();
    let enumerated_probe: std::collections::BTreeSet<(u32, [u32; 3])> = ProbeRays::new()
        .of(Vec3::ZERO)
        .enumerate()
        .map(|(ray, (_, dir))| (ray as u32, bits(dir)))
        .collect();
    assert!(!cold_patch.is_empty() && !cold_probe.is_empty());
    assert!(
        enumerated_patch == cold_patch,
        "patch rays differ from the cold gather's"
    );
    assert!(
        enumerated_probe == cold_probe,
        "probe rays differ from the cold gather's"
    );
}
