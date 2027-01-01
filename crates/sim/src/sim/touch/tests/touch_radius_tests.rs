use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{ComponentKind, EntityRegistry, TouchMode};
use postretro_foundation::TouchableDescriptor;

use super::*;

#[test]
fn default_one_metre_radius_reaches_half_metre_and_misses_two_metres() {
    let omitted_radius: TouchableDescriptor =
        serde_json::from_str("{}").expect("empty touchable object deserializes with defaults");
    assert!(
        (omitted_radius.radius - 1.0).abs() < 1.0e-6,
        "omitted radius must default to 1.0 m, got {}",
        omitted_radius.radius
    );

    let medkit_desc = non_weapon_descriptor(
        "medkit",
        TouchMode::Auto,
        omitted_radius.radius,
        vec![health_give(25.0)],
    );
    let descriptors = [medkit_desc.clone()];
    let capsule_radius = movement().capsule.radius;

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, 50.0, 100.0);
    // Distance from player capsule surface = center_x - capsule_radius.
    let two_metres_away = spawn_give_item(
        &mut registry,
        &medkit_desc,
        Vec3::new(capsule_radius + 2.0, 0.0, 0.0),
    );
    let half_metre_away = spawn_give_item(
        &mut registry,
        &medkit_desc,
        Vec3::new(capsule_radius + 0.5, 0.0, 0.0),
    );
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
        &[],
    );

    let hp = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .current;
    assert!(
        (hp - 75.0).abs() < 1.0e-5,
        "only the 0.5 m medkit heals (+25)"
    );
    assert!(
        registry
            .is_marked_for_end_of_frame_removal(half_metre_away)
            .unwrap()
            && !registry
                .has_component_kind(half_metre_away, ComponentKind::Touchable)
                .unwrap(),
        "an item 0.5 m from the player's capsule is within the 1.0 m default radius"
    );
    assert!(
        registry
            .has_component_kind(two_metres_away, ComponentKind::Touchable)
            .unwrap()
            && !registry
                .is_marked_for_end_of_frame_removal(two_metres_away)
                .unwrap(),
        "an item 2.0 m from the player's capsule is outside the 1.0 m default radius"
    );
}
