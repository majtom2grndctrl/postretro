// Which mover brushes hold a shot that starts inside them, how it gets out, and what it meets on the way.
// See: context/lib/entity_model.md §Components (Splash), §7c · context/lib/testing_guide.md §3

use glam::Quat;
use postretro_entities::Transform;

use super::*;
use crate::collision::moving::point_inside_mover;
use crate::collision::test_movers::{
    BoxBrush, DoorPoses, boxed_mover, door_slab, panelled_door, surfaced_door_slab, trimmed,
    trimmed_door_slab,
};
use crate::collision::test_surfaces::{
    SurfacedLevel, TextureSurface, blind_glass, fence, glass, shot_through_glass, stopping_fence,
};
use crate::collision::{CollisionWorld, MovingBody};

const DOOR: u32 = 3;
const RANGE: f32 = 20.0;
/// GJK leaves a ball's contact this close to the exact distance.
const EPS: f32 = 1.0e-3;

/// A door shut across +X at x = 4, part-way up, and part-way up and turned.
fn door_poses() -> [(&'static str, Transform); 3] {
    let shut = Vec3::new(4.0, -1.5, 0.0);
    let turned = Quat::from_rotation_y(35.0_f32.to_radians());
    [
        ("shut", shut, Quat::IDENTITY),
        ("rising", shut + Vec3::Y * 1.1, Quat::IDENTITY),
        ("rising and swinging", shut + Vec3::Y * 0.7, turned),
    ]
    .map(|(name, position, rotation)| {
        let transform = Transform {
            position,
            rotation,
            scale: Vec3::ONE,
        };
        (name, transform)
    })
}

fn placed(transform: Transform) -> DoorPoses {
    DoorPoses::default().place(DOOR, transform.position, transform.rotation)
}

fn at(transform: Transform, local: Vec3) -> Vec3 {
    transform.position + transform.rotation * local
}

fn world<'a>(
    static_world: &'a CollisionWorld,
    movers: &'a [MoverCollider],
    poses: &'a DoorPoses,
) -> CombinedCollisionWorld<'a> {
    CombinedCollisionWorld::new(static_world, movers, poses, MovingBody::Nobody)
}

#[test]
fn only_a_brush_shots_stop_at_on_every_side_encloses_one() {
    let slab = |surface| surfaced_door_slab(DOOR, 0.3, 3.0, 2.0, surface);
    let gate = |surface| trimmed_door_slab(DOOR, 0.3, 3.0, 2.0, surface);
    let static_world = CollisionWorld::new();
    for (door, encloses, what) in [
        (door_slab(DOOR, 0.3, 3.0, 2.0), true, "an undressed door"),
        (slab(TextureSurface::Opaque), true, "opaque"),
        (slab(glass()), true, "glass"),
        (slab(blind_glass()), true, "glass that stops sight"),
        (slab(stopping_fence()), true, "a fence that stops shots"),
        (gate(glass()), true, "glass with opaque edges"),
        (slab(fence()), false, "a fence"),
        (slab(shot_through_glass()), false, "glass that passes shots"),
        (gate(fence()), false, "a fence with opaque edges"),
    ] {
        let movers = [door];
        for (pose, transform) in door_poses() {
            let poses = placed(transform);
            let world = world(&static_world, &movers, &poses);
            let inside = at(transform, Vec3::new(0.1, 1.5, 0.4));
            assert_eq!(
                mover_enclosing_point(&world, inside),
                encloses.then_some(DOOR),
                "{what}, {pose}"
            );
            assert!(
                point_inside_mover(&movers, &poses, inside),
                "{what}, {pose}: a body is inside it whatever it wears"
            );
            let outside = at(transform, Vec3::new(0.5, 1.5, 0.4));
            assert_eq!(
                mover_enclosing_point(&world, outside),
                None,
                "{what}, {pose}"
            );
        }
    }
}

#[test]
fn a_door_shots_stop_at_encloses_exactly_what_its_hull_does() {
    let static_world = CollisionWorld::new();
    let brush = |min, max, broad| BoxBrush {
        min,
        max,
        sides: trimmed(broad),
    };
    // Two overlapping brushes and one apart, so the hull is no single box.
    let glazed = [
        brush(
            Vec3::new(-0.3, 0.0, -2.0),
            Vec3::new(0.3, 2.0, 0.0),
            glass(),
        ),
        brush(
            Vec3::new(-0.1, 1.0, -0.5),
            Vec3::new(0.9, 3.0, 1.0),
            glass(),
        ),
        brush(Vec3::new(1.5, 0.0, -0.5), Vec3::new(2.0, 1.0, 0.5), glass()),
    ];
    // The same door with a gate over all of it, which must add nothing.
    let mut gated = glazed.to_vec();
    gated.push(brush(
        Vec3::new(-1.0, -1.0, -3.0),
        Vec3::new(3.0, 4.0, 3.0),
        fence(),
    ));
    let movers = [boxed_mover(DOOR, &glazed)];
    let gated = [boxed_mover(DOOR, &gated)];
    for (pose, transform) in door_poses() {
        let poses = placed(transform);
        let bare = world(&static_world, &movers, &poses);
        let gated = world(&static_world, &gated, &poses);
        let mut enclosed = 0;
        for step in 0..1000 {
            let along = |stride: i32| (step / stride % 10) as f32;
            // Off every face of the brushes.
            let local = Vec3::new(
                -0.47 + 0.27 * along(1),
                -0.13 + 0.37 * along(10),
                -2.21 + 0.37 * along(100),
            );
            let point = at(transform, local);
            let inside = point_inside_mover(&movers, &poses, point);
            enclosed += usize::from(inside);
            for (world, door) in [(&bare, "bare"), (&gated, "gated")] {
                assert_eq!(
                    mover_enclosing_point(world, point).is_some(),
                    inside,
                    "{pose}, {door}: {local}"
                );
            }
        }
        assert!(enclosed > 50, "{pose}: the grid samples the hull");
    }
}

