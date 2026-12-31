use super::*;
use crate::scripting::builtins::data_archetype::spawn_descriptor_instance;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};
use crate::spawner::{SpawnContext, spawn_from_spawner_member};
use postretro_entities::components::{
    brain::BrainComponent,
    defense_layers::DefenseLayersComponent,
    health::{DamageContext, DamageProducer, HealthComponent, apply_damage_with_context},
    map_ordinal::MapOrdinal,
    spawner::SpawnerComponent,
};
use postretro_entities::{ComponentKind, DescriptorSpawnPath, Transform};
use postretro_foundation::{BehaviorDrawSalt, DamagePayload, behavior_draw_seed};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

fn guard(sets: Value) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor("grunt");
    descriptor.health=Some(serde_json::from_value(json!({"max":100,"layers":[{"layer":{"kind":"defenseLayer","name":"armor"},"capacity":0}]})).unwrap());
    descriptor.equipment = Some(serde_json::from_value(sets).unwrap());
    descriptor
}
fn kit() -> Value {
    json!([{"set":{"name":"kit","weapons":["rifle","pistol"],"wield":"pistol","gear":["visor"],"layers":[{"layer":"armor","capacity":40}]},"weight":0}, {"set":{"name":"default","weapons":["rifle"]}}])
}
fn weapon(name: &str) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor(name);
    descriptor.behavior = None;
    descriptor.mesh = None;
    descriptor.health = None;
    descriptor.weapon=Some(serde_json::from_value(json!({"damage":1,"range":20,"resolution":"projectile","projectile":{"speed":20,"radius":0.1,"lifetimeMs":1000,"visual":{"body":{"kind":"sprite","sprite":"fx/bolt.png"}}},"primary":{"trigger":"press","recoveryMs":100,"steps":[{"kind":"shot"}]}})).unwrap());
    descriptor
}
fn descriptors(guard: EntityTypeDescriptor) -> Vec<EntityTypeDescriptor> {
    vec![guard, weapon("rifle"), weapon("pistol")]
}
fn spawn(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    ordinal: u32,
    key: Option<&str>,
) -> EntityId {
    let mut entity = placement("grunt", &[("enabled_on_spawn", "true")]);
    entity.map_ordinal = Some(ordinal);
    if let Some(key) = key {
        entity.key_values.insert("equipment".into(), key.into());
    }
    spawn_descriptor_instance(
        registry,
        &descriptors[0],
        &entity,
        false,
        DescriptorSpawnPath::MapPlacement,
        None,
        &resolved_weapon_names(descriptors),
    )
    .unwrap()
}
fn actors(registry: &EntityRegistry) -> Vec<EntityId> {
    registry
        .iter_with_kind(ComponentKind::Brain)
        .map(|(id, _)| id)
        .collect()
}
fn spawner(registry: &mut EntityRegistry, count: u32, key: Option<&str>) -> EntityId {
    let id = registry.spawn(Transform::default());
    registry
        .set_component(
            id,
            SpawnerComponent {
                archetype_name: "grunt".into(),
                count,
                spawned_tags: vec!["copies".into()],
                keep_corpse: false,
                resolved: true,
            },
        )
        .unwrap();
    registry.set_component(id, MapOrdinal(9)).unwrap();
    let mut kvps = std::collections::HashMap::from([("targetname".into(), "closet".into())]);
    if let Some(key) = key {
        kvps.insert("equipment".into(), key.into());
    }
    registry.set_map_kvps(id, kvps).unwrap();
    id
}
fn context(descriptors: &[EntityTypeDescriptor]) -> SpawnContext {
    let context = SpawnContext::default();
    context.replace_level_data(
        [("grunt".into(), descriptors[0].clone())].into(),
        None,
        descriptors,
    );
    context
}

