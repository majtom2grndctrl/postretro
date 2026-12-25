// Combat slots and blocking volumes: a slot stands clear of every volume that
// stops enemies, and never on one.
// See: context/lib/entity_model.md §7 (Blocking Volumes), §7c

use glam::Vec3;
use postretro_level_format::blocking_volumes::BlockedBodies;

use super::tests::{REST_Y, floor_world, open_nav_graph, query_with};
use super::*;
use crate::collision::test_volumes::volume_box;

/// Slots round a target at (5, 5) with a volume of `top` height over the ones
/// to its west.
fn slots(volume: Option<(BlockedBodies, f32)>) -> Vec<Vec3> {
    let world = match volume {
        None => floor_world(),
        Some((blocks, top)) => floor_world().with_blocking_volumes_for_test(&[volume_box(
            blocks,
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(4.0, top, 8.0),
        )]),
    };
    let nav_graph = open_nav_graph();
    let query = query_with(
        1,
        &nav_graph,
        &world,
        Vec3::new(1.0, REST_Y, 5.0),
        Vec3::new(5.0, REST_Y, 5.0),
        None,
        &[],
    );
    combat_candidates(&query)
        .into_iter()
        .map(|candidate| candidate.position)
        .collect()
}

#[test]
fn no_combat_slot_stands_in_or_on_a_volume_that_stops_enemies() {
    let open = slots(None);
    assert!(open.iter().any(|slot| slot.x < 4.0), "control: {open:?}");
    // One low enough to step onto, and one taller than an enemy.
    for top in [0.2, 3.0] {
        for blocks in [BlockedBodies::EVERYONE, BlockedBodies::NPCS] {
            let slots = slots(Some((blocks, top)));
            assert!(!slots.is_empty(), "{blocks:?}, top {top}: the east is free");
            for slot in slots {
                assert!(
                    slot.x > 4.0 && (slot.y - REST_Y).abs() < 1.0e-3,
                    "{blocks:?}, top {top}: a slot at {slot:?}"
                );
            }
        }
        assert_eq!(slots(Some((BlockedBodies::PLAYERS, top))), open);
    }
}
