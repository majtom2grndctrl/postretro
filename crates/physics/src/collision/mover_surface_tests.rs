// Which mover faces stop each query, docked and mid-travel, and that a body meets them all.
// See: context/lib/entity_model.md §7c · context/lib/testing_guide.md

use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
use postretro_level_format::surface_class::{SeeThroughRules, SurfaceRule, TextureSurface};

use super::*;
use crate::collision::mover_shots_pass_by_triangle;
use crate::collision::shot_queries::{cast_sphere_exact_combined, line_of_sight_combined};
use crate::collision::test_movers::{
    DoorPoses, door_slab, door_slab_triangles, panelled_door, surfaced_door_slab, trimmed_door_slab,
};
use crate::collision::test_surfaces::{
    SurfacedLevel, blind_glass, fence, glass, shot_through_glass, stopping_fence,
};

const GATE: u32 = 3;
const RANGE: f32 = 20.0;
const WALL: f32 = 9.0;
/// GJK leaves a ball's contact this close to the exact distance.
const EPS: f32 = 1.0e-3;
const RULES: [StopRule; 3] = [StopRule::EveryClass, StopRule::Shots, StopRule::Sight];

/// A gate three metres tall, 0.2 thick.
fn gate(surface: TextureSurface) -> [MoverCollider; 1] {
    [surfaced_door_slab(GATE, 0.1, 3.0, 2.0, surface)]
}

/// The gate across the +X line from the origin: shut, part-way up, part-way
/// round its hinge line, and both at once.
fn gate_poses() -> [(&'static str, DoorPoses); 4] {
    let shut = Vec3::new(4.0, -1.5, 0.0);
    let turned = Quat::from_rotation_y(35.0_f32.to_radians());
    [
        ("shut", shut, Quat::IDENTITY),
        ("rising", shut + Vec3::Y * 1.1, Quat::IDENTITY),
        ("swinging", shut, turned),
        ("rising and swinging", shut + Vec3::Y * 0.7, turned),
    ]
    .map(|(name, position, rotation)| (name, DoorPoses::default().place(GATE, position, rotation)))
}

fn walled() -> CollisionWorld {
    SurfacedLevel::default()
        .with_pane(Vec3::X, WALL, 0.1, TextureSurface::Opaque)
        .build()
}

fn boxes(brushes: &[(Vec3, Vec3)]) -> MoverCollider {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for &(min, max) in brushes {
        let half = (max - min) * 0.5;
        let foot = Vec3::new(min.x + half.x, min.y, min.z + half.z);
        let base = vertices.len() as u32;
        let (corners, sides) = door_slab_triangles(half.x, max.y - min.y, half.z);
        vertices.extend(corners.into_iter().map(|corner| foot + corner));
        triangles.extend(sides.into_iter().map(|side| side.map(|index| index + base)));
    }
    MoverCollider::from_local_triangles(GATE, &vertices, &triangles).expect("boxes are a mesh")
}

/// Six faces of each brush in turn, wearing `textures`.
fn box_faces(textures: &[[u32; 6]]) -> Vec<KinematicFaceMeta> {
    let brushes = textures.iter().enumerate();
    brushes
        .flat_map(|(brush, sides)| {
            sides.map(|texture_index| KinematicFaceMeta {
                leaf_index: 0,
                texture_index,
                source_brush: brush as u32,
            })
        })
        .collect()
}

fn world<'a>(
    static_world: &'a CollisionWorld,
    movers: &'a [MoverCollider],
    poses: &'a DoorPoses,
) -> CombinedCollisionWorld<'a> {
    CombinedCollisionWorld::new(static_world, movers, poses, MovingBody::Player)
}

/// How far a ray, then balls of zero, 0.05 and 0.4 m, get along +X from the
/// origin, and what each ends on.
fn reach(world: &CombinedCollisionWorld<'_>, rule: StopRule) -> [(f32, Vec3, CollisionSource); 4] {
    let found = |hit: Option<CombinedCastHit>| {
        let hit = hit.expect("the wall stops every query");
        (hit.time_of_impact, hit.normal, hit.source())
    };
    let ball = |radius| cast_sphere_exact_combined(world, Vec3::ZERO, radius, Vec3::X, RANGE, rule);
    let ray = cast_ray_combined(
        world.static_world,
        world.movers,
        world.poses,
        Vec3::ZERO,
        Vec3::X,
        RANGE,
        rule,
    );
    [ray, ball(0.0), ball(0.05), ball(0.4)].map(found)
}

