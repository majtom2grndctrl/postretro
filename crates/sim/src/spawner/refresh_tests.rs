// Reloaded authoring data reaches actual future spawns without resetting the
// level-owned selection provenance or queued presentation work.
use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
use postretro_entities::components::{
    defense_layers::DefenseLayersComponent, health::HealthComponent,
};
use postretro_foundation::behavior_draw_seed;
use serde_json::json;

fn guard(weapon: &str, gear: &str, capacity: u32, recharge: u32) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor("cultist");
    descriptor.health = Some(
        serde_json::from_value(json!({
            "max": 120, "layers": [{"layer": {"kind":"defenseLayer","name":"armor"},
                "capacity":0,"rechargeRate":recharge}]
        }))
        .unwrap(),
    );
    descriptor.equipment = Some(
        serde_json::from_value(json!([{
            "set":{"name":"kit","weapons":[weapon],"wield":weapon,"gear":[gear],
                "layers":[{"layer":"armor","capacity":capacity}]},"weight":1
        }]))
        .unwrap(),
    );
    for attack in std::sync::Arc::make_mut(descriptor.behavior.as_mut().unwrap())
        .attacks
        .values_mut()
    {
        attack.weapon = Some(weapon.into());
    }
    descriptor
}

fn weapon(name: &str) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor(name);
    descriptor.behavior = None;
    descriptor.mesh = None;
    descriptor.health = None;
    descriptor.weapon = Some(
        serde_json::from_value(json!({
            "damage":1,"range":20,"resolution":"hitscan",
            "primary":{"trigger":"press","recoveryMs":100,"steps":[{"kind":"shot"}]}
        }))
        .unwrap(),
    );
    descriptor
}