#[test]
fn npc_equipment_spawn_key_selects_zero_weight_set_before_layers_and_first_hit() {
    let descriptors = descriptors(guard(kit()));
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptors, 17, Some("kit"));
    let equipment = registry.npc_equipment(id).unwrap();
    assert_eq!(equipment.items().carried_weapons, ["rifle", "pistol"]);
    assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("pistol"));
    assert_eq!(equipment.items().worn_gear, ["visor"]);
    assert_eq!(
        equipment.spawn().draw_seed,
        behavior_draw_seed("grunt", BehaviorDrawSalt::Placement(17))
    );
    assert_eq!(
        equipment.spawn().draw_seed,
        registry
            .get_component::<BrainComponent>(id)
            .unwrap()
            .behavior_draws
            .seed
    );
    assert_eq!(equipment.spawn().key.as_deref(), Some("kit"));
    let layers = registry
        .get_component::<DefenseLayersComponent>(id)
        .unwrap();
    assert_eq!(
        (layers.layers[0].capacity, layers.layers[0].value),
        (40.0, 40.0)
    );
    apply_damage_with_context(
        &mut registry,
        id,
        &DamagePayload {
            amount: 10.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        },
        DamageContext::new("test", DamageProducer::InTick),
    );
    assert_eq!(
        registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layers[0]
            .value,
        30.0
    );
    assert_eq!(
        registry
            .get_component::<HealthComponent>(id)
            .unwrap()
            .current,
        100.0
    );
    assert!(
        !registry
            .has_component_kind(id, ComponentKind::Inventory)
            .unwrap()
    );
    assert!(
        !registry
            .has_component_kind(id, ComponentKind::Weapon)
            .unwrap()
    );
    assert_eq!(registry.iter_with_kind(ComponentKind::Transform).count(), 1);
}

#[test]
fn npc_equipment_spawn_omits_unresolved_and_builtin_wield_falls_through_in_authored_order() {
    let mut guard = guard(
        json!([{"set":{"name":"kit","weapons":["rifle","missing","pistol"],"wield":"rifle"}}]),
    );
    guard.mesh.as_mut().unwrap().mounts = Some(vec![postretro_entities::MountDescriptor {
        item: "rifle".into(),
        attachments: None,
        muzzle_socket: Some("arm".into()),
        holstered: None,
    }]);
    let descriptors = descriptors(guard);
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptors, 1, None);
    let items = registry.npc_equipment(id).unwrap().items();
    assert_eq!(items.carried_weapons, ["rifle", "pistol"]);
    assert_eq!(items.wielded_weapon.as_deref(), Some("pistol"));
    let mut missing = descriptors.clone();
    missing[0].equipment.as_mut().unwrap()[0].set.wield = Some("missing".into());
    let id = spawn(&mut registry, &missing, 2, None);
    assert_eq!(
        registry
            .npc_equipment(id)
            .unwrap()
            .items()
            .wielded_weapon
            .as_deref(),
        Some("pistol")
    );
    let mut only = descriptors.clone();
    only[0].equipment.as_mut().unwrap()[0].set.weapons = vec!["rifle".into()];
    let id = spawn(&mut registry, &only, 3, None);
    assert_eq!(
        registry.npc_equipment(id).unwrap().items().wielded_weapon,
        None
    );
}

#[test]
fn npc_equipment_spawn_weighted_choices_replay_by_placement_not_spawn_order() {
    let descriptors = descriptors(guard(
        json!([{"set":{"name":"rifle","weapons":["rifle"]},"weight":3},{"set":{"name":"pistol","weapons":["pistol"]}},{"set":{"name":"off","weapons":[]},"weight":0}]),
    ));
    let run = |reverse: bool| {
        let mut registry = EntityRegistry::new();
        let mut chosen = std::collections::BTreeMap::new();
        let order: Vec<_> = if reverse {
            (0..1_000).rev().collect()
        } else {
            (0..1_000).collect()
        };
        for ordinal in order {
            let id = spawn(&mut registry, &descriptors, ordinal, None);
            chosen.insert(
                ordinal,
                registry
                    .npc_equipment(id)
                    .unwrap()
                    .items()
                    .carried_weapons
                    .clone(),
            );
        }
        chosen
    };
    let first = run(false);
    assert_eq!(first, run(true));
    let rifle = first
        .values()
        .filter(|items| items.as_slice() == ["rifle"])
        .count();
    assert!((700..=800).contains(&rifle), "3:1 sample {rifle}");
    assert!(first.values().all(|weapons| weapons.len() == 1));
}

