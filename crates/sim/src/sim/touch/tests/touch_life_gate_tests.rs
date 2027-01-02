use glam::{Quat, Vec3};
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::{ComponentKind, EntityRegistry, TouchMode, Transform};
use postretro_foundation::{LifeStateProfile, PlayerMovementComponent, enter_life_state};

use super::*;
use crate::item_spawner::{fire_item_spawn_member, resolve_item_spawns_for_level};
use crate::spawner::SpawnContext;

#[test]
fn forbid_touch_life_state_and_undeclared_zero_hp_take_nothing_and_show_no_prompt() {
    let medkit_desc =
        non_weapon_descriptor("medkit", TouchMode::Auto, 1.0, vec![health_give(25.0)]);
    let press_gun_desc = drop_descriptor("shotgun_press", TouchMode::Press, 1.0);
    let auto_gun_desc = drop_descriptor("shotgun_auto", TouchMode::Auto, 1.0);
    let key_desc = non_weapon_descriptor("key", TouchMode::Press, 1.0, Vec::new());
    let descriptors = [
        medkit_desc.clone(),
        key_desc.clone(),
        press_gun_desc.clone(),
        auto_gun_desc.clone(),
    ];

    for forbid_by_life_state in [true, false] {
        let mut registry = EntityRegistry::new();
        let start_hp = if forbid_by_life_state { 50.0 } else { 0.0 };
        let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, start_hp, 100.0);
        if forbid_by_life_state {
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            enter_life_state(
                &mut movement,
                1,
                &LifeStateProfile {
                    touch: false,
                    ..LifeStateProfile::default()
                },
                1,
            );
            registry.set_component(pawn, movement).unwrap();
        }

        let medkit = spawn_give_item(&mut registry, &medkit_desc, Vec3::ZERO);
        let key = spawn_give_item(&mut registry, &key_desc, Vec3::ZERO);
        let press_gun = spawn_item(
            &mut registry,
            "shotgun_press",
            Vec3::ZERO,
            TouchMode::Press,
            8,
        );

        // Also place an empty `item_spawn` directly on top of the player and fire a weapon onto them.
        let spawn_point = registry.spawn(Transform {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        });
        registry
            .set_component(
                spawn_point,
                ItemSpawnComponent {
                    item_name: "shotgun_auto".to_string(),
                    start_empty: true,
                    resolved: false,
                    active_item: None,
                },
            )
            .unwrap();
        let spawn_context = SpawnContext::default();
        resolve_item_spawns_for_level(&mut registry, &descriptors, None, &spawn_context, true);
        fire_item_spawn_member(&mut registry, spawn_point, &spawn_context);
        let returned_gun = registry
            .get_component::<ItemSpawnComponent>(spawn_point)
            .unwrap()
            .active_item
            .expect("firing the item_spawn materializes the weapon on top of the player");

        let mut system = TouchSystem::default();
        let roster = players(&[(PlayerId::Local(pawn), pawn)]);

        // Neither passive overlap nor an explicit Use press takes any item or emits a prompt.
        for pressed in [false, true] {
            tick_with_edges(
                &mut system,
                &mut registry,
                &floor_world(),
                &descriptors,
                &roster,
                &[(PlayerId::Local(pawn), pressed)],
                &[],
            );
            assert!(
                system.choice(PlayerId::Local(pawn)) == PressChoice::default(),
                "forbid_by_life_state={forbid_by_life_state}, pressed={pressed}: expected no prompts"
            );
        }

        let hp = registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .current;
        assert!(
            (hp - start_hp).abs() < 1.0e-5,
            "forbid_by_life_state={forbid_by_life_state}: health must stay {start_hp}, got {hp}"
        );
        assert!(
            registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .wieldables
                .iter()
                .all(Option::is_none),
            "forbid_by_life_state={forbid_by_life_state}: no weapon may enter inventory"
        );
        for item in [medkit, key, press_gun, returned_gun] {
            assert!(
                registry
                    .has_component_kind(item, ComponentKind::Touchable)
                    .unwrap()
                    && !registry.is_marked_for_end_of_frame_removal(item).unwrap(),
                "forbid_by_life_state={forbid_by_life_state}: item {item} must stay untouched"
            );
        }
    }
}
