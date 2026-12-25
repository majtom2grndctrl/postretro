// Blocking volumes against the queries that carry a body, and the ones that do not.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use parry3d::shape::Capsule as ParryCapsule;

use super::moving::{CollisionSource, CombinedCollisionWorld};
use super::shot_queries::{cast_sphere_exact_combined, line_of_sight_combined};
use super::test_volumes::{box_brush, volume, volume_box};
use super::*;
use postretro_level_format::blocking_volumes::BlockedBodies;

/// A thin barrier across +X at x = 3, on an empty level.
fn barrier(blocks: BlockedBodies) -> CollisionWorld {
    CollisionWorld::new().with_blocking_volumes_for_test(&[volume_box(
        blocks,
        Vec3::new(3.0, 0.0, -5.0),
        Vec3::new(3.1, 4.0, 5.0),
    )])
}

const START: Vec3 = Vec3::new(0.0, 1.0, 0.0);

#[test]
fn a_volume_stops_the_kinds_it_names_and_no_other() {
    let capsule = ParryCapsule::new_y(0.5, 0.4);
    for (blocks, stopped) in [
        (
            BlockedBodies::EVERYONE,
            vec![MovingBody::Player, MovingBody::Npc],
        ),
        (BlockedBodies::PLAYERS, vec![MovingBody::Player]),
        (BlockedBodies::NPCS, vec![MovingBody::Npc]),
    ] {
        let world = barrier(blocks);
        for body in [MovingBody::Player, MovingBody::Npc, MovingBody::Nobody] {
            let combined = CombinedCollisionWorld::static_only(&world, body);
            let sweep = combined.cast_capsule(START, &capsule, Vec3::X, 10.0);
            let ray = combined.cast_ray(START, Vec3::X, 10.0);
            let inside = Vec3::new(3.05, 1.0, 0.0);
            let shape = CollisionCapsule::new(0.4, 0.5);
            let stops = stopped.contains(&body);
            assert_eq!(sweep.is_some(), stops, "{blocks:?} sweep for {body:?}");
            assert_eq!(ray.is_some(), stops, "{blocks:?} ray for {body:?}");
            assert_eq!(world.walls(body).contains(inside), stops);
            assert_eq!(
                world
                    .walls(body)
                    .overlap(inside, shape)
                    .map(|hit| hit.surface),
                stops.then_some(OverlapSurface::BlockingVolume),
            );
            if let Some(hit) = sweep {
                assert_eq!(hit.source(), CollisionSource::Volume);
                assert!((hit.time_of_impact - (3.0 - 0.4 - SKIN_DISTANCE)).abs() < 1.0e-4);
                assert!((hit.normal - Vec3::NEG_X).length() < 1.0e-3);
            }
        }
    }
}

#[test]
fn shots_and_sight_pass_a_volume_whatever_world_they_are_handed() {
    let world = barrier(BlockedBodies::EVERYONE);
    // Even a world built for a player's body: these queries serve none.
    let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
    assert!(cast_ray(&world, START, Vec3::X, 10.0).is_none());
    for rule in [StopRule::EveryClass, StopRule::Shots, StopRule::Sight] {
        for radius in [0.0, 0.2] {
            let hit = cast_sphere_exact_combined(&combined, START, radius, Vec3::X, 10.0, rule);
            assert!(hit.is_none(), "{rule:?}");
        }
        let far = START + Vec3::X * 9.0;
        assert!(
            line_of_sight_combined(START, far, &combined, rule),
            "{rule:?}"
        );
    }
}

#[test]
fn a_volume_flush_with_a_drawn_surface_leaves_the_drawn_one_in_charge() {
    // Drawn floor at y = 0; a volume below it shares the plane.
    let floor = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-9.0, 0.0, -9.0),
            Vec3::new(9.0, 0.0, -9.0),
            Vec3::new(9.0, 0.0, 9.0),
            Vec3::new(-9.0, 0.0, 9.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    );
    // A hair proud of the floor, as two roundings of one plane can leave it.
    let proud = 2.0e-5;
    let world = floor.with_blocking_volumes_for_test(&[volume_box(
        BlockedBodies::EVERYONE,
        Vec3::new(-4.0, -1.0, -4.0),
        Vec3::new(4.0, proud, 4.0),
    )]);
    let combined = CombinedCollisionWorld::static_only(&world, MovingBody::Player);
    let hit = combined
        .cast_ray(START, Vec3::NEG_Y, 5.0)
        .expect("the floor");
    assert_eq!(hit.source(), CollisionSource::Static);
    let hit = combined
        .cast_capsule(START, &ParryCapsule::new_y(0.3, 0.4), Vec3::NEG_Y, 5.0)
        .expect("the floor");
    assert_eq!(hit.source(), CollisionSource::Static);
}

#[test]
fn a_level_without_volumes_for_a_kind_builds_no_shape_for_it() {
    let none = CollisionWorld::new().with_blocking_volumes_for_test(&[]);
    assert!(!none.has_volumes_for_test(MovingBody::Player));
    assert!(!none.has_volumes_for_test(MovingBody::Npc));
    let players = barrier(BlockedBodies::PLAYERS);
    assert!(players.has_volumes_for_test(MovingBody::Player));
    assert!(!players.has_volumes_for_test(MovingBody::Npc));
}

#[test]
fn a_brush_that_encloses_nothing_is_refused_and_named() {
    let mut hollow = box_brush(Vec3::ZERO, Vec3::ONE);
    hollow.planes[0].distance = -1.0;
    let records = [
        volume_box(BlockedBodies::EVERYONE, Vec3::ZERO, Vec3::ONE),
        volume(
            BlockedBodies::NPCS,
            vec![box_brush(Vec3::ZERO, Vec3::ONE), hollow],
        ),
    ];
    let error = blocking::BlockingVolumes::from_records(&records).unwrap_err();
    assert_eq!(
        error,
        CollisionMeshError::HollowVolume {
            volume: 1,
            brush: 1
        }
    );
}
