use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::materialize_equipment_fixture;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};
use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::{NpcEquipmentRequest, NpcWeaponOperation};
use serde_json::json;

fn fixture() -> (EntityRegistry, Vec<EntityTypeDescriptor>, EntityId) {
    let mut guard = behavior_enemy_descriptor("guard");
    guard.mesh = None;
    guard.health=Some(serde_json::from_value(json!({"max":100,"layers":[{"layer":{"kind":"defenseLayer","name":"armor"},"capacity":10}]})).unwrap());
    guard.equipment=Some(serde_json::from_value(json!([
        {"set":{"name":"rifle","weapons":["rifle"]}},
        {"set":{"name":"pistol","weapons":["pistol"]}},
        {"set":{"name":"both","weapons":["rifle","pistol","plasma"],"wield":"pistol","gear":["visor"],"layers":[{"layer":"armor","capacity":40}]}},
        {"set":{"name":"sameCapacity","weapons":["rifle","pistol"],"layers":[{"layer":"armor","capacity":40}]}}
    ])).unwrap());
    let mut descriptors = vec![guard];
    for name in ["rifle", "pistol", "plasma"] {
        let mut weapon = behavior_enemy_descriptor(name);
        weapon.behavior = None;
        weapon.health = None;
        weapon.mesh = None;
        weapon.weapon = Some(serde_json::from_value(json!({"damage":1,"range":20,"resolution":"projectile",
            "primary":{"trigger":"press","recoveryMs":100,"steps":[{"kind":"shot"}]},
            "projectile":{"speed":20,"radius":0.1,"lifetimeMs":1000,"visual":{"body":{"kind":"sprite","sprite":"fx/bolt.png"}}}
        })).unwrap());
        descriptors.push(weapon);
    }
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptors, "rifle");
    (registry, descriptors, id)
}
fn spawn(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    set: &str,
) -> EntityId {
    let entity = placement("guard", &[("equipment", set), ("enabled_on_spawn", "true")]);
    materialize_equipment_fixture(
        registry,
        &descriptors[0],
        &entity,
        &resolved_weapon_names(descriptors),
    )
}
fn equip(registry: &mut EntityRegistry, id: EntityId, set: &str) {
    registry.queue_npc_equipment_request(NpcEquipmentRequest {
        subjects: vec![id],
        kind: NpcEquipmentRequestKind::Equip { set: set.into() },
    });
}
fn wield(registry: &mut EntityRegistry, id: EntityId, weapon: &str) {
    registry.queue_npc_equipment_request(NpcEquipmentRequest {
        subjects: vec![id],
        kind: NpcEquipmentRequestKind::Wield {
            weapon: weapon.into(),
        },
    });
}
fn hand(registry: &EntityRegistry, id: EntityId) -> &str {
    registry
        .npc_equipment(id)
        .unwrap()
        .items()
        .wielded_weapon
        .as_deref()
        .unwrap()
}

