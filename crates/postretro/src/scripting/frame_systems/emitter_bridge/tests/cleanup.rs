// Tracked state is dropped with its emitter.

use super::*;

#[test]
fn bridge_state_cleaned_up_when_emitter_despawned() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(5.0));
    let mut bridge = Harness::new();

    update_bridge(&mut bridge, &mut registry, 0.1, 0.0);
    assert_eq!(bridge.tracked_count(), 1);

    registry.despawn(id).unwrap();
    update_bridge(&mut bridge, &mut registry, 0.1, 0.1);
    assert_eq!(
        bridge.tracked_count(),
        0,
        "stale entry must be purged on next update"
    );
}

#[test]
fn bridge_state_cleaned_up_when_component_removed() {
    let mut registry = EntityRegistry::new();
    let id = spawn_emitter(&mut registry, base_component(5.0));
    let mut bridge = Harness::new();
    update_bridge(&mut bridge, &mut registry, 0.1, 0.0);
    assert_eq!(bridge.tracked_count(), 1);

    registry
        .remove_component::<BillboardEmitterComponent>(id)
        .unwrap();
    update_bridge(&mut bridge, &mut registry, 0.1, 0.1);
    assert_eq!(bridge.tracked_count(), 0);
}

#[test]
fn no_stale_entries_accumulate_over_many_spawn_despawn_cycles() {
    let mut registry = EntityRegistry::new();
    let mut bridge = Harness::new();
    for cycle in 0..50 {
        let id = spawn_emitter(&mut registry, base_component(2.0));
        update_bridge(&mut bridge, &mut registry, 0.05, cycle as f32);
        registry.despawn(id).unwrap();
        update_bridge(&mut bridge, &mut registry, 0.05, cycle as f32 + 0.05);
    }
    assert_eq!(bridge.tracked_count(), 0);
}
