use super::*;
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence, glass};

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
    let hit = cast_particle(&world, Vec3::Y, Vec3::Y + Vec3::X * 4.0).expect("glass stops it");
    assert!((hit.distance - 2.0).abs() < 1.0e-4, "{hit:?}");
    assert!((hit.normal - Vec3::NEG_X).length() < 1.0e-4, "{hit:?}");
    assert!(hit.holds);

    assert_eq!(
        cast_particle(&world, Vec3::Y, Vec3::Y + Vec3::X * 1.9),
        None
    );
    assert_eq!(cast_particle(&world, Vec3::Y, Vec3::Y), None);
}

#[test]
fn nothing_rests_on_the_sky() {
    let world = SurfacedLevel::default()
        .with_pane(Vec3::Y, 3.0, 0.1, TextureSurface::Sky)
        .build();
    let hit = cast_particle(&world, Vec3::ZERO, Vec3::Y * 4.0).expect("sky ends the path");
    assert!(!hit.holds);
}
