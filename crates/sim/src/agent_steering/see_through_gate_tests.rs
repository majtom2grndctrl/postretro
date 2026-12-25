// A door of any surface gates its nav links and stops the agent at it, whatever shots do there.
// See: context/lib/build_pipeline.md §Navigation bake · context/lib/entity_model.md §7c

use postretro_level_format::kinematic_geometry::KinematicFaceMeta;

use super::*;
use crate::collision::StopRule;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::collision::test_surfaces::{TextureSurface, fence, glass};

/// [`closed_door`] with `surface` on the door's one face.
fn closed_door_of(surface: TextureSurface) -> Rig {
    let mut rig = closed_door();
    let face = KinematicFaceMeta {
        leaf_index: 0,
        texture_index: 0,
        source_brush: 0,
    };
    rig.colliders = vec![leaf().with_face_surfaces(&[face], |_| surface)];
    rig
}

#[test]
fn a_closed_see_through_door_gates_its_links_and_an_open_one_does_not() {
    for (surface, shots) in [(fence(), true), (glass(), false)] {
        let mut rig = closed_door_of(surface);
        rig.tick();
        assert!(!rig.routed(WEST, EAST), "{surface:?}");
        assert!(!rig.routed(EAST, WEST), "{surface:?}");
        let world =
            CombinedCollisionWorld::new(&rig.world, &rig.colliders, &rig.movers, MovingBody::Npc);
        assert_eq!(
            line_of_sight_combined(WEST, EAST, &world, StopRule::Shots),
            shots,
            "{surface:?}: the door still answers shots by its surface"
        );

        rig.command(MoverCommand::Start);
        for _ in 0..80 {
            rig.tick();
        }
        assert!(rig.routed(WEST, EAST), "{surface:?}: open");
    }
}

#[test]
fn an_agent_walking_at_a_closed_see_through_door_stops_at_it() {
    for surface in [fence(), glass()] {
        let mut rig = closed_door_of(surface);
        // An ungated graph sends the agent straight at the door.
        rig.graph = NavGraph::from_section(&section(false));
        crate::nav::install_mover_records(&mut rig.graph, &rig.registry, &mut rig.movers);
        let id = rig.agent(Vec3::new(8.0, REST_Y, 5.0), Some(EAST));
        let mut nearest = f32::MIN;
        for _ in 0..180 {
            rig.tick();
            nearest = nearest.max(rig.position(id).x);
        }
        assert!(nearest > 9.0, "{surface:?}: it walked to the door");
        assert!(
            nearest < CLOSED.x - RADIUS + SKIN_DISTANCE,
            "{surface:?}: the door stops it, not {nearest}"
        );
    }
}