#[test]
fn npc_equipment_spawner_uses_final_salt_before_draw_and_retains_source_key() {
    let descriptors = descriptors(guard(
        json!([{"set":{"name":"rifle","weapons":["rifle"]}},{"set":{"name":"pistol","weapons":["pistol"]}}]),
    ));
    let mut registry = EntityRegistry::new();
    let context = context(&descriptors);
    let spawner = spawner(&mut registry, 3, None);
    spawn_from_spawner_member(&mut registry, spawner, &context);
    registry.spawn(Transform::default());
    spawn_from_spawner_member(&mut registry, spawner, &context);
    for (count, id) in actors(&registry).into_iter().enumerate() {
        let equipment = registry.npc_equipment(id).unwrap();
        let seed = behavior_draw_seed(
            "grunt",
            BehaviorDrawSalt::Spawned {
                spawner: 9,
                count: count as u32,
            },
        );
        assert_eq!(equipment.spawn().draw_seed, seed);
        assert_eq!(
            registry
                .get_component::<BrainComponent>(id)
                .unwrap()
                .behavior_draws
                .seed,
            seed
        );
        assert_eq!(equipment.spawn().spawner, Some(spawner));
        let index = equipment_draw_index(seed, &[1.0, 1.0]).unwrap();
        assert_eq!(
            equipment.items().wielded_weapon.as_deref(),
            Some(["rifle", "pistol"][index])
        );
    }
    assert_eq!(actors(&registry).len(), 6);
}

#[test]
fn npc_equipment_spawner_bad_key_warns_once_per_owner_and_resets_next_level() {
    let capture = LogCapture::start();
    let descriptors = descriptors(guard(kit()));
    let mut registry = EntityRegistry::new();
    let context = context(&descriptors);
    for _ in 0..2 {
        let spawner = spawner(&mut registry, 3, Some("missingKit"));
        spawn_from_spawner_member(&mut registry, spawner, &context);
        spawn_from_spawner_member(&mut registry, spawner, &context);
        for id in actors(&registry) {
            let equipment = registry.npc_equipment(id).unwrap();
            assert_eq!(equipment.spawn().key.as_deref(), Some("missingKit"));
            assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("rifle"));
        }
        assert!(!registry.mark_npc_equipment_key_warning(spawner, "grunt", "missingKit", true));
        registry.clear_for_level_unload();
        // The next level's spawner gets a new id, so the second warning alone
        // cannot show the reset: probe this spawner's own mark.
        assert!(
            registry.mark_npc_equipment_key_warning(spawner, "grunt", "missingKit", true),
            "level unload clears the warning mark"
        );
    }
    let warnings: Vec<_> = capture
        .records()
        .into_iter()
        .filter(|record| record.message.contains("equipment key"))
        .collect();
    assert_eq!(warnings.len(), 2);
    for warning in warnings {
        for text in ["closet", "grunt", "missingKit"] {
            assert!(warning.message.contains(text), "{}", warning.message);
        }
    }
}

// Regression: a blank key was read as a set name, so it warned that the set
// was unknown before drawing; a padded key missed its set and drew instead.
#[test]
fn npc_equipment_spawn_blank_key_draws_without_warning_and_padded_key_selects_its_set() {
    let capture = LogCapture::start();
    let declared = descriptors(guard(kit()));
    let mut registry = EntityRegistry::new();
    for (ordinal, key) in [(1, ""), (2, "  ")] {
        let id = spawn(&mut registry, &declared, ordinal, Some(key));
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.spawn().key, None);
        assert_eq!(
            equipment.items().carried_weapons,
            ["rifle"],
            "the draw skips the weight-0 set"
        );
    }
    let id = spawn(&mut registry, &declared, 3, Some(" kit "));
    let equipment = registry.npc_equipment(id).unwrap();
    assert_eq!(equipment.spawn().key.as_deref(), Some("kit"));
    assert_eq!(equipment.items().carried_weapons, ["rifle", "pistol"]);
    let mut legacy = guard(kit());
    legacy.equipment = None;
    spawn(&mut registry, &descriptors(legacy), 4, Some(""));
    assert!(
        capture
            .records()
            .iter()
            .all(|record| !record.message.contains("equipment key")),
        "a blank or padded key logs no selection warning"
    );
}