#[test]
fn a_panelled_door_encloses_by_the_brush_at_the_point() {
    let static_world = CollisionWorld::new();
    let movers = [panelled_door(DOOR, 0.3, 3.0)];
    for (pose, transform) in door_poses() {
        let poses = placed(transform);
        let world = world(&static_world, &movers, &poses);
        for (z, encloses, brush) in [
            (0.0, true, "post"),
            (0.45, true, "post beside the cutout"),
            (0.55, false, "cutout beside the post"),
            (1.25, false, "cutout panel"),
            (-1.25, true, "glass panel"),
        ] {
            let point = at(transform, Vec3::new(0.0, 1.5, z));
            assert_eq!(
                mover_enclosing_point(&world, point),
                encloses.then_some(DOOR),
                "{pose}: {brush}"
            );
        }
    }
}

#[test]
fn one_door_answers_shots_and_sight_by_the_brush_they_meet() {
    let static_world = CollisionWorld::new();
    let movers = [panelled_door(DOOR, 0.3, 3.0)];
    for (pose, transform) in door_poses() {
        let poses = placed(transform);
        let world = world(&static_world, &movers, &poses);
        for (z, shots, sight, brush) in [
            (0.0, false, false, "post"),
            (1.25, true, true, "cutout panel"),
            (-1.25, false, true, "glass panel"),
        ] {
            let eye = at(transform, Vec3::new(-3.0, 1.5, z));
            let aim = at(transform, Vec3::new(3.0, 1.5, z));
            for (rule, clear) in [(StopRule::Shots, shots), (StopRule::Sight, sight)] {
                assert_eq!(
                    line_of_sight_combined(eye, aim, &world, rule),
                    clear,
                    "{pose}: {brush}, {rule:?}"
                );
            }
        }
    }
}

#[test]
fn the_way_out_of_a_brush_ignores_the_sides_of_one_shots_pass() {
    let static_world = CollisionWorld::new();
    // Every side opaque but the top, which a level ray never meets.
    let mut grate = [TextureSurface::Opaque; 6];
    grate[3] = fence();
    let steel = BoxBrush {
        min: Vec3::new(-0.7, 0.0, -2.0),
        max: Vec3::new(0.7, 3.0, 2.0),
        sides: [TextureSurface::Opaque; 6],
    };
    let bar = |x0, x1| BoxBrush {
        min: Vec3::new(x0, 0.5, -1.0),
        max: Vec3::new(x1, 2.5, 1.0),
        sides: grate,
    };
    // One bar sunk in the steel, one laid on its -X face.
    let movers = [boxed_mover(
        DOOR,
        &[bar(-0.4, -0.2), steel, bar(-1.0, -0.7)],
    )];
    for (pose, transform) in door_poses() {
        let poses = placed(transform);
        let world = world(&static_world, &movers, &poses);
        let back = transform.rotation * Vec3::NEG_X;
        let distance = |x| {
            mover_surface_distance(
                &world,
                DOOR,
                at(transform, Vec3::new(x, 1.5, 0.0)),
                back,
                5.0,
            )
        };
        let out = distance(0.0).expect("the steel has a way out");
        assert!((out - 0.7).abs() < EPS, "{pose}: {out}");
        let outside = at(transform, Vec3::new(-0.71, 1.5, 0.0));
        assert_eq!(
            mover_enclosing_point(&world, outside),
            None,
            "{pose}: the bar on the steel holds nothing"
        );
        assert_eq!(distance(-0.71), None, "{pose}: nor has it a way out");
    }
}

