use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{AmmoReserve, ComponentKind, EntityRegistry, TouchMode};

use super::*;

#[test]
fn shells_refused_at_max_clamped_below_and_partial_multi_give_taken() {
    let shells_desc = non_weapon_descriptor(
        "shell_box",
        TouchMode::Auto,
        1.0,
        vec![resource_give("shells", 8.0)],
    );
    let pack_desc = non_weapon_descriptor(
        "supply_pack",
        TouchMode::Auto,
        1.0,
        vec![health_give(25.0), resource_give("shells", 8.0)],
    );
    let descriptors = [shells_desc.clone(), pack_desc.clone()];

    // 1. Shells at max (50) stay; one round below (49) are taken and clamp to 50.
    for (start_shells, expected_shells, expected_taken) in [(50_u32, 50_u32, false), (49, 50, true)]
    {
        let mut registry = EntityRegistry::new();
        install_resource_limits(&mut registry, &[("shells", 50.0)]);
        let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, 100.0, 100.0);
        let mut reserve = AmmoReserve::default();
        reserve.set_exact("shells", start_shells);
        registry.set_component(pawn, reserve).unwrap();
        let item = spawn_give_item(&mut registry, &shells_desc, Vec3::ZERO);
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

        assert_eq!(
            registry
                .get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("shells"),
            expected_shells
        );
        assert_eq!(
            registry.is_marked_for_end_of_frame_removal(item).unwrap(),
            expected_taken
        );
    }

    // 2. Two gives [health, shells]: taken when either give alone helps, refused when both are full.
    for (start_hp, start_shells, expected_hp, expected_shells, expected_taken) in [
        (100.0_f32, 45_u32, 100.0_f32, 50_u32, true),
        (80.0_f32, 50_u32, 100.0_f32, 50_u32, true),
        (100.0_f32, 50_u32, 100.0_f32, 50_u32, false),
    ] {
        let mut registry = EntityRegistry::new();
        install_resource_limits(&mut registry, &[("shells", 50.0)]);
        let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, start_hp, 100.0);
        let mut reserve = AmmoReserve::default();
        reserve.set_exact("shells", start_shells);
        registry.set_component(pawn, reserve).unwrap();
        let pack = spawn_give_item(&mut registry, &pack_desc, Vec3::ZERO);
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
        assert!((actual_hp - expected_hp).abs() < 1.0e-5);
        assert_eq!(
            registry
                .get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("shells"),
            expected_shells
        );
        assert_eq!(
            !registry
                .has_component_kind(pack, ComponentKind::Touchable)
                .unwrap(),
            expected_taken
        );
        assert_eq!(
            registry.is_marked_for_end_of_frame_removal(pack).unwrap(),
            expected_taken
        );
    }
}