fn spawn_ids(registry: &EntityRegistry) -> Vec<EntityId> {
    registry
        .iter_with_kind(ComponentKind::Brain)
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn npc_equipment_spawner_reload_uses_edited_set_graph_and_layers_without_restarting_provenance() {
    for key in [Some("kit"), None] {
        let old = guard("rifle", "visor", 40, 1);
        let active = guard("plasma", "helmet", 70, 7);
        let old_table = vec![old.clone(), weapon("rifle"), weapon("plasma")];
        let active_table = vec![active.clone(), weapon("rifle"), weapon("plasma")];
        let context = SpawnContext::default();
        context.replace_level_data(HashMap::from([("cultist".into(), old)]), None, &old_table);
        let mut registry = EntityRegistry::new();
        let spawner = registry.spawn(Transform::default());
        registry
            .set_component(
                spawner,
                SpawnerComponent {
                    archetype_name: "cultist".into(),
                    count: 1,
                    spawned_tags: vec![],
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
        registry.set_component(spawner, MapOrdinal(17)).unwrap();
        if let Some(key) = key {
            registry
                .set_map_kvps(spawner, HashMap::from([("equipment".into(), key.into())]))
                .unwrap();
        }
        spawn_from_spawner_member(&mut registry, spawner, &context);
        let first = spawn_ids(&registry)[0];
        let first_equipment = registry.npc_equipment(first).unwrap().clone();
        let pending = context.state().pending_mesh_clip_resolves.clone();
        assert_eq!(pending, [first]);
        context
            .state
            .borrow_mut()
            .warned_zero_match_tags
            .insert("already-warned".into());
        context.state.borrow_mut().warned_capacity_exhaustion = true;
        context.refresh_npc_descriptors(&active_table);
        {
            let state = context.state();
            assert_eq!(state.spawn_counts[&spawner], 1);
            assert_eq!(state.pending_mesh_clip_resolves, pending);
            assert!(state.warned_zero_match_tags.contains("already-warned"));
            assert!(state.warned_capacity_exhaustion);
            assert_eq!(state.resolved_enemy_descriptors["cultist"], active);
        }
        assert_eq!(registry.npc_equipment(first).unwrap(), &first_equipment);
        spawn_from_spawner_member(&mut registry, spawner, &context);
        let second = spawn_ids(&registry)[1];
        let equipment = registry.npc_equipment(second).unwrap();
        assert_eq!(equipment.items().carried_weapons, ["plasma"]);
        assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("plasma"));
        assert_eq!(equipment.items().worn_gear, ["helmet"]);
        assert_eq!(equipment.spawn().key.as_deref(), key);
        assert_eq!(equipment.spawn().spawner, Some(spawner));
        assert_eq!(
            equipment.spawn().draw_seed,
            behavior_draw_seed(
                "cultist",
                BehaviorDrawSalt::Spawned {
                    spawner: 17,
                    count: 1
                }
            )
        );
        let brain = registry.get_component::<BrainComponent>(second).unwrap();
        assert_eq!(brain.behavior_draws.seed, equipment.spawn().draw_seed);
        assert!(
            brain
                .graph
                .attacks
                .values()
                .all(|attack| attack.weapon.as_deref() == Some("plasma"))
        );
        let layer = &registry
            .get_component::<DefenseLayersComponent>(second)
            .unwrap()
            .layers[0];
        assert_eq!(
            (layer.value, layer.capacity, layer.recharge_rate),
            (70.0, 70.0, 7.0)
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(second)
                .unwrap()
                .max,
            120.0
        );
        assert!(
            !registry
                .has_component_kind(second, ComponentKind::Inventory)
                .unwrap()
        );
        assert_eq!(context.state().spawn_counts[&spawner], 2);
        assert_eq!(context.take_pending_mesh_clip_resolves(), [first, second]);
    }
}

#[test]
fn npc_equipment_spawner_reload_missing_descriptor_retains_level_cache_and_clears_life_states() {
    let mut cached = guard("rifle", "visor", 40, 1);
    cached.life_states = Some(postretro_entities::LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: Default::default(),
        state_ids: Default::default(),
        rejoin: Default::default(),
        table_revision: 0,
    });
    let context = SpawnContext::default();
    context.replace_level_data(
        HashMap::from([("cultist".into(), cached.clone())]),
        None,
        &[],
    );
    context.refresh_npc_descriptors(&[]);
    cached.life_states = None;
    assert_eq!(
        context.resolved_enemy_descriptors_for_test()["cultist"],
        cached
    );
}

#[test]
fn npc_equipment_spawner_reload_live_copies_add_and_remove_using_original_key_or_draw() {
    use postretro_foundation::{NumberOrIr, equipment_draw_index};
    use postretro_scripting_core::refresh_plan::{
        apply_descriptor_refresh_plan, plan_descriptor_refresh,
    };

    for original_key in [Some("zeroWeight"), None] {
        // A live implicit copy has one wieldable attack weapon. Its spawner's
        // original key is retained even though no equipment block exists yet.
        let mut implicit = guard("rifle", "unused", 40, 1);
        implicit.equipment = None;
        implicit.health.as_mut().unwrap().layers[0].capacity = NumberOrIr::Literal(10.0);
        let old_table = vec![implicit.clone(), weapon("rifle"), weapon("plasma")];
        let context = SpawnContext::default();
        context.replace_level_data(
            HashMap::from([("cultist".into(), implicit.clone())]),
            None,
            &old_table,
        );
        let mut registry = EntityRegistry::new();
        let spawner = registry.spawn(Transform::default());
        registry
            .set_component(
                spawner,
                SpawnerComponent {
                    archetype_name: "cultist".into(),
                    count: 8,
                    spawned_tags: vec![],
                    keep_corpse: false,
                    resolved: true,
                },
            )
            .unwrap();
        registry.set_component(spawner, MapOrdinal(17)).unwrap();
        if let Some(key) = original_key {
            registry
                .set_map_kvps(spawner, HashMap::from([("equipment".into(), key.into())]))
                .unwrap();
        }
        spawn_from_spawner_member(&mut registry, spawner, &context);
        let copies = spawn_ids(&registry);
        assert_eq!(copies.len(), 8);
        let sources: Vec<_> = copies
            .iter()
            .enumerate()
            .map(|(count, &id)| {
                let equipment = registry.npc_equipment(id).unwrap();
                assert!(!equipment.has_declared_equipment());
                assert_eq!(equipment.items().carried_weapons, ["rifle"]);
                assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("rifle"));
                assert_eq!(equipment.spawn().key.as_deref(), original_key);
                assert_eq!(equipment.spawn().spawner, Some(spawner));
                assert_eq!(
                    equipment.spawn().draw_seed,
                    behavior_draw_seed(
                        "cultist",
                        BehaviorDrawSalt::Spawned {
                            spawner: 17,
                            count: count as u32
                        }
                    )
                );
                equipment.spawn().clone()
            })
            .collect();
        for &id in &copies {
            let mut layers = registry
                .get_component::<DefenseLayersComponent>(id)
                .unwrap()
                .clone();
            layers.layers[0].value = 4.0;
            registry.set_component(id, layers).unwrap();
        }
        // Reload must not reread the owner's now-different KVP. A copy that
        // originally had no key must still draw, rather than inherit this key.
        registry
            .set_map_kvps(
                spawner,
                HashMap::from([("equipment".into(), "weightedA".into())]),
            )
            .unwrap();
        let mut declared = implicit.clone();
        declared.equipment = Some(
            serde_json::from_value(json!([
                {"set":{"name":"weightedA","weapons":["rifle","plasma"],"wield":"rifle",
                    "gear":["visor"],"layers":[{"layer":"armor","capacity":40}]},"weight":3},
                {"set":{"name":"weightedB","weapons":["rifle","plasma"],"wield":"plasma",
                    "gear":["helmet"],"layers":[{"layer":"armor","capacity":70}]},"weight":1},
                {"set":{"name":"zeroWeight","weapons":["rifle","plasma"],"wield":"plasma",
                    "gear":["badge"],"layers":[{"layer":"armor","capacity":90}]},"weight":0}
            ]))
            .unwrap(),
        );
        let added_table = vec![declared, weapon("rifle"), weapon("plasma")];
        let plan = plan_descriptor_refresh(&old_table, &added_table, &registry);
        // Planning remains pure, including the future capacity fill.
        for &id in &copies {
            assert!(!registry.npc_equipment(id).unwrap().has_declared_equipment());
            assert_eq!(
                registry
                    .get_component::<DefenseLayersComponent>(id)
                    .unwrap()
                    .layers[0]
                    .value,
                4.0
            );
        }
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        for (index, &id) in copies.iter().enumerate() {
            let expected = if original_key.is_some() {
                2
            } else {
                let drawn =
                    equipment_draw_index(sources[index].draw_seed, &[3.0, 1.0, 0.0]).unwrap();
                assert!(drawn < 2, "a zero-weight set cannot be drawn");
                drawn
            };
            let (hand, gear, capacity) = [
                ("rifle", "visor", 40.0),
                ("plasma", "helmet", 70.0),
                ("plasma", "badge", 90.0),
            ][expected];
            let equipment = registry.npc_equipment(id).unwrap();
            assert!(equipment.has_declared_equipment());
            assert!(!equipment.switching());
            assert_eq!(equipment.items().carried_weapons, ["rifle", "plasma"]);
            assert_eq!(equipment.items().wielded_weapon.as_deref(), Some(hand));
            assert_eq!(equipment.items().worn_gear, [gear]);
            assert_eq!(equipment.items().layer_capacities["armor"], capacity);
            assert_eq!(equipment.spawn(), &sources[index]);
            let layer = &registry
                .get_component::<DefenseLayersComponent>(id)
                .unwrap()
                .layers[0];
            assert_eq!(
                (layer.capacity, layer.value),
                (capacity as f32, capacity as f32)
            );
            assert!(
                !registry
                    .has_component_kind(id, ComponentKind::Inventory)
                    .unwrap()
            );
            // Both guns are carried, so removal can overtake a legitimate
            // lower or raise without needing an impossible implicit switch.
            let target = if hand == "rifle" { "plasma" } else { "rifle" };
            assert!(registry.begin_npc_equipment_switch(id, target, None));
            if index % 2 == 1 {
                let (hand, _) = registry.finish_npc_equipment_lower(id).unwrap();
                assert_eq!(hand, target);
            }
            assert!(registry.npc_equipment(id).unwrap().switching());
        }
        let removal = plan_descriptor_refresh(&added_table, &old_table, &registry);
        apply_descriptor_refresh_plan(&removal, &mut registry).unwrap();
        for (index, &id) in copies.iter().enumerate() {
            let equipment = registry.npc_equipment(id).unwrap();
            assert!(!equipment.has_declared_equipment());
            assert!(
                !equipment.switching(),
                "removal cancels both lower and raise"
            );
            assert_eq!(equipment.items().carried_weapons, ["rifle"]);
            assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("rifle"));
            assert!(equipment.items().worn_gear.is_empty());
            assert!(equipment.items().layer_capacities.is_empty());
            assert_eq!(equipment.spawn(), &sources[index]);
            let layer = &registry
                .get_component::<DefenseLayersComponent>(id)
                .unwrap()
                .layers[0];
            assert_eq!((layer.capacity, layer.value), (10.0, 10.0));
            assert!(
                !registry
                    .has_component_kind(id, ComponentKind::Inventory)
                    .unwrap()
            );
        }
        assert_eq!(context.state().spawn_counts[&spawner], 8);
    }
}