#[test]
fn the_way_out_crosses_each_stopping_brush_of_a_mixed_mover() {
    let static_world = CollisionWorld::new();
    let brush = |x0, x1, surface| BoxBrush {
        min: Vec3::new(x0, 0.0, -2.0),
        max: Vec3::new(x1, 3.0, 2.0),
        sides: trimmed(surface),
    };
    // Fence, glass and steel, face to face along +X.
    let movers = [boxed_mover(
        DOOR,
        &[
            brush(-0.5, 0.0, fence()),
            brush(0.0, 0.5, glass()),
            brush(0.5, 1.0, TextureSurface::Opaque),
        ],
    )];
    for (pose, transform) in door_poses() {
        let poses = placed(transform);
        let world = world(&static_world, &movers, &poses);
        let back = transform.rotation * Vec3::NEG_X;
        let out_from = |x| {
            let origin = at(transform, Vec3::new(x, 1.5, 0.0));
            mover_enclosing_point(&world, origin)
                .and_then(|mover| mover_surface_distance(&world, mover, origin, back, 5.0))
        };
        for (x, exit) in [(0.75, Some(0.25)), (0.49, Some(0.49)), (-0.01, None)] {
            let found = out_from(x);
            assert_eq!(found.is_some(), exit.is_some(), "{pose}: from {x}");
            if let (Some(found), Some(exit)) = (found, exit) {
                assert!((found - exit).abs() < EPS, "{pose}: from {x}, {found}");
            }
        }
    }
}

/// How far a sphere of `radius` gets from `origin` along `dir`.
fn reach(world: &CombinedCollisionWorld<'_>, origin: Vec3, radius: f32, dir: Vec3) -> Option<f32> {
    cast_sphere_exact_combined(world, origin, radius, dir, RANGE, StopRule::Shots)
        .map(|hit| hit.time_of_impact)
}

#[test]
fn a_shot_meets_a_trimmed_gate_as_the_same_brush_in_the_level() {
    const FOOT: Vec3 = Vec3::new(4.0, -1.5, 0.0);
    let half = Vec3::new(0.2, 0.0, 2.0);
    let level = SurfacedLevel::default()
        .with_sided_box(FOOT - half, FOOT + half + Vec3::Y * 3.0, trimmed(fence()))
        .build();
    let empty = CollisionWorld::new();
    let movers = [trimmed_door_slab(DOOR, half.x, 3.0, half.z, fence())];
    let poses = DoorPoses::default().place(DOOR, FOOT, Quat::IDENTITY);
    let gated = world(&empty, &movers, &poses);
    let fenced = CombinedCollisionWorld::static_only(&level, MovingBody::Nobody);

    // Square through the middle, then steeply enough to meet the edge at
    // z = 2 from within; before the gate, inside it, and beyond.
    let slant = Vec3::new(1.0, 0.0, 4.0).normalize();
    for radius in [0.0, 0.05, 0.5] {
        for step in 0..=32 {
            let back = 0.25 * step as f32 - 4.0;
            let square = Vec3::new(4.0 - back, 0.0, 0.0);
            assert_eq!(
                reach(&gated, square, radius, Vec3::X),
                None,
                "radius {radius} from {square}: nothing in the way"
            );
            assert_eq!(reach(&fenced, square, radius, Vec3::X), None);
        }
        for step in 1..=16 {
            // The line meets the edge at (4, 0, 2), half-way through the gate.
            let back = 0.2 * step as f32;
            let origin = Vec3::new(4.0, 0.0, 2.0) - slant * (back + 2.0 * radius);
            assert_eq!(mover_enclosing_point(&gated, origin), None);
            let struck = reach(&gated, origin, radius, slant);
            let beside = reach(&fenced, origin, radius, slant);
            let what = format!("radius {radius} from {origin}: {struck:?} against {beside:?}");
            assert!(struck.is_some(), "{what}");
            let (struck, beside) = (struck.unwrap_or(RANGE), beside.unwrap_or(RANGE));
            assert!((struck - beside).abs() < EPS, "{what}");
            if radius == 0.0 {
                assert!((struck - back).abs() < EPS, "{what}: the edge from within");
            }
        }
    }
}

#[test]
fn enclosure_queries_on_a_mixed_door_do_not_allocate() {
    use postretro_sim::alloc_probe::AllocSnapshot;

    let static_world = CollisionWorld::new();
    let movers = [panelled_door(DOOR, 0.3, 3.0)];
    let (_, transform) = door_poses()[2];
    let poses = placed(transform);
    let world = world(&static_world, &movers, &poses);
    let [post, panel] = [0.0, 1.25].map(|z| at(transform, Vec3::new(0.0, 1.5, z)));
    let query = || {
        let enclosed = [post, panel].map(|point| mover_enclosing_point(&world, point).is_some());
        let out = mover_surface_distance(&world, DOOR, post, Vec3::NEG_X, 5.0);
        enclosed.into_iter().filter(|enclosed| *enclosed).count() + usize::from(out.is_some())
    };
    // Warm any lazily built parry state before arming.
    assert_eq!(query(), 2);

    let snapshot = AllocSnapshot::arm();
    let found: usize = (0..32).map(|_| query()).sum();
    let allocs = snapshot.allocs_since();
    assert_eq!(found, 64);
    assert_eq!(allocs, 0, "queries allocated {allocs} times");
}