#[test]
fn npc_equipment_queue_apply_equip_then_wields_observe_zero_elapsed_and_player_refusals() {
    let (mut registry, descriptors, id) = fixture();
    equip(&mut registry, id, "both");
    wield(&mut registry, id, "pistol");
    wield(&mut registry, id, "rifle");
    wield(&mut registry, id, "plasma");
    assert_eq!(
        registry.npc_equipment(id).unwrap().items().carried_weapons,
        ["rifle"]
    );
    apply_requests(&mut registry, &descriptors);
    assert_eq!(
        hand(&registry, id),
        "rifle",
        "equip keeps the already carried hand"
    );
    let equipment = registry.npc_equipment(id).unwrap();
    assert_eq!(equipment.switch_target(), Some("plasma"));
    assert_eq!(equipment.script_applied_tick(), Some(registry.host_tick()));
    assert_eq!(
        registry.take_npc_weapon_operations(id),
        [
            NpcWeaponOperation::CancelSwitch,
            NpcWeaponOperation::BeginLower {
                origin: "rifle".into()
            },
            NpcWeaponOperation::BeginLower {
                origin: "rifle".into()
            }
        ]
    );
}
#[test]
fn npc_equipment_queue_apply_two_equips_preserve_remove_readd_history() {
    let (mut registry, descriptors, id) = fixture();
    let incarnation = registry
        .npc_equipment(id)
        .unwrap()
        .weapon_incarnation("rifle");
    equip(&mut registry, id, "pistol");
    equip(&mut registry, id, "rifle");
    apply_requests(&mut registry, &descriptors);
    assert_eq!(hand(&registry, id), "rifle");
    assert_ne!(
        registry
            .npc_equipment(id)
            .unwrap()
            .weapon_incarnation("rifle"),
        incarnation
    );
    assert!(!registry.npc_equipment(id).unwrap().switching());
}
#[test]
fn npc_equipment_queue_apply_noop_wield_stamps_script_priority_without_starting() {
    let (mut registry, descriptors, id) = fixture();
    registry.advance_host_tick();
    wield(&mut registry, id, "rifle");
    apply_requests(&mut registry, &descriptors);
    assert_eq!(
        registry.npc_equipment(id).unwrap().script_applied_tick(),
        Some(registry.host_tick())
    );
    assert!(!registry.npc_equipment(id).unwrap().switching());
    assert!(registry.take_npc_weapon_operations(id).is_empty());
}
#[test]
fn npc_equipment_queue_apply_stale_subject_never_retargets_reused_slot() {
    let (mut registry, descriptors, id) = fixture();
    equip(&mut registry, id, "pistol");
    registry.despawn(id).unwrap();
    let new = spawn(&mut registry, &descriptors, "rifle");
    assert_ne!(new, id);
    apply_requests(&mut registry, &descriptors);
    assert_eq!(hand(&registry, new), "rifle");
    assert_eq!(
        registry.npc_equipment(new).unwrap().script_applied_tick(),
        None
    );
}
#[test]
fn npc_equipment_queue_apply_only_changed_capacities_fill_and_removed_override_returns_to_base() {
    let (mut registry, descriptors, id) = fixture();
    equip(&mut registry, id, "both");
    apply_requests(&mut registry, &descriptors);
    if let ComponentValue::DefenseLayers(layers) = registry
        .get_component_value_mut(id, ComponentKind::DefenseLayers)
        .unwrap()
    {
        layers.layers[0].value = 7.0;
    }
    equip(&mut registry, id, "sameCapacity");
    apply_requests(&mut registry, &descriptors);
    let layer = &registry
        .get_component::<DefenseLayersComponent>(id)
        .unwrap()
        .layers[0];
    assert_eq!((layer.capacity, layer.value), (40.0, 7.0));
    equip(&mut registry, id, "rifle");
    apply_requests(&mut registry, &descriptors);
    let layer = &registry
        .get_component::<DefenseLayersComponent>(id)
        .unwrap()
        .layers[0];
    assert_eq!((layer.capacity, layer.value), (10.0, 10.0));
}

#[test]
fn npc_equipment_queue_tick_boundary_uses_old_stack_on_reaction_tick_and_new_stack_on_the_next_tick()
 {
    use super::super::*;
    use postretro_entities::components::health::{
        DamageContext, DamageProducer, HealthComponent, apply_damage_with_context,
    };
    use postretro_foundation::DamagePayload;
    let (registry, descriptors, id) = fixture();
    let registry = Rc::new(RefCell::new(registry));
    let mut progress = ProgressTracker::new();
    let mut movers = MoverTickStateTable::default();
    let mut touch = TouchSystem::default();
    let mut assist = assist::AssistState::default();
    let factions = FactionRegistry::default();
    let sentiment = RefCell::new(FactionSentimentState::default());
    let mut tick = 0;
    for _ in 0..2 {
        simulate_tick_with_presentation_aim(
            registry.clone(),
            &CollisionWorld::new(),
            &HitZoneStore::default(),
            None,
            EnvironmentView::level_only(0.0),
            false,
            0.0,
            (0.0, 0.0),
            &mut progress,
            |_, _, _, _| AiTickResult {
                events: Vec::new(),
                projectile_spawns: Vec::new(),
            },
            &[],
            &mut movers,
            &[],
            &super::super::tests::sim_command(false, false),
            |registry| {
                let mut registry = registry.borrow_mut();
                if tick == 0 {
                    equip(&mut registry, id, "both");
                }
                apply_damage_with_context(
                    &mut registry,
                    id,
                    &DamagePayload {
                        amount: 20.0,
                        ..Default::default()
                    },
                    DamageContext::new("queue-test", DamageProducer::InTick),
                );
                PostMovementCommand {
                    aim_origin: glam::Vec3::ZERO,
                    aim_direction: glam::Vec3::NEG_Z,
                }
            },
            1.0 / 60.0,
            &mut touch,
            &mut assist,
            &descriptors,
            0,
            &factions,
            &sentiment,
            &Default::default(),
            None,
            &HashMap::new(),
            &HashMap::new(),
            None,
            |_, _, _| {},
            |_| {},
            TimingGate::OFF,
        );
        tick += 1;
        if tick == 1 {
            let registry = registry.borrow();
            assert_eq!(
                registry
                    .get_component::<HealthComponent>(id)
                    .unwrap()
                    .current,
                90.0
            );
            let layer = &registry
                .get_component::<DefenseLayersComponent>(id)
                .unwrap()
                .layers[0];
            assert_eq!(
                (layer.capacity, layer.value),
                (10.0, 0.0),
                "the reaction's own tick retains the pre-equip stack"
            );
        }
    }
    let registry = registry.borrow();
    assert_eq!(tick, 2);
    assert_eq!(
        registry
            .get_component::<HealthComponent>(id)
            .unwrap()
            .current,
        90.0
    );
    let layer = &registry
        .get_component::<DefenseLayersComponent>(id)
        .unwrap()
        .layers[0];
    assert_eq!(
        (layer.capacity, layer.value),
        (40.0, 20.0),
        "the next tick's hit sees the filled new stack"
    );
}

