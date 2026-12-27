use glam::Quat;

use super::*;
use crate::collision::MovingBody;
use crate::collision::struck_mover::struck_mover;
use crate::collision::surfaces::SurfaceTable;
use crate::collision::test_movers::{
    BoxBrush, DoorPoses, boxed_mover, surfaced_door_slab, textured_door_slab,
};
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence, glass};

fn still(level: &CollisionWorld) -> CombinedCollisionWorld<'_> {
    CombinedCollisionWorld::static_only(level, MovingBody::Nobody)
}

/// A floor at y = 0 split at x = 0: `brick` on the left, `metal` on the right.
fn split_floor() -> CollisionWorld {
    let corner = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    CollisionWorld::from_textured_triangles_for_test(
        vec![
            corner(-4.0, -4.0),
            corner(0.0, -4.0),
            corner(0.0, 4.0),
            corner(-4.0, 4.0),
            corner(4.0, -4.0),
            corner(4.0, 4.0),
        ],
        vec![[0, 2, 1], [0, 3, 2], [1, 5, 4], [1, 2, 5]],
        vec![0, 0, 1, u16::MAX],
        vec!["brick_01".to_string(), "metal_02".to_string()],
    )
}

fn named(world: &CollisionWorld, texture: Option<u16>) -> Option<&str> {
    texture.and_then(|texture| world.texture_name(texture))
}

#[test]
fn a_contact_names_the_texture_under_it() {
    let world = split_floor();
    let at =
        |x: f32, radius: f32| contact_texture(&world, Vec3::new(x, radius, -1.0), radius, Vec3::Y);
    assert_eq!(named(&world, at(-1.0, 0.0)), Some("brick_01"));
    assert_eq!(named(&world, at(2.0, 0.0)), Some("metal_02"));
    // A projectile's contact is its centre.
    assert_eq!(named(&world, at(-1.0, 0.25)), Some("brick_01"));
}

#[test]
fn a_contact_with_no_texture_no_normal_or_no_surface_names_none() {
    let world = split_floor();
    let untextured = Vec3::new(1.0, 0.0, 3.0);
    assert_eq!(contact_texture(&world, untextured, 0.0, Vec3::Y), None);
    let brick = Vec3::new(-1.0, 0.0, -1.0);
    assert_eq!(contact_texture(&world, brick, 0.0, Vec3::ZERO), None);
    assert_eq!(contact_texture(&world, Vec3::Y * 2.0, 0.0, Vec3::Y), None);
}

#[test]
fn a_cast_reports_the_first_surface_that_stops_a_shot() {
    // A fence at 1 passes the particle, glass at 2 stops it.
    let world = SurfacedLevel::default()
        .with_pane(Vec3::X, 1.0, 0.05, fence())
        .with_pane(Vec3::X, 2.0, 0.05, glass())
        .build();
    let hit =
        cast_particle(&still(&world), Vec3::Y, Vec3::Y + Vec3::X * 4.0).expect("glass stops it");
    assert!((hit.distance - 2.0).abs() < 1.0e-4, "{hit:?}");
    assert!((hit.normal - Vec3::NEG_X).length() < 1.0e-4, "{hit:?}");
    assert!(hit.holds);

    assert_eq!(
        cast_particle(&still(&world), Vec3::Y, Vec3::Y + Vec3::X * 1.9),
        None
    );
    assert_eq!(cast_particle(&still(&world), Vec3::Y, Vec3::Y), None);
}

#[test]
fn nothing_rests_on_the_sky() {
    let world = SurfacedLevel::default()
        .with_pane(Vec3::Y, 3.0, 0.1, TextureSurface::Sky)
        .build();
    let hit = cast_particle(&still(&world), Vec3::ZERO, Vec3::Y * 4.0).expect("sky ends the path");
    assert!(!hit.holds);
}

