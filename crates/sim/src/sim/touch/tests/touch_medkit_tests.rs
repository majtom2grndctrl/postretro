use glam::Vec3;
use postretro_entities::components::health::{HealthComponent, set_health_absolute};
use postretro_entities::{ComponentKind, EntityRegistry, TouchMode};

use super::*;

#[test]
fn medkit_refused_at_full_and_clamped_when_hurt() {
    let medkit_desc =
        non_weapon_descriptor("medkit", TouchMode::Auto, 1.0, vec![health_give(25.0)]);
    let descriptors = [medkit_desc.clone()];

    for (start_hp, expected_hp, expected_taken) in [
        (100.0_f32, 100.0_f32, false),
        (99.0_f32, 100.0_f32, true),
        (50.0_f32, 75.0_f32, true),
    ] {
        let mut registry = EntityRegistry::new();
        let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, start_hp, 100.0);
        let item = spawn_give_item(&mut registry, &medkit_desc, Vec3::ZERO);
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

        let actual_hp = registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .current;
        assert!(
            (actual_hp - expected_hp).abs() < 1.0e-5,
            "start_hp={start_hp}: expected {expected_hp}, got {actual_hp}"
        );
        assert_eq!(
            !registry
                .has_component_kind(item, ComponentKind::Touchable)
                .unwrap(),
            expected_taken,
            "start_hp={start_hp}: touchable removal mismatch"
        );
        assert_eq!(
            !registry
                .has_component_kind(item, ComponentKind::Mesh)
                .unwrap(),
            expected_taken,
            "start_hp={start_hp}: mesh removal mismatch"
        );
        assert_eq!(
            registry.is_marked_for_end_of_frame_removal(item).unwrap(),
            expected_taken,
            "start_hp={start_hp}: end-of-frame removal mismatch"
        );
    }
}

#[test]
fn standing_overlap_takes_on_first_pass_after_damage() {
    let medkit_desc =
        non_weapon_descriptor("medkit", TouchMode::Auto, 1.0, vec![health_give(25.0)]);
    let descriptors = [medkit_desc.clone()];
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, 100.0, 100.0);
    let item = spawn_give_item(&mut registry, &medkit_desc, Vec3::ZERO);
    let roster = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    // Ticks 1 and 2: standing on the medkit at 100/100 refuses it without latching away future checks.
    for _ in 0..2 {
        tick_with_edges(
            &mut system,
            &mut registry,
            &floor_world(),
            &descriptors,
            &roster,
            &[],
            &[],
        );
        assert!(
            registry
                .has_component_kind(item, ComponentKind::Touchable)
                .unwrap()
        );
        assert!(!registry.is_marked_for_end_of_frame_removal(item).unwrap());
    }

    // Hurt the standing player without changing position; the very next touch pass takes the medkit.
    set_health_absolute(&mut registry, pawn, 60.0);
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &roster,
        &[],
        &[],
    );

    let after = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .current;
    assert!(
        (after - 85.0).abs() < 1.0e-5,
        "expected 85.0 HP, got {after}"
    );
    assert!(
        !registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap()
    );
    assert!(registry.is_marked_for_end_of_frame_removal(item).unwrap());
}

#[test]
fn two_medkits_one_tick_takes_one_leaves_second() {
    let medkit_desc =
        non_weapon_descriptor("medkit", TouchMode::Auto, 1.0, vec![health_give(25.0)]);
    let descriptors = [medkit_desc.clone()];
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, 90.0, 100.0);
    let first = spawn_give_item(&mut registry, &medkit_desc, Vec3::new(-0.1, 0.0, 0.0));
    let second = spawn_give_item(&mut registry, &medkit_desc, Vec3::new(0.1, 0.0, 0.0));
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

    let after = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .current;
    assert!(
        (after - 100.0).abs() < 1.0e-5,
        "expected 100.0 HP, got {after}"
    );
    assert!(
        registry.is_marked_for_end_of_frame_removal(first).unwrap(),
        "the lower EntityId medkit heals 90 -> 100 and is consumed"
    );
    assert!(
        registry
            .has_component_kind(second, ComponentKind::Touchable)
            .unwrap()
            && !registry.is_marked_for_end_of_frame_removal(second).unwrap(),
        "the second medkit sees 100/100 on the same tick and stays in the world"
    );
}