#[path = "priority_tests.rs"]
mod priority;

#[test]
fn npc_equipment_queue_group_skips_only_settled_dead_and_warns_only_for_missing_set() {
    use postretro_entities::components::{health::HealthComponent, inventory::Inventory};
    use postretro_test_log_capture::LogCapture;
    let (mut registry, mut descriptors, alive) = fixture();
    let dead = spawn(&mut registry, &descriptors, "rifle");
    if let ComponentValue::Health(health) = registry
        .get_component_value_mut(dead, ComponentKind::Health)
        .unwrap()
    {
        health.current = 0.0;
    }
    crate::scripting_systems::health::sweep_deaths_for_test(&mut registry);
    assert!(registry.npc_death_has_settled(dead));
    let zero = spawn(&mut registry, &descriptors, "rifle");
    if let ComponentValue::Health(health) = registry
        .get_component_value_mut(zero, ComponentKind::Health)
        .unwrap()
    {
        health.current = 0.0;
    }
    assert!(!registry.npc_death_has_settled(zero));
    assert!(registry.npc_life_state_id(zero).is_none() && registry.npc_is_dead(zero));
    let held = spawn(&mut registry, &descriptors, "rifle");
    let holder = registry.spawn(postretro_entities::Transform::default());
    let mut inventory = Inventory::default();
    inventory.wieldables[9] = Some(held);
    registry.set_component(holder, inventory).unwrap();
    assert!(registry.is_inventory_owned(held));
    let mut other = descriptors[0].clone();
    other.canonical_name = Some("other".into());
    other.equipment = None;
    let missing = materialize_equipment_fixture(
        &mut registry,
        &other,
        &placement("other", &[("enabled_on_spawn", "true")]),
        &resolved_weapon_names(&descriptors),
    );
    descriptors.push(other);
    let dead_items = registry.npc_equipment(dead).unwrap().items().clone();
    let capture = LogCapture::start();
    registry.queue_npc_equipment_request(NpcEquipmentRequest {
        subjects: vec![dead, missing, alive, zero, held],
        kind: NpcEquipmentRequestKind::Equip { set: "both".into() },
    });
    apply_requests(&mut registry, &descriptors);
    assert_eq!(registry.npc_equipment(dead).unwrap().items(), &dead_items);
    assert_eq!(
        registry.npc_equipment(dead).unwrap().script_applied_tick(),
        None
    );
    assert_eq!(
        registry
            .npc_equipment(missing)
            .unwrap()
            .script_applied_tick(),
        None
    );
    // An NPC without life states is skipped once dead, though the sweep has
    // not settled it: unlike a settled corpse it never reached the latch.
    let zero_equipment = registry.npc_equipment(zero).unwrap();
    assert_ne!(zero_equipment.items().carried_weapons.len(), 3);
    assert_eq!(zero_equipment.script_applied_tick(), None);
    for id in [alive, held] {
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.items().carried_weapons.len(), 3);
        assert_eq!(equipment.items().worn_gear, ["visor"]);
        assert_eq!(equipment.script_applied_tick(), Some(registry.host_tick()));
    }
    assert_eq!(
        registry
            .get_component::<HealthComponent>(zero)
            .unwrap()
            .current,
        0.0
    );
    let warnings: Vec<_> = capture
        .records()
        .into_iter()
        .filter(|record| record.level == log::Level::Warn)
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].message.contains("other") && warnings[0].message.contains("both"));
}

