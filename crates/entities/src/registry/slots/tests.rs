//! Reserved slots: they keep the order they were taken in, read as no entity
//! until filled, and go back whole at level unload.
//! See: context/lib/entity_model.md §3

use super::*;

fn at(x: f32) -> Transform {
    Transform {
        position: glam::Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    }
}

fn members(registry: &EntityRegistry) -> Vec<EntityId> {
    registry
        .query_by_component_and_tag(ComponentKind::Transform, Some("member"))
        .map(|(id, _)| id)
        .collect()
}

fn member() -> Vec<String> {
    vec!["member".to_string()]
}

#[test]
fn slots_filled_backwards_hold_the_entities_spawning_forwards_gives() {
    let mut forwards = EntityRegistry::new();
    let spawned: Vec<EntityId> = (0..4)
        .map(|n| forwards.try_spawn(at(n as f32), &member()).unwrap())
        .collect();

    let mut backwards = EntityRegistry::new();
    let slots: Vec<ReservedSlot> = (0..4).map(|_| backwards.reserve_slot().unwrap()).collect();
    for (n, slot) in slots.into_iter().enumerate().rev() {
        let id = backwards.spawn_reserved(slot, at(n as f32), &member());
        assert_eq!(id, spawned[n]);
    }

    assert_eq!(members(&backwards), spawned);
    for id in spawned {
        assert_eq!(
            backwards.get_component::<Transform>(id),
            forwards.get_component::<Transform>(id)
        );
    }
}

#[test]
fn a_reserved_slot_reads_as_no_entity_until_it_is_filled() {
    let mut registry = EntityRegistry::new();
    let before = registry.spawn(at(0.0));
    let slot = registry.reserve_slot().unwrap();
    let after = registry.spawn(at(2.0));
    // The id the slot's entity will have.
    let to_come = EntityId::new(slot.index, slot.generation);
    assert_eq!(to_come.index(), before.index() + 1);
    assert_eq!(after.index(), before.index() + 2, "no spawn takes it");

    assert!(!registry.exists(to_come));
    assert!(registry.get_component::<Transform>(to_come).is_err());
    assert!(registry.get_tags(to_come).is_err());
    assert!(registry.set_component(to_come, at(9.0)).is_err());
    assert!(registry.despawn(to_come).is_err());
    let live: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::Transform)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(live, [before, after]);
    let queried: Vec<EntityId> = registry
        .query_by_component_and_tag(ComponentKind::Transform, None)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(queried, [before, after]);

    assert_eq!(registry.spawn_reserved(slot, at(1.0), &[]), to_come);
    assert!(registry.exists(to_come));
}

// A slot freed by a despawn is reserved before a new one, as a spawn takes it,
// and never under the id that left it.
#[test]
fn a_freed_slot_is_reserved_under_its_next_generation() {
    let mut registry = EntityRegistry::new();
    let gone = registry.spawn(at(0.0));
    registry.despawn(gone).unwrap();
    let slot = registry.reserve_slot().unwrap();
    assert!(!registry.exists(gone));
    let id = registry.spawn_reserved(slot, at(1.0), &[]);
    assert_eq!(id.index(), gone.index());
    assert_ne!(id, gone);
    assert!(!registry.exists(gone));
}

#[test]
fn unload_takes_back_the_slots_nothing_filled() {
    let mut registry = EntityRegistry::new();
    let slots: Vec<ReservedSlot> = (0..4).map(|_| registry.reserve_slot().unwrap()).collect();
    let mut slots = slots.into_iter();
    registry.spawn_reserved(slots.nth(1).unwrap(), at(1.0), &member());

    registry.clear_for_level_unload();

    assert_eq!(
        registry.iter_with_kind(ComponentKind::Transform).count(),
        0,
        "no entity outlives the level"
    );
    registry.set_test_capacity_limit(4);
    let next: Vec<EntityId> = (0..4)
        .map(|n| {
            registry
                .try_spawn(at(n as f32), &member())
                .expect("every slot is free again")
        })
        .collect();
    let indices: Vec<u16> = next.iter().map(|id| id.index()).collect();
    assert_eq!(indices, [0, 1, 2, 3]);
    assert!(next.iter().all(|id| id.generation() == 1));
    assert_eq!(registry.try_spawn(at(9.0), &[]), None);
}

#[test]
#[should_panic(expected = "no longer reserved")]
fn a_reservation_cannot_be_filled_once_its_level_unloaded() {
    let mut registry = EntityRegistry::new();
    let stale = registry.reserve_slot().unwrap();
    registry.clear_for_level_unload();
    // The next level holds the same slot.
    let _current = registry.reserve_slot().unwrap();
    registry.spawn_reserved(stale, at(0.0), &[]);
}

#[test]
fn a_full_registry_reserves_nothing() {
    let mut registry = EntityRegistry::new();
    registry.set_test_capacity_limit(2);
    let held = registry.reserve_slot().unwrap();
    registry.spawn(at(0.0));
    assert_eq!(registry.reserve_slot(), None);
    assert_eq!(registry.try_spawn(at(1.0), &[]), None);
    registry.spawn_reserved(held, at(2.0), &[]);
    assert_eq!(registry.iter_with_kind(ComponentKind::Transform).count(), 2);
}

// Shots that came and went during a swap leave their slots in the order they
// ended, and a placement that failed to spawn leaves a gap.
#[test]
fn free_slots_go_out_lowest_first_whatever_came_and_went() {
    let mut registry = EntityRegistry::new();
    let mut placed: Vec<ReservedSlot> = (0..3).map(|_| registry.reserve_slot().unwrap()).collect();
    let shots: Vec<EntityId> = (0..3).map(|n| registry.spawn(at(n as f32))).collect();
    for shot in [shots[0], shots[2], shots[1]] {
        registry.despawn(shot).unwrap();
    }
    let unfilled = placed.remove(1);
    for slot in placed {
        registry.spawn_reserved(slot, at(0.0), &[]);
    }

    registry.free_slots_in_order();

    let next: Vec<u16> = (0..5).map(|_| registry.spawn(at(0.0)).index()).collect();
    assert_eq!(next, [1, 3, 4, 5, 6]);
    let gap = unfilled.entity();
    assert!(!registry.exists(gap), "its generation moved on");
}