fn assert_same_reach(
    actual: [(f32, Vec3, CollisionSource); 4],
    expected: [(f32, Vec3, CollisionSource); 4],
    what: &str,
) {
    for (query, (a, b)) in actual.iter().zip(&expected).enumerate() {
        assert!(
            (a.0 - b.0).abs() < EPS && a.1.distance(b.1) < EPS && a.2 == b.2,
            "{what}, query {query}: {a:?} against {b:?}"
        );
    }
}

#[test]
fn a_gate_stops_only_the_queries_its_surface_names_wherever_it_stands() {
    use SurfaceRule::{Pass, Stop};
    let static_world = walled();
    let sight_stopping_fence = TextureSurface::Cutout(SeeThroughRules {
        shots: Pass,
        sight: Stop,
    });
    for (surface, shots, sight) in [
        (TextureSurface::Opaque, Stop, Stop),
        (fence(), Pass, Pass),
        (glass(), Stop, Pass),
        (stopping_fence(), Stop, Pass),
        (shot_through_glass(), Pass, Pass),
        (blind_glass(), Stop, Stop),
        (sight_stopping_fence, Pass, Stop),
    ] {
        let movers = gate(surface);
        // The same gate never told what it wears, and no gate at all.
        let solid = [door_slab(GATE, 0.1, 3.0, 2.0)];
        for (pose, poses) in gate_poses() {
            let gated = world(&static_world, &movers, &poses);
            let blocked = world(&static_world, &solid, &poses);
            let open = CombinedCollisionWorld::static_only(&static_world, MovingBody::Player);
            assert_eq!(
                reach(&blocked, StopRule::Shots)[0].2,
                CollisionSource::Mover(GATE)
            );
            for (rule, passes) in [
                (StopRule::Shots, shots == Pass),
                (StopRule::Sight, sight == Pass),
                (StopRule::EveryClass, false),
            ] {
                let what = format!("{surface:?} {pose} {rule:?}");
                let expected = reach(if passes { &open } else { &blocked }, rule);
                assert_same_reach(reach(&gated, rule), expected, &what);
                let beyond = Vec3::X * 7.0;
                assert_eq!(
                    line_of_sight_combined(Vec3::ZERO, beyond, &gated, rule),
                    passes,
                    "{what}, line of sight"
                );
            }
        }
    }
}

#[test]
fn a_body_meets_a_see_through_door_as_it_meets_a_solid_one() {
    for door in [
        gate(fence()),
        gate(glass()),
        [trimmed_door_slab(GATE, 0.1, 3.0, 2.0, fence())],
    ] {
        assert_a_body_meets_it_as_a_solid_door(door);
    }
}

fn assert_a_body_meets_it_as_a_solid_door(gated: [MoverCollider; 1]) {
    let solid = [door_slab(GATE, 0.1, 3.0, 2.0)];
    let body = CollisionCapsule::new(0.4, 0.8).parry();
    for (pose, poses) in gate_poses() {
        let sweep = |movers: &[MoverCollider]| {
            let skin = SKIN_DISTANCE;
            cast_capsule_against_movers(movers, &poses, Vec3::ZERO, &body, Vec3::X, RANGE, skin)
        };
        assert!(sweep(&gated).is_some(), "{pose}: the gate stops a body");
        assert_eq!(sweep(&gated), sweep(&solid), "{pose}: sweep");

        let probe = |movers: &[MoverCollider]| {
            cast_ray_against_movers(movers, &poses, Vec3::ZERO, Vec3::X, RANGE)
        };
        assert!(
            probe(&gated).is_some(),
            "{pose}: the gate stops a body's ray"
        );
        assert_eq!(probe(&gated), probe(&solid), "{pose}: ray");

        // Standing in the gate, and just inside its leading face.
        let hull = poses.0[&GATE].position + Vec3::Y * 1.5;
        for at in [hull, hull - Vec3::X * 0.3] {
            let push = |movers: &[MoverCollider]| {
                (
                    deepest_mover_penetration(movers, &poses, at, &body),
                    deepest_mover_push_penetration(movers, &poses, at, &body),
                    point_inside_mover(movers, &poses, at),
                )
            };
            assert!(push(&gated).0.is_some(), "{pose}: overlaps at {at}");
            assert_eq!(push(&gated), push(&solid), "{pose}: overlap at {at}");
        }
    }
}