#[test]
fn npc_equipment_queue_wield_skips_unsettled_dead_npc_without_life_states() {
    let (mut registry, descriptors, alive) = fixture();
    let zero = spawn(&mut registry, &descriptors, "both");
    if let ComponentValue::Health(health) = registry
        .get_component_value_mut(zero, ComponentKind::Health)
        .unwrap()
    {
        health.current = 0.0;
    }
    assert!(!registry.npc_death_has_settled(zero));
    registry.advance_host_tick();
    let before = registry.npc_equipment(zero).unwrap().items().clone();
    registry.queue_npc_equipment_request(NpcEquipmentRequest {
        subjects: vec![zero, alive],
        kind: NpcEquipmentRequestKind::Wield {
            weapon: "plasma".into(),
        },
    });
    apply_requests(&mut registry, &descriptors);
    let equipment = registry.npc_equipment(zero).unwrap();
    assert_eq!(equipment.items(), &before);
    assert_eq!(equipment.script_applied_tick(), None);
    assert!(!equipment.switching());
    assert!(registry.take_npc_weapon_operations(zero).is_empty());
    // `alive` carries only the rifle, so it warns and skips: the dead subject
    // must not have been the one that reached the carry check.
    assert_eq!(
        registry.npc_equipment(alive).unwrap().script_applied_tick(),
        None
    );
}

#[path = "impact_mount_tests.rs"]
mod impact_mount;

#[test]
fn npc_equipment_named_group_equip_then_wield_reaches_actual_apply_in_order() {
    use postretro_entities::{
        DataRegistry, GroupKind, NamedReaction, PrimitiveDescriptor, ReactionDescriptor, ScriptCtx,
    };
    use postretro_scripting_core::reaction_dispatch::fire_named_event_with_sequences;
    use postretro_scripting_core::reaction_registry::{
        ReactionPrimitiveRegistry, SystemReactionRegistry,
    };
    use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
    use postretro_test_log_capture::LogCapture;
    let (registry, descriptors, id) = fixture();
    let ctx = ScriptCtx::new();
    *ctx.registry.borrow_mut() = registry;
    let mut reactions = ReactionPrimitiveRegistry::new();
    crate::scripting::reactions::registry::register_npc_state_reaction_primitives(&mut reactions);
    let mut data = DataRegistry::new();
    data.populate_level(
        [
            ("equipNpc", json!({"set":"both"})),
            ("wieldNpc", json!({"weapon":"plasma"})),
        ]
        .into_iter()
        .map(|(primitive, args)| NamedReaction {
            name: "rearm".into(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: primitive.into(),
                kind: Some(GroupKind::Npc),
                tag: None,
                target: None,
                on_complete: None,
                args,
            }),
        })
        .collect(),
        Vec::new(),
        &[],
    );
    let capture = LogCapture::start();
    fire_named_event_with_sequences(
        "rearm",
        &data,
        &SequencedPrimitiveRegistry::new(),
        &reactions,
        &SystemReactionRegistry::new(),
        &ctx,
        None,
    );
    let later = spawn(&mut ctx.registry.borrow_mut(), &descriptors, "rifle");
    assert_eq!(
        ctx.registry
            .borrow()
            .npc_equipment(id)
            .unwrap()
            .items()
            .carried_weapons,
        ["rifle"]
    );
    apply_requests(&mut ctx.registry.borrow_mut(), &descriptors);
    let registry = ctx.registry.borrow();
    assert_eq!(
        registry.npc_equipment(id).unwrap().switch_target(),
        Some("plasma")
    );
    assert_eq!(
        registry.npc_equipment(id).unwrap().items().worn_gear,
        ["visor"]
    );
    assert_eq!(
        registry
            .npc_equipment(later)
            .unwrap()
            .items()
            .carried_weapons,
        ["rifle"]
    );
    assert!(
        registry
            .npc_equipment(later)
            .unwrap()
            .switch_target()
            .is_none()
    );
    let warnings: Vec<_> = capture
        .records()
        .into_iter()
        // The apply's own warnings; the fixture mesh's animation-state notes
        // are unrelated to the steps.
        .filter(|record| {
            record.level == log::Level::Warn && record.target == "postretro_sim::sim::npc_equipment"
        })
        .collect();
    assert!(warnings.is_empty(), "A030: {warnings:?}");
}
