// Facing order: a glossy probe's facing normal, ray key and tiles follow its faces' content, never their id-17 order.
// See: context/lib/resource_management.md §5.4 · build_pipeline.md §Build Cache (Stable identity)

use glam::Vec3;
use postretro_level_format::reflection_probes::ReflectionProbesSection;

use super::glossy_facing_tests::{
    GREY, LIT, MATTE_GREY, Quad, glossy, no_water, room_except, scene,
};
use super::placement::FaceGeometry;
use super::tests::{LitFloorRoom, probe_class, with_inputs};
use super::*;
use crate::geometry::StableFaceId;

/// How much higher the south piece's top edge sits than the north's.
const RISE: f32 = 1.0e-4;

/// A glossy 45° ramp against the east wall, split at z = 0 into a north and
/// a south piece. The south piece's top edge sits [`RISE`] higher, so the
/// two normals differ by about 3e-5 rad: one facing, two normals, as the
/// fragments of a cut sloped wall differ by their rounding.
fn split_ramp() -> [Quad; 2] {
    let piece = |z0: f32, z1: f32, top: f32| {
        (
            Vec3::new(-1.0, 1.0, 0.0).normalize(),
            [
                Vec3::new(1.5, 0.0, z0),
                Vec3::new(1.5, 0.0, z1),
                Vec3::new(3.0, top, z1),
                Vec3::new(3.0, top, z0),
            ],
            1,
            LIT,
        )
    };
    [piece(-1.0, 0.0, 1.5), piece(0.0, 1.0, 1.5 + RISE)]
}

/// The room over `quads`, its faces named by content alone, as a compiled
/// level's are: a hand-built face's id otherwise carries its index.
fn room(quads: &[Quad]) -> LitFloorRoom {
    let mut room = scene(quads, &[MATTE_GREY, glossy(GREY)], true);
    let ids: Vec<StableFaceId> = (0..room.geometry.geometry.faces.len())
        .map(|face| StableFaceId {
            variant: 0,
            ..room.geometry.face_id(face)
        })
        .collect();
    room.geometry.face_ids = ids;
    room
}

/// One placed probe as its ray key reads it: capture point, box and facing
/// normal, bit for bit, then the key.
type ProbeView = ([u32; 3], [u32; 6], [u64; 3], String);

/// Every probe the stage places in `room`, with its ray key under the
/// stage's exclusion and self-transparency, sorted by capture point.
fn placed(room: &LitFloorRoom) -> Vec<ProbeView> {
    with_inputs(room, &no_water(), |inputs| {
        let tracer = SceneTracer::new(inputs.bvh, inputs.primitives, inputs.geometry);
        let bounds = WorldBounds::from_positions(
            inputs
                .geometry
                .geometry
                .vertices
                .iter()
                .map(|v| &v.position),
        )
        .unwrap();
        let classifier = PointClassifier::new(
            inputs.tree,
            inputs.exterior_leaves,
            inputs.environment_volumes,
        );
        let control = BakeControl::unrestricted();
        let world_faces = glossy_placement::glossy_world_faces(inputs, control.governor());
        let probes = place_probes(
            inputs.environment_volumes,
            inputs.reflection_volumes,
            &world_faces,
            &PlacementScene {
                tracer: &tracer,
                bounds: &bounds,
                classifier: &classifier,
                governor: control.governor(),
                log: &super::placement_log::PlacementLog::default(),
            },
            &super::placement::ProbeLimit::LevelCap(LEVEL_PROBE_CAP),
        )
        .unwrap();
        let brush_faces = BrushFaces::new(inputs.face_brushes, inputs.brush_volumes.len());
        let brush_ids = crate::brush_identity::StableBrushId::of_all(inputs.brush_volumes);
        let brushes = CaptureBrushes {
            volumes: inputs.brush_volumes,
            see_through: inputs.see_through_brushes,
            face_brushes: inputs.face_brushes,
            faces: &brush_faces,
            ids: &brush_ids,
        };
        let identity = IdentityScene::new(
            inputs.geometry,
            brushes,
            &ExclusionConstants::PRODUCTION,
            inputs.glossy_reflections,
            inputs.tile,
            crate::ray_traversal::TRACER_EPOCH,
        );
        let transparent = transparent_faces(inputs.geometry, &probes, &world_faces);
        let mut views: Vec<ProbeView> = probes
            .iter()
            .zip(transparent)
            .map(|(probe, faces)| {
                let exclusion = ProbeExclusion::new(&tracer, brushes, &[], probe)
                    .with_transparent_faces(&tracer, faces);
                let corners: Vec<f32> = probe
                    .box_min
                    .iter()
                    .chain(&probe.box_max)
                    .copied()
                    .collect();
                (
                    probe.capture_point.map(f32::to_bits),
                    std::array::from_fn(|i| corners[i].to_bits()),
                    probe.facing.normal().to_array().map(f64::to_bits),
                    identity.ray_key(probe, &exclusion).as_filename(),
                )
            })
            .collect();
        views.sort();
        views
    })
}

/// `room`'s section, built with no cache.
fn section(room: &LitFloorRoom) -> ReflectionProbesSection {
    with_inputs(room, &no_water(), |inputs| {
        bake_or_load_reflection_probes(inputs, None, &BakeControl::unrestricted())
            .unwrap()
            .section
    })
    .expect("the ramp keeps a probe")
}

// Regression: facings were assigned in id-17 order, so the ramp piece
// first in face order set its probe's normal. Reversing the faces, as a
// re-save that renumbers them does, moved the normal, the capture point's
// lift, the ray key and the tiles.
#[test]
fn reversed_face_order_keeps_each_glossy_probes_normal_ray_key_and_tiles() {
    let ramp = split_ramp();
    let [north, south] = ramp.map(|(_, corners, ..)| {
        FaceGeometry::from_polygon(&corners.map(|c| c.as_dvec3())).expect("a quad has area")
    });
    assert_ne!(
        north.normal, south.normal,
        "the pieces' normals differ, so the one that sets the facing shows"
    );
    let forward: Vec<Quad> = ramp.into_iter().chain(room_except(&[], 0)).collect();
    let reversed: Vec<Quad> = forward.iter().rev().copied().collect();
    let (first, resaved) = (room(&forward), room(&reversed));

    let (a, b) = (placed(&first), placed(&resaved));
    assert!(!a.is_empty(), "the ramp places a probe");
    assert_eq!(a, b, "capture point, box, facing normal and ray key");

    let (a, b) = (section(&first), section(&resaved));
    assert_eq!(a.probes.len(), b.probes.len());
    for (i, probe) in a.probes.iter().enumerate() {
        let j = b
            .probes
            .iter()
            .position(|other| other.capture_point == probe.capture_point)
            .unwrap_or_else(|| panic!("probe {i} keeps its capture point"));
        let (class, ti) = probe_class(&a, i);
        let (_, tj) = probe_class(&b, j);
        assert!(
            a.colour_tile(class, ti, 0) == b.colour_tile(class, tj, 0),
            "probe {i}: colour tile moved"
        );
        assert!(
            a.distance_tile(class, ti) == b.distance_tile(class, tj),
            "probe {i}: distance tile moved"
        );
    }
}