#[test]
fn npc_equipment_spawner_blank_key_draws_per_npc_without_warning() {
    let capture = LogCapture::start();
    let descriptors = descriptors(guard(
        json!([{"set":{"name":"rifle","weapons":["rifle"]}},{"set":{"name":"pistol","weapons":["pistol"]}}]),
    ));
    let mut registry = EntityRegistry::new();
    let context = context(&descriptors);
    let spawner = spawner(&mut registry, 3, Some(""));
    spawn_from_spawner_member(&mut registry, spawner, &context);
    for (count, id) in actors(&registry).into_iter().enumerate() {
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.spawn().key, None);
        let seed = behavior_draw_seed(
            "grunt",
            BehaviorDrawSalt::Spawned {
                spawner: 9,
                count: count as u32,
            },
        );
        let index = equipment_draw_index(seed, &[1.0, 1.0]).unwrap();
        assert_eq!(
            equipment.items().wielded_weapon.as_deref(),
            Some(["rifle", "pistol"][index]),
            "each copy draws from its own seed"
        );
    }
    assert_eq!(actors(&registry).len(), 3);
    assert!(
        capture
            .records()
            .iter()
            .all(|record| !record.message.contains("equipment key"))
    );
}

#[test]
fn npc_equipment_spawn_legacy_carries_attack_weapons_and_keeps_original_key_for_reload() {
    let capture = LogCapture::start();
    let mut legacy = guard(kit());
    legacy.equipment = None;
    // The fixture's attack spelling is not part of this rule: supply one explicit weapon row.
    std::sync::Arc::make_mut(legacy.behavior.as_mut().unwrap())
        .attacks
        .insert(
            "legacyShot".into(),
            serde_json::from_value(json!({"weapon":"rifle"})).unwrap(),
        );
    let descriptors = descriptors(legacy);
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptors, 3, Some("kit"));
    let equipment = registry.npc_equipment(id).unwrap();
    assert_eq!(equipment.items().carried_weapons, ["rifle"]);
    assert_eq!(equipment.spawn().key.as_deref(), Some("kit"));
    assert!(
        capture
            .records()
            .iter()
            .any(|record| record.message.contains("without equipment")
                && record.message.contains("grunt")
                && record.message.contains("kit"))
    );
}

#[test]
fn npc_equipment_spawn_default_hand_and_capacity_storage_boundaries_precede_first_hit() {
    for (capacity, expected) in [(0.0, 0.0), (1.0e300, f32::MAX)] {
        let mut descriptor = guard(kit());
        let set = &mut descriptor.equipment.as_mut().unwrap()[0].set;
        set.wield = None;
        set.layers[0].capacity = capacity;
        let descriptors = descriptors(descriptor);
        let mut registry = EntityRegistry::new();
        let id = spawn(&mut registry, &descriptors, 7, Some("kit"));
        assert_eq!(
            registry
                .npc_equipment(id)
                .unwrap()
                .items()
                .wielded_weapon
                .as_deref(),
            Some("rifle")
        );
        let layer = &registry
            .get_component::<DefenseLayersComponent>(id)
            .unwrap()
            .layers[0];
        assert_eq!((layer.capacity, layer.value), (expected, expected));
        assert!(layer.capacity.is_finite());
        apply_damage_with_context(
            &mut registry,
            id,
            &DamagePayload {
                amount: 10.0,
                impulse: glam::Vec3::ZERO,
                damage_type: None,
            },
            DamageContext::new("test", DamageProducer::InTick),
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(id)
                .unwrap()
                .current,
            if capacity == 0.0 { 90.0 } else { 100.0 }
        );
    }
}

#[test]
fn npc_equipment_spawn_presence_tracks_declaration_including_empty_sets() {
    let mut registry = EntityRegistry::new();
    let declared = descriptors(guard(
        serde_json::json!([{"set":{"name":"empty","weapons":[]}}]),
    ));
    let id = spawn(&mut registry, &declared, 1, None);
    let state = registry.npc_equipment(id).unwrap();
    assert!(state.has_declared_equipment());
    assert!(state.items().carried_weapons.is_empty());
    let mut implicit = descriptors(behavior_enemy_descriptor("grunt"));
    implicit[0].equipment = None;
    let id = spawn(&mut registry, &implicit, 2, None);
    assert!(!registry.npc_equipment(id).unwrap().has_declared_equipment());
}
