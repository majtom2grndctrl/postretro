// Committing a mod's carried resource vocabulary (`defineResource`): the
// registry copy, the owner-private `player.resource.<name>[.max]` slot pairs,
// and live `AmmoReserve` remapping by name on hot reload.
// See: context/lib/items.md §1 · context/lib/scripting.md §2, §5

use std::sync::Arc;

use postretro_foundation::resources::ResourceVocabulary;

use crate::ctx::ScriptCtx;
use crate::registry::{ComponentKind, ComponentValue};

/// Install `vocabulary` as the committed resource table on both registries,
/// refresh `player.resource.<name>` / `.max` slots, and remap every live
/// carrier's [`crate::components::ammo_reserve::AmmoReserve`] by name into the
/// new registration order. Only a player gains the added resources.
pub fn commit_resource_vocabulary(ctx: &ScriptCtx, vocabulary: ResourceVocabulary) {
    {
        let names: Vec<String> = vocabulary
            .resources
            .iter()
            .map(|decl| decl.name.clone())
            .collect();
        ctx.slot_table
            .borrow_mut()
            .replace_player_resource_slots(&names);
    }
    let vocabulary = Arc::new(vocabulary);
    {
        let mut registry = ctx.registry.borrow_mut();
        registry.for_each_with_kind_mut_reading(
            ComponentKind::AmmoReserve,
            ComponentKind::PlayerMovement,
            |_, value, player| {
                if let ComponentValue::AmmoReserve(reserve) = value {
                    match player {
                        Some(_) => reserve.remap_to_vocabulary(&vocabulary),
                        None => reserve.remap_held_to_vocabulary(&vocabulary),
                    }
                }
            },
        );
        registry.set_resource_vocabulary(Arc::clone(&vocabulary));
    }
    ctx.data_registry.borrow_mut().resources = vocabulary;
}

#[cfg(test)]
mod resource_hot_reload_tests {
    use super::*;
    use postretro_foundation::NumberOrIr;
    use postretro_foundation::resources::{ResourceDeclaration, ResourceRefillDeclaration};

    use crate::components::ammo_reserve::AmmoReserve;
    use crate::registry::Transform;
    use postretro_foundation::{PlayerMovementComponent, PlayerMovementDescriptor};

    fn movement() -> PlayerMovementComponent {
        let descriptor: PlayerMovementDescriptor = serde_json::from_value(serde_json::json!({
            "capsule": { "radius": 0.4, "half_height": 0.8, "eye_height": 0.5 },
            "ground": { "speed": { "walk": 7.0, "run": 11.0, "crouch": 3.0 },
                "accel": 10.0, "step_height": 0.3,
                "friction": 8.0, "stop_speed": 2.5 },
            "air": { "forward_steer": 0.0, "accel": 0.7, "max_control_speed": 0.5,
                "bunny_hop": false, "jumps": 0, "jump_velocity": 5.5,
                "climb_jump_cap": 5.5, "jump_ceiling": 0.0 },
            "fall": { "terminal_velocity": 40.0 },
            "stuck_stop_enabled": true, "stuck_stop_threshold": 0.001
        }))
        .unwrap();
        PlayerMovementComponent::from_descriptor(&descriptor)
    }

