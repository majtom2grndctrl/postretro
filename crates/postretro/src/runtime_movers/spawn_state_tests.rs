// Spawn-state movers against the spawn they describe.
// See: context/lib/boot_sequence.md §3 (Level Install Order)

use glam::Vec3;
use postretro_entities::{EntityRegistry, KinematicMoverComponent, Transform};
use postretro_level_format::geometry::Vertex;
use postretro_level_loader::{KinematicGeometry, LoadedKinematicMover, LoadedKinematicWaypoint};

use super::tests::{mover, single_cell_world};
use super::{ENGINE_AUTO_CLOSE_MS, SpawnStateMovers, spawn_loaded_kinematic_movers};
use crate::collision::moving::MoverPoseSource;
use crate::kinematic_mover::MoverTickStateTable;

/// One door, mover 7: a wall 6 m wide standing through `at`, that moves to
/// `opens_to` at 100 m/s once told to.
pub(crate) fn door(at: Vec3, opens_to: Vec3) -> KinematicGeometry {
    let mut door = mover(0);
    door.origin = at;
    door.path = "closed".into();
    door.speed_mps = 100.0;
    door.wait_ms = 0.0;
    door.start_on_spawn = false;
    door.vertices = [[-3.0, -3.0, 0.0], [3.0, -3.0, 0.0], [0.0, 4.0, 0.0]]
        .into_iter()
        .map(|position| Vertex {
            position,
            ..door.vertices[0]
        })
        .collect();
    door.indices = vec![0, 1, 2];
    KinematicGeometry {
        movers: vec![door],
        waypoints: vec![
            waypoint("closed", "open", at),
            waypoint("open", "", opens_to),
        ],
    }
}

fn waypoint(name: &str, next: &str, origin: Vec3) -> LoadedKinematicWaypoint {
    LoadedKinematicWaypoint {
        name: name.into(),
        next: next.into(),
        origin,
    }
}

/// A platform turning in place, no path to travel.
fn turntable() -> LoadedKinematicMover {
    let mut turntable = mover(1);
    turntable.mover_id = 8;
    turntable.name = "turntable".into();
    turntable.path = "closed".into();
    turntable.spin_axis = Vec3::Y;
    turntable.spin_speed_deg_s = 45.0;
    turntable
}

// The poses and components read off level data are the ones the spawn leaves
// on its entities, a door and a spinning platform alike.
#[test]
fn spawn_state_movers_match_what_the_spawn_installs() {
    let mut geometry = door(Vec3::new(4.0, 1.0, -2.0), Vec3::new(4.0, 9.0, -2.0));
    geometry.movers.push(LoadedKinematicMover {
        origin: Vec3::new(4.0, 1.0, -2.0),
        ..turntable()
    });
    let world = single_cell_world(geometry);
    let resolved = SpawnStateMovers::of_level(&world);
    let mut registry = EntityRegistry::new();
    let spawned =
        spawn_loaded_kinematic_movers(&mut registry, &world, ENGINE_AUTO_CLOSE_MS).unwrap();
    assert_eq!(spawned.len(), 2);
    assert_eq!(resolved.components().len(), 2);
    let mut published = MoverTickStateTable::default();
    resolved.publish(&spawned, &mut published);
    for (component, &entity) in resolved.components().zip(&spawned) {
        assert_eq!(
            registry
                .get_component::<KinematicMoverComponent>(entity)
                .unwrap(),
            component
        );
        let pose = resolved.pose(component.mover_id).expect("a pose per mover");
        assert_eq!(
            *registry.get_component::<Transform>(entity).unwrap(),
            pose.transform
        );
        assert_eq!(pose.linear_velocity, Vec3::ZERO, "nothing has moved yet");
        assert_eq!(
            published.pose(component.mover_id).unwrap().transform,
            pose.transform,
            "the published table answers the same pose"
        );
    }
}

// The spawn takes a level's movers whole or not at all, so one bad mover
// leaves no pose for any.
#[test]
fn spawn_state_movers_are_none_when_the_spawn_refuses_one() {
    let mut geometry = door(Vec3::ZERO, Vec3::Y);
    let mut lost = turntable();
    lost.path = "nowhere".into();
    geometry.movers.push(lost);
    let world = single_cell_world(geometry);
    assert_eq!(SpawnStateMovers::of_level(&world).components().len(), 0);
    assert!(
        spawn_loaded_kinematic_movers(&mut EntityRegistry::new(), &world, ENGINE_AUTO_CLOSE_MS)
            .is_err()
    );
}