#[test]
fn a_glass_panel_passes_sight_and_its_opaque_frame_stops_it() {
    const STEEL: u32 = 0;
    const PANE: u32 = 1;
    let surface_of = |texture| match texture {
        PANE => glass(),
        _ => TextureSurface::Opaque,
    };
    // A sill to 1 m, and the pane from there to 2 m.
    let door = boxes(&[
        (Vec3::new(-0.1, 0.0, -2.0), Vec3::new(0.1, 1.0, 2.0)),
        (Vec3::new(-0.1, 1.0, -2.0), Vec3::new(0.1, 2.0, 2.0)),
    ])
    .with_face_surfaces(&box_faces(&[[STEEL; 6], [PANE; 6]]), surface_of);
    let movers = [door];
    let static_world = CollisionWorld::new();
    for lift in [0.0, 0.7] {
        let poses = DoorPoses::default().place(GATE, Vec3::new(4.0, lift, 0.0), Quat::IDENTITY);
        let gated = world(&static_world, &movers, &poses);
        for (height, sight) in [(0.5, false), (1.5, true)] {
            let eye = Vec3::Y * (height + lift);
            let clear = |rule| line_of_sight_combined(eye, eye + Vec3::X * 8.0, &gated, rule);
            assert_eq!(clear(StopRule::Sight), sight, "{height} up, lifted {lift}");
            assert!(!clear(StopRule::Shots), "{height} up, lifted {lift}");
        }
    }
}

#[test]
fn a_stopping_brush_flush_behind_a_passed_one_stops_the_shot() {
    let steel = (Vec3::new(0.0, 0.0, -2.0), Vec3::new(0.1, 3.0, 2.0));
    let grate = (Vec3::new(-0.1, 0.0, -2.0), Vec3::new(0.0, 3.0, 2.0));
    let grate_on_steel = [boxes(&[grate, steel])
        .with_face_surfaces(&box_faces(&[[1; 6], [0; 6]]), |texture| {
            [TextureSurface::Opaque, fence()][texture as usize]
        })];
    let steel_alone = [boxes(&[steel])];
    let static_world = walled();
    for (pose, poses) in gate_poses() {
        let through = reach(
            &world(&static_world, &grate_on_steel, &poses),
            StopRule::Shots,
        );
        let bare = reach(&world(&static_world, &steel_alone, &poses), StopRule::Shots);
        assert_eq!(bare[0].2, CollisionSource::Mover(GATE), "{pose}");
        assert_same_reach(through, bare, pose);
    }
}

#[test]
fn each_triangle_knows_whether_every_side_of_its_brush_stops_shots() {
    let surfaces = [TextureSurface::Opaque, fence(), glass()];
    let at = |x: f32| (Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 1.0, 1.0));
    let mover = boxes(&[at(0.0), at(2.0), at(4.0), at(6.0)]);
    // One brush with a single fence side, a glass one, an opaque one, and a
    // last brush no face describes.
    let faces = box_faces(&[[0, 0, 1, 0, 0, 0], [2; 6], [0; 6]]);
    let mover = mover.with_face_surfaces(&faces, |texture| surfaces[texture as usize]);
    let stops: Vec<bool> = (0..50)
        .map(|triangle| mover.brush_stops_shots(triangle))
        .collect();
    assert_eq!(
        stops[..12],
        [false; 12],
        "one passing side lets the brush pass"
    );
    assert_eq!(stops[12..], [true; 38]);

    // The fence side alone passes a shot.
    let mesh = &mover.local_mesh;
    let shots = mover.passes.stopping_mesh(mesh, StopRule::Shots);
    assert!(shots.is_some());
    let side_on = |ray: Ray| {
        shots
            .as_ref()
            .and_then(|mesh| mesh.cast_ray(&Pose::IDENTITY, &ray, RANGE))
            .map(|hit| hit.time_of_impact)
    };
    // The third side of a box is its foot.
    let up = side_on(Ray::new(Vec3::new(0.5, -1.0, 0.4), Vec3::Y));
    assert!((up.expect("the lid stops it") - 2.0).abs() < EPS, "{up:?}");
    let down = side_on(Ray::new(Vec3::new(0.5, 2.0, 0.4), Vec3::NEG_Y));
    assert!(
        (down.expect("the lid stops it") - 1.0).abs() < EPS,
        "{down:?}"
    );
}