#[test]
fn a_cast_meets_a_mover_at_its_pose_and_nothing_can_stay_on_it() {
    let wall = SurfacedLevel::default()
        .with_pane(Vec3::X, 2.0, 0.05, glass())
        .build();
    let doors = [
        textured_door_slab(4, 0.1, 2.0, 1.0, 3),
        surfaced_door_slab(5, 0.1, 2.0, 1.0, fence()),
    ];
    let across = |door: f32, gate: f32| {
        let poses = DoorPoses::default()
            .place(4, Vec3::new(door, 0.0, 0.0), Quat::IDENTITY)
            .place(5, Vec3::new(gate, 0.0, 0.0), Quat::IDENTITY);
        let world = CombinedCollisionWorld::new(&wall, &doors, &poses, MovingBody::Nobody);
        cast_particle(&world, Vec3::Y, Vec3::Y + Vec3::X * 4.0).expect("it meets one of them")
    };
    // Shots pass a grate, and so does debris.
    let door = across(1.0, 0.5);
    assert!((door.distance - 0.9).abs() < 1.0e-4, "{door:?}");
    assert!((door.normal - Vec3::NEG_X).length() < 1.0e-4, "{door:?}");
    assert_eq!(
        (door.mover, door.texture, door.holds),
        (Some(4), Some(3), false)
    );

    let wall = across(3.0, 0.5);
    assert!((wall.distance - 2.0).abs() < 1.0e-4, "{wall:?}");
    assert_eq!((wall.mover, wall.holds), (None, true));
}

/// Side textures of a [`boxed_mover`], numbered face by face across its brushes.
const FACING_NEG_X: u16 = 4;
const FACING_X: u16 = 5;
const SIDES: u16 = 6;

#[test]
fn a_mover_contact_names_the_face_struck_wherever_the_mover_stood() {
    let level = CollisionWorld::new();
    let gate = [surfaced_door_slab(
        7,
        0.25,
        2.0,
        1.0,
        TextureSurface::Opaque,
    )];
    // Turned a quarter about Y, its +X face looks along -Z.
    let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let foot = Vec3::new(5.0, 0.0, 3.0);
    let poses = DoorPoses::default().place(7, foot, turned);
    let world = CombinedCollisionWorld::new(&level, &gate, &poses, MovingBody::Nobody);
    for (radius, normal, face) in [
        (0.0, Vec3::NEG_Z, FACING_X),
        (0.3, Vec3::NEG_Z, FACING_X),
        (0.0, Vec3::Z, FACING_NEG_X),
    ] {
        let point = foot + Vec3::Y + normal * (0.25 + radius);
        let contact = struck_mover(&world, point, radius, normal).expect("the gate is struck");
        assert_eq!(mover_contact_texture(&gate, &contact, radius), Some(face));
        assert_eq!(mover_contact_texture(&[], &contact, radius), None);
        assert_eq!(contact_texture(&level, point, radius, normal), None);
    }
}

#[test]
fn a_face_shots_pass_and_the_sky_are_no_surface() {
    let brush = |x: f32, side| BoxBrush {
        min: Vec3::new(x, 0.0, -1.0),
        max: Vec3::new(x + 0.005, 2.0, 1.0),
        sides: [side; 6],
    };
    let contact = MoverContact {
        mover_id: 7,
        point: Vec3::Y,
        normal: Vec3::NEG_X,
    };
    // A grate hung just off a plate, struck through the grate.
    let grated = [boxed_mover(
        7,
        &[brush(0.0, fence()), brush(0.01, TextureSurface::Opaque)],
    )];
    assert_eq!(
        mover_contact_texture(&grated, &contact, 0.0),
        Some(SIDES + FACING_NEG_X)
    );
    let sky = [boxed_mover(7, &[brush(0.0, TextureSurface::Sky)])];
    assert_eq!(mover_contact_texture(&sky, &contact, 0.0), None);

    // The same in the level: a grate at 1, a plate a centimetre behind it, and
    // the sky at 2.
    const GRATE: u16 = 0;
    const PLATE: u16 = 1;
    const SKY: u16 = 2;
    let panes = [(1.0, GRATE), (1.01, PLATE), (2.0, SKY)];
    let corners = panes.map(|(x, _)| {
        [(-2.0, -2.0), (-2.0, 2.0), (2.0, 2.0), (2.0, -2.0)].map(|(y, z)| Vec3::new(x, y, z))
    });
    let names = ["fence_01", "metal_01", "sky_01"].map(str::to_owned);
    let mut level = CollisionWorld::from_triangles_for_test(
        corners.concat(),
        (0..3)
            .flat_map(|pane| [[0, 1, 2], [0, 2, 3]].map(|corners| corners.map(|c| c + pane * 4)))
            .collect(),
    );
    level.surfaces = SurfaceTable::for_test(
        panes
            .iter()
            .flat_map(|&(_, texture)| [texture; 2])
            .collect(),
        names.to_vec(),
    )
    .with_texture_surfaces(|texture| match texture {
        GRATE => fence(),
        SKY => TextureSurface::Sky,
        _ => TextureSurface::Opaque,
    });
    let at = |x: f32| contact_texture(&level, Vec3::X * x, 0.0, Vec3::NEG_X);
    assert_eq!((at(1.0), at(2.0)), (Some(PLATE), None));
}
