// Effects are applied either before the full tick's AI stage or in its
// after-AI callback. The real end-of-tick sweep owns the death latch.
// See: context/lib/entity_model.md §7c
use super::*;

#[derive(Clone, Copy, Debug)]
enum Effect {
    Down,
    Held,
    Corpse,
}

fn effect(registry: &mut EntityRegistry, enemy: EntityId, effect: Effect) {
    match effect {
        Effect::Held => {
            let holder = registry.spawn(Transform::default());
            let mut inventory = postretro_entities::components::inventory::Inventory::default();
            inventory.wieldables[9] = Some(enemy);
            registry.set_component(holder, inventory).unwrap();
            registry.remove_component::<MeshComponent>(enemy).unwrap();
            assert!(registry.is_inventory_owned(enemy));
        }
        Effect::Down | Effect::Corpse => {
            let mut health = registry
                .get_component::<HealthComponent>(enemy)
                .unwrap()
                .clone();
            health.current = 0.0;
            registry.set_component(enemy, health).unwrap();
            assert!(registry.enter_npc_life_state(
                enemy,
                if matches!(effect, Effect::Down) {
                    "down"
                } else {
                    "corpse"
                }
            ));
            assert!(
                !registry.npc_death_has_settled(enemy),
                "the effect itself never settles death"
            );
        }
    }
}

#[test]
fn npc_equipment_queue_stage_pending_clip_swap_observes_pre_or_post_ai_down_and_pickup() {
    for condition in [Effect::Down, Effect::Held] {
        for after_ai in [false, true] {
            let graph = switch_graph(Some("drawn"), true);
            let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.5)], 50, 50, false);
            scene
                .reg
                .bind_npc_life_states(enemy, Some(&life_states()), None);
            for _ in 0..5 {
                full_tick(&mut scene, vec![]);
            }
            assert_eq!(hand(&scene, enemy), FIRST);
            assert_eq!(
                phase(&scene, enemy),
                Some(NpcEquipmentSwitchPhase::Lowering)
            );
            assert_eq!(
                scene
                    .runtime
                    .weapons
                    .weapon(enemy, FIRST)
                    .unwrap()
                    .state_remaining_ms,
                0,
                "fixture: the lower expired and is waiting only on the genuine .5s clip event"
            );
            assert!(scene.brain(enemy).clip_clock.time < 0.5);
            assert!(
                scene
                    .reg
                    .npc_equipment(enemy)
                    .unwrap()
                    .switch()
                    .unwrap()
                    .source
                    .is_some()
            );
            if !after_ai {
                effect(&mut scene.reg, enemy, condition);
            }
            full_tick_with_after_ai_effect(&mut scene, vec![], |registry| {
                if after_ai {
                    effect(registry, enemy, condition);
                }
            });
            assert_eq!(
                hand(&scene, enemy),
                if after_ai { FIRST } else { NEXT },
                "{condition:?}, after_ai={after_ai}: swap reads the body at the AI stage"
            );
            assert!(!scene.reg.npc_death_has_settled(enemy));
            if after_ai {
                assert_eq!(
                    phase(&scene, enemy),
                    Some(NpcEquipmentSwitchPhase::Lowering)
                );
                full_tick(&mut scene, vec![]);
                assert_eq!(
                    hand(&scene, enemy),
                    NEXT,
                    "{condition:?}: post-AI effect swaps on the very next tick"
                );
            }
            assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
            assert!(
                scene
                    .reg
                    .npc_equipment(enemy)
                    .unwrap()
                    .switch()
                    .unwrap()
                    .source
                    .is_none()
            );
            for _ in 0..3 {
                full_tick(&mut scene, vec![]);
            }
            assert_eq!(
                phase(&scene, enemy),
                None,
                "raise keeps advancing while down or held"
            );
            assert_eq!(hand(&scene, enemy), NEXT);
        }
    }
}

#[test]
fn npc_equipment_queue_stage_lower_ending_on_pre_or_post_ai_death_tick_swaps_before_sweep_cancellation()
 {
    for after_ai in [false, true] {
        let graph = switch_graph(None, true);
        let (mut scene, enemy) = switch_scene(&graph, &[], 50, 100, false);
        scene
            .reg
            .bind_npc_life_states(enemy, Some(&life_states()), None);
        full_tick(&mut scene, vec![]);
        full_tick(&mut scene, vec![]);
        assert_eq!(hand(&scene, enemy), FIRST);
        assert_eq!(
            phase(&scene, enemy),
            Some(NpcEquipmentSwitchPhase::Lowering)
        );
        assert!(
            scene
                .runtime
                .weapons
                .weapon(enemy, FIRST)
                .unwrap()
                .state_remaining_ms
                > 0
        );
        if !after_ai {
            effect(&mut scene.reg, enemy, Effect::Corpse);
        }
        full_tick_with_after_ai_effect(&mut scene, vec![], |registry| {
            if after_ai {
                effect(registry, enemy, Effect::Corpse);
            }
        });
        assert!(
            scene.reg.npc_death_has_settled(enemy),
            "full simulation's real sweep latched the corpse"
        );
        assert_eq!(
            hand(&scene, enemy),
            NEXT,
            "after_ai={after_ai}: death settles after switch advance, so an ending lower swaps on the death tick"
        );
        assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
        assert_eq!(
            scene.runtime.weapons.weapon(enemy, NEXT).unwrap().state,
            WieldableState::Raising
        );
        assert_eq!(
            scene
                .runtime
                .weapons
                .weapon(enemy, NEXT)
                .unwrap()
                .state_remaining_ms,
            100,
            "new raise has not advanced on its swap/death tick"
        );
        full_tick(&mut scene, vec![]);
        assert_eq!(
            hand(&scene, enemy),
            NEXT,
            "the corpse keeps the incoming hand"
        );
        assert_eq!(
            phase(&scene, enemy),
            None,
            "settled death cancels from the next AI tick"
        );
        assert!(
            scene.runtime.weapons.weapon(enemy, NEXT).is_none(),
            "settled corpse retires private resources"
        );
        for _ in 0..3 {
            full_tick(&mut scene, vec![]);
        }
        assert_eq!(hand(&scene, enemy), NEXT);
        assert_eq!(phase(&scene, enemy), None);
    }
}
