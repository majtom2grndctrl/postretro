// A combat slot sees its target through a blocking volume and not through a drawn box.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · §7c (Sight sees movers)
use glam::Vec3;

use super::tests::{REST_Y, open_nav_graph, query_with};
use super::*;
use crate::collision::test_drawn::{BoxSpan, drawn_boxes};
use crate::collision::test_volumes::volume_worlds;

#[test]
fn a_slot_keeps_its_sight_through_every_kind_of_volume_and_loses_it_behind_a_drawn_box() {
    let floor: BoxSpan = (Vec3::new(-20.0, -1.0, -20.0), Vec3::new(20.0, 0.0, 20.0));
    // Clear of a body standing in the slot, so only sight can reject it.
    let between: BoxSpan = (Vec3::new(3.95, 0.0, 3.0), Vec3::new(4.05, 4.0, 8.0));
    let nav_graph = open_nav_graph();
    let held_slot = Vec3::new(3.0, REST_Y, 5.0);
    let slot_survives = |world: &CollisionWorld| {
        let mut incumbent = query_with(
            1,
            &nav_graph,
            world,
            held_slot,
            Vec3::new(5.0, REST_Y, 5.0),
            Some(held_slot),
            &[],
        );
        incumbent.scan_challengers = false;
        !combat_candidates(&incumbent).is_empty()
    };
    for (blocks, world) in volume_worlds(between, &[floor]) {
        assert!(slot_survives(&world), "{blocks:?}");
    }
    assert!(!slot_survives(&drawn_boxes(&[floor, between])));
}
