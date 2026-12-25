// Blocking volumes as a level load installs them, with and without drawn geometry.
// See: context/lib/entity_model.md §7 (Blocking Volumes)

use glam::Vec3;
use parry3d::shape::Capsule as ParryCapsule;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};
use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld};
use postretro_render_data::geometry::WorldVertex;

use super::moving::{CollisionSource, CombinedCollisionWorld};
use super::test_volumes::{box_brush, volume, volume_box};
use super::{CollisionMeshError, CollisionWorld, MovingBody};

const START: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const REACH: f32 = 20.0;

/// One open cell, with a drawn floor at y = 0 or no triangles at all.
fn level(drawn_floor: bool, volumes: Vec<BlockingVolumeRecord>) -> LevelWorld {
    let mut level = LevelWorld::new_visibility_only(
        vec![CellData {
            bounds_min: Vec3::splat(-100.0),
            bounds_max: Vec3::splat(100.0),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        }],
        Vec::new(),
        CellLocatorChild::Cell(0),
        Vec::new(),
        Vec::new(),
        false,
    )
    .expect("single-cell fixture is visibility-valid");
    if drawn_floor {
        level.vertices = [[-50.0, -50.0], [50.0, -50.0], [50.0, 50.0], [-50.0, 50.0]]
            .map(|[x, z]| WorldVertex {
                position: [x, 0.0, z],
                base_uv: [0.0; 2],
                normal_oct: [0; 2],
                tangent_packed: [0; 2],
                lightmap_uv: [0; 2],
                lightmap_block: 0,
                animated_block: 0,
            })
            .to_vec();
        level.indices = vec![0, 2, 1, 0, 3, 2];
    }
    level.blocking_volumes = volumes;
    level
}

/// A thin barrier across the way along X.
fn barrier(blocks: BlockedBodies, x: f32) -> BlockingVolumeRecord {
    volume_box(
        blocks,
        Vec3::new(x - 0.05, 0.0, -5.0),
        Vec3::new(x + 0.05, 4.0, 5.0),
    )
}

/// What a body-sized capsule sent along `dir` meets.
fn met(world: &CollisionWorld, body: MovingBody, dir: Vec3) -> Option<(CollisionSource, Vec3)> {
    CombinedCollisionWorld::static_only(world, body)
        .cast_capsule(START, &ParryCapsule::new_y(0.5, 0.4), dir, REACH)
        .map(|hit| (hit.source(), START + dir * hit.time_of_impact))
}

#[test]
fn a_loaded_levels_volumes_stop_the_bodies_they_name_with_and_without_drawn_triangles() {
    for drawn_floor in [false, true] {
        let world = CollisionWorld::from_level(&level(
            drawn_floor,
            vec![
                barrier(BlockedBodies::EVERYONE, -4.0),
                barrier(BlockedBodies::PLAYERS, 4.0),
                barrier(BlockedBodies::NPCS, 8.0),
            ],
        ))
        .expect("the fixture level loads");

        for (body, dir, barrier_x) in [
            (MovingBody::Player, Vec3::NEG_X, Some(-4.0)),
            (MovingBody::Npc, Vec3::NEG_X, Some(-4.0)),
            (MovingBody::Player, Vec3::X, Some(4.0)),
            (MovingBody::Npc, Vec3::X, Some(8.0)),
            (MovingBody::Nobody, Vec3::NEG_X, None),
            (MovingBody::Nobody, Vec3::X, None),
        ] {
            let context = format!("{body:?} toward {dir}, drawn floor {drawn_floor}");
            let stopped = met(&world, body, dir);
            assert_eq!(stopped.is_some(), barrier_x.is_some(), "{context}");
            if let (Some((source, at)), Some(x)) = (stopped, barrier_x) {
                assert_eq!(source, CollisionSource::Volume, "{context}");
                assert!((at.x - x).abs() < 0.6, "{context}: stopped at {at}");
            }
        }
        // The drawn floor is what tells the two loads apart.
        assert_eq!(
            met(&world, MovingBody::Player, Vec3::NEG_Y).map(|(source, _)| source),
            drawn_floor.then_some(CollisionSource::Static),
        );
    }
}

#[test]
fn a_loaded_level_without_volumes_builds_no_volume_shape() {
    for drawn_floor in [false, true] {
        let world = CollisionWorld::from_level(&level(drawn_floor, Vec::new())).unwrap();
        for body in [MovingBody::Player, MovingBody::Npc] {
            assert!(!world.has_volumes_for_test(body));
            assert_eq!(met(&world, body, Vec3::X), None);
        }
    }
}

#[test]
fn a_level_whose_volume_encloses_no_space_fails_to_load_naming_volume_and_brush() {
    let solid = box_brush(Vec3::ZERO, Vec3::ONE);
    let mut hollow = solid.clone();
    hollow.planes[0].distance = -1.0;
    for drawn_floor in [false, true] {
        let error = CollisionWorld::from_level(&level(
            drawn_floor,
            vec![
                barrier(BlockedBodies::PLAYERS, 4.0),
                volume(BlockedBodies::NPCS, vec![solid.clone(), hollow.clone()]),
            ],
        ))
        .expect_err("a hollow volume must fail the load");
        assert_eq!(
            error,
            CollisionMeshError::HollowVolume {
                volume: 1,
                brush: 1
            }
        );
        assert_eq!(
            error.to_string(),
            "blocking volume 1 brush 1 encloses no space"
        );
    }
}
