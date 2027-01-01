// Committing a mod's carried resource vocabulary (`defineResource`): the
// registry copy, the owner-private `player.resource.<name>[.max]` slot pairs,
// and live `AmmoReserve` remapping by name on hot reload (P33).
// See: context/lib/items.md §1 · context/lib/scripting.md §2, §5

use std::sync::Arc;

use postretro_foundation::resources::ResourceVocabulary;

use crate::ctx::ScriptCtx;
use crate::registry::{ComponentKind, ComponentValue};

/// Install `vocabulary` as the committed resource table on both registries,
/// refresh `player.resource.<name>` / `.max` slots, and remap every live
/// carrier's [`crate::components::ammo_reserve::AmmoReserve`] by name into the
/// new registration order (P33, AC 16).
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
        registry.for_each_with_kind_mut(ComponentKind::AmmoReserve, |_, value| {
            if let ComponentValue::AmmoReserve(reserve) = value {
                reserve.remap_to_vocabulary(&vocabulary);
            }
        });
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
        assert_eq!(enemy_res.available("battery"), 40);
        assert!(!enemy_res.has_entry("retired"));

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