    #[test]
    fn reordering_resources_preserves_player_enemy_and_carried_counts_by_name() {
        let ctx = ScriptCtx::new();
        let initial = ResourceVocabulary {
            resources: vec![
                ResourceDeclaration {
                    name: "shells".to_string(),
                    max: NumberOrIr::Literal(50.0),
                    refill: None,
                },
                ResourceDeclaration {
                    name: "cash".to_string(),
                    max: NumberOrIr::Literal(1000.0),
                    refill: None,
                },
                ResourceDeclaration {
                    name: "plasma".to_string(),
                    max: NumberOrIr::Literal(100.0),
                    refill: Some(ResourceRefillDeclaration {
                        per_second: NumberOrIr::Literal(25.0),
                        delay_ms: NumberOrIr::Literal(600.0),
                    }),
                },
                ResourceDeclaration {
                    name: "retired".to_string(),
                    max: NumberOrIr::Literal(20.0),
                    refill: None,
                },
            ],
        };
        commit_resource_vocabulary(&ctx, initial.clone());

        let (player, enemy) = {
            let mut reg = ctx.registry.borrow_mut();
            let player = reg.spawn(Transform::default());
            let mut player_res = AmmoReserve::from_vocabulary(&initial);
            player_res.set_exact("shells", 42);
            player_res.set_exact("cash", 300);
            player_res.set_exact("plasma", 65);
            player_res.set_exact("retired", 7);
            reg.set_component(player, player_res).unwrap();
            reg.set_component(player, movement()).unwrap();

            let enemy = reg.spawn(Transform::default());
            let mut enemy_res = AmmoReserve::from_vocabulary(&initial);
            enemy_res.set_exact("shells", 0);
            enemy_res.set_exact("cash", 0);
            enemy_res.set_exact("plasma", 15);
            enemy_res.set_exact("retired", 3);
            reg.set_component(enemy, enemy_res).unwrap();
            (player, enemy)
        };

        // Reorder surviving resources, lower `shells` max below player's 42,
        // remove `retired`, and add a new refilling resource `battery`.
        let reloaded = ResourceVocabulary {
            resources: vec![
                ResourceDeclaration {
                    name: "plasma".to_string(),
                    max: NumberOrIr::Literal(100.0),
                    refill: Some(ResourceRefillDeclaration {
                        per_second: NumberOrIr::Literal(25.0),
                        delay_ms: NumberOrIr::Literal(600.0),
                    }),
                },
                ResourceDeclaration {
                    name: "battery".to_string(),
                    max: NumberOrIr::Literal(40.0),
                    refill: Some(ResourceRefillDeclaration {
                        per_second: NumberOrIr::Literal(10.0),
                        delay_ms: NumberOrIr::Literal(100.0),
                    }),
                },
                ResourceDeclaration {
                    name: "shells".to_string(),
                    max: NumberOrIr::Literal(20.0),
                    refill: None,
                },
                ResourceDeclaration {
                    name: "cash".to_string(),
                    max: NumberOrIr::Literal(1000.0),
                    refill: None,
                },
            ],
        };
        commit_resource_vocabulary(&ctx, reloaded.clone());

        let reg = ctx.registry.borrow();
        let player_res = reg.get_component::<AmmoReserve>(player).unwrap();
        assert_eq!(player_res.available("plasma"), 65);
        assert_eq!(
            player_res.available("shells"),
            42,
            "P33: lowered max keeps live excess"
        );
        assert_eq!(player_res.max_for("shells"), Some(20));
        assert_eq!(player_res.available("cash"), 300);
        assert_eq!(
            player_res.available("battery"),
            40,
            "P33: added refilling resource starts full"
        );
        assert!(!player_res.has_entry("retired"));
        assert_eq!(
            player_res
                .entries()
                .iter()
                .map(|e| e.name())
                .collect::<Vec<_>>(),
            vec!["plasma", "battery", "shells", "cash"]
        );

        let enemy_res = reg.get_component::<AmmoReserve>(enemy).unwrap();
        assert_eq!(enemy_res.available("plasma"), 15);
        // Regression: an enemy was given what the mod added, and a weapon that
        // came to spend it then found it at hand, empty where nothing refills it.
        assert_eq!(
            enemy_res
                .entries()
                .iter()
                .map(|e| e.name())
                .collect::<Vec<_>>(),
            vec!["plasma", "shells", "cash"]
        );

        // Carried counts remap by name as well.
        let mut carried = AmmoReserve::from_vocabulary(&initial);
        carried.set_exact("shells", 19);
        carried.set_exact("cash", 500);
        carried.set_exact("plasma", 88);
        carried.set_exact("retired", 5);
        carried.remap_to_vocabulary(&reloaded);
        assert_eq!(carried.available("plasma"), 88);
        assert_eq!(carried.available("shells"), 19);
        assert_eq!(carried.available("cash"), 500);
        assert_eq!(carried.available("battery"), 40);
        assert!(!carried.has_entry("retired"));
    }
}