#[test]
fn a_mover_nothing_passes_keeps_the_plain_mesh_query() {
    let filters = |[mover]: [MoverCollider; 1]| {
        RULES.map(|rule| {
            mover
                .passes
                .stopping_mesh(&mover.local_mesh, rule)
                .is_some()
        })
    };
    assert_eq!(filters([door_slab(GATE, 0.1, 3.0, 2.0)]), [false; 3]);
    assert_eq!(filters(gate(TextureSurface::Opaque)), [false; 3]);
    assert_eq!(filters(gate(glass())), [false, false, true]);
    assert_eq!(filters(gate(fence())), [false, true, true]);
}

#[test]
fn a_world_reports_when_a_mover_surface_stops_only_one_of_shots_and_sight() {
    let plain_level = walled();
    let glazed_level = SurfacedLevel::default()
        .with_pane(Vec3::X, WALL, 0.1, glass())
        .build();
    let poses = DoorPoses::default();
    let differ = |level: &CollisionWorld, movers: &[MoverCollider]| {
        world(level, movers, &poses).shots_and_sight_differ()
    };
    for (surface, expected) in [
        (TextureSurface::Opaque, false),
        (fence(), false),
        (shot_through_glass(), false),
        (blind_glass(), false),
        (glass(), true),
        (stopping_fence(), true),
    ] {
        assert_eq!(
            differ(&plain_level, &gate(surface)),
            expected,
            "{surface:?} on a mover alone"
        );
        assert!(
            differ(&glazed_level, &gate(surface)),
            "{surface:?} on a mover beside static glass"
        );
    }
    assert!(!differ(&plain_level, &[]));
    // One glass panel among opaque and cutout ones, on the last of two movers.
    let movers = [
        door_slab(GATE + 1, 0.1, 3.0, 2.0),
        panelled_door(GATE, 0.1, 3.0),
    ];
    assert!(differ(&plain_level, &movers));
}

#[test]
fn a_movers_shot_rule_list_is_what_its_collider_casts_against() {
    let surfaces = [TextureSurface::Opaque, fence(), glass(), blind_glass()];
    let surface_of = |texture: u32| surfaces[texture as usize];
    let at = |x: f32| (Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 1.0, 1.0));
    let mover = boxes(&[at(0.0), at(2.0), at(4.0)]);
    // Only the first two brushes are described.
    let faces = box_faces(&[[0, 1, 2, 3, 1, 0], [1; 6]]);
    let indices = mover.local_mesh.indices().as_flattened().to_vec();
    let listed = mover_shots_pass_by_triangle(&indices, &faces, surface_of);

    let mover = mover.with_face_surfaces(&faces, surface_of);
    let shots = mover
        .passes
        .stopping_mesh(&mover.local_mesh, StopRule::Shots)
        .expect("a fence passes shots");
    // The mesh the collider casts against holds the triangles shots stop at.
    let stopping: Vec<[u32; 3]> = shots.indices().copied().collect();
    let expected: Vec<[u32; 3]> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&listed)
        .filter(|&(_, &passes)| !passes)
        .map(|(triangle, _)| *triangle)
        .collect();
    assert_eq!(listed.len(), 36);
    assert_eq!(listed.iter().filter(|&&passes| passes).count(), 16);
    assert_eq!(stopping, expected);
}

#[test]
fn queries_past_a_cutout_gate_do_not_allocate() {
    use postretro_sim::alloc_probe::AllocSnapshot;

    let static_world = walled();
    let movers = gate(fence());
    let (_, poses) = gate_poses().into_iter().last().unwrap();
    let gated = world(&static_world, &movers, &poses);
    let query = || {
        let hit =
            cast_sphere_exact_combined(&gated, Vec3::ZERO, 0.1, Vec3::X, RANGE, StopRule::Shots);
        let sees = line_of_sight_combined(Vec3::ZERO, Vec3::X * 7.0, &gated, StopRule::Sight);
        usize::from(hit.is_some_and(|hit| !hit.is_mover())) + usize::from(sees)
    };
    // Warm any lazily built parry state before arming.
    assert_eq!(query(), 2);

    let snapshot = AllocSnapshot::arm();
    let found: usize = (0..32).map(|_| query()).sum();
    let allocs = snapshot.allocs_since();
    assert_eq!(found, 64);
    assert_eq!(allocs, 0, "queries allocated {allocs} times");
}
