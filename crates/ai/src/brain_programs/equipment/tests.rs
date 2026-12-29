use super::*;
use crate::alloc_probe::AllocSnapshot;
use crate::brain_programs::BrainPrograms;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::data_descriptors::{MeshDescriptor, MountDescriptor};
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{NpcEquipmentItems, NpcEquipmentSpawn, Transform};
use postretro_foundation::{BindingScope, IrType, IrValue};
use serde_json::json;
use std::collections::HashSet;

fn descriptor(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        canonical_name: Some(name.into()),
        faction: None,
        tolerance: None,
        ghost: false,
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        life_states: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}
fn weapon(name: &str) -> EntityTypeDescriptor {
    let mut entity = descriptor(name);
    entity.weapon = Some(serde_json::from_value(json!({"damage":1,"range":20,"resolution":"projectile",
        "primary":{"trigger":"press","recoveryMs":100,"steps":[{"kind":"shot"}]},
        "projectile":{"speed":20,"radius":0.1,"lifetimeMs":1000,"visual":{"body":{"kind":"sprite","sprite":"fx/bolt.png"}}}
    })).unwrap());
    entity
}
fn setup(
    canonical: bool,
) -> (
    EntityRegistry,
    EntityId,
    BrainPrograms,
    Vec<EntityTypeDescriptor>,
) {
    let graph: BehaviorGraphDescriptor =
        serde_json::from_value(json!({"moveSpeed":1,"initial":"idle",
        "activities":{"idle":{"animation":"idle","motion":"hold"},
            "draw":{"animation":"draw","motion":"hold","action":{"wield":"pistol"}},
            "shot":{"animation":"fire","motion":"hold","action":{"attack":"shot"}}},
        "transitions":{},"attacks":{"shot":{"weapon":"rifle"},"cannonShot":{"weapon":"cannon"},
            "claw":{"strike": { "name": "strike", "arc": 90, "reach": 2, "damage": 2 }}}}))
        .unwrap();
    let mut rig = descriptor("guard");
    rig.behavior = Some(std::sync::Arc::new(graph.clone()));
    rig.mesh = Some(MeshDescriptor {
        model: "guard.gltf".into(),
        shadow_only: false,
        shadow_bias_scale: 1.0,
        attachments: Default::default(),
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: Some(vec![MountDescriptor {
            item: "cannon".into(),
            attachments: None,
            holstered: None,
            muzzle_socket: Some("tip".into()),
        }]),
        glow: None,
    });
    let descriptors = vec![rig, weapon("rifle"), weapon("pistol"), weapon("cannon")];
    let mut registry = EntityRegistry::new();
    let actor = registry.spawn(Transform::default());
    registry
        .set_component(actor, BrainComponent::from_graph(&graph))
        .unwrap();
    registry
        .set_component(
            actor,
            DescriptorProvenance {
                canonical_name: "guard".into(),
                owned_components: Default::default(),
                map_overrides: Default::default(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
            },
        )
        .unwrap();
    if canonical {
        registry
            .install_npc_equipment(
                actor,
                NpcEquipmentItems {
                    carried_weapons: vec!["rifle".into(), "pistol".into(), "cannon".into()],
                    wielded_weapon: Some("rifle".into()),
                    worn_gear: Vec::new(),
                    layer_capacities: Default::default(),
                },
                NpcEquipmentSpawn {
                    draw_seed: 7,
                    key: None,
                    spawner: None,
                },
            )
            .unwrap();
    }
    let mut programs = BrainPrograms::new();
    programs.sync(&registry, &descriptors, 1, &mut HashSet::new());
    (registry, actor, programs, descriptors)
}
fn read(programs: &mut BrainPrograms, actor: EntityId, name: &str) -> bool {
    // Production guards bind before the actor snapshot is seeded.
    let input = programs.scope_mut().resolve_input(name).unwrap();
    assert_eq!(input.ir_type, IrType::Bool);
    programs
        .with_entry_scope(actor, |_, scope| {
            scope.read(&input.handle) == IrValue::Bool(true)
        })
        .unwrap()
}

#[test]
fn npc_equipment_guards_read_canonical_carried_hand_and_builtin_not_attack_list() {
    let (_, actor, mut programs, _) = setup(true);
    assert!(read(&mut programs, actor, "@carries.rifle"));
    assert!(
        read(&mut programs, actor, "@carries.pistol"),
        "carried pistol has no graph attack"
    );
    assert!(read(&mut programs, actor, "@wields.rifle"));
    assert!(!read(&mut programs, actor, "@wields.pistol"));
    assert!(read(&mut programs, actor, "@wields.cannon"));
    assert!(!read(&mut programs, actor, "@carries.missing"));
    let bound = programs.get(actor).unwrap();
    assert!(bound.can_enter_wield("pistol"));
    assert!(!bound.can_enter_wield("rifle"));
    assert!(!bound.can_enter_wield("cannon"));
    assert!(!bound.can_enter_wield("missing"));
    assert!(
        bound.attack_available("claw")
            && bound.attack_available("shot")
            && bound.attack_available("cannonShot")
    );
}

#[test]
fn npc_equipment_switch_gates_hand_but_not_builtin_and_separates_wield_entry_from_survival() {
    let (mut registry, actor, mut programs, _) = setup(true);
    registry.begin_npc_equipment_switch(actor, "pistol", None);
    programs.refresh_equipment_state(&registry);
    let bound = programs.get(actor).unwrap();
    assert!(!bound.attack_available("shot"));
    assert!(bound.attack_available("cannonShot"));
    assert!(!bound.can_enter_wield("rifle") && !bound.can_enter_wield("pistol"));
    assert!(
        bound.keeps_wield_activity("pistol"),
        "existing target activity survives the no-op entry gate"
    );
    assert!(!read(&mut programs, actor, "@wields.rifle"));
    assert!(!read(&mut programs, actor, "@wields.pistol"));
    assert!(read(&mut programs, actor, "@wields.cannon"));
    registry.finish_npc_equipment_lower(actor).unwrap();
    programs.refresh_equipment_state(&registry);
    assert!(
        !read(&mut programs, actor, "@wields.pistol"),
        "raising is not ready even after target clears"
    );
    let bound = programs.get(actor).unwrap();
    assert!(bound.keeps_wield_activity("pistol"));
    assert!(
        bound.can_enter_wield("rifle"),
        "mid-raise retarget uses shared local request policy"
    );
    registry.finish_npc_equipment_raise(actor);
    programs.refresh_equipment_state(&registry);
    assert!(read(&mut programs, actor, "@wields.pistol"));
    assert!(!programs.get(actor).unwrap().attack_available("shot"));
}

#[test]
fn npc_equipment_script_priority_refreshes_without_revision_and_clears_next_host_tick() {
    let (mut registry, actor, mut programs, _) = setup(true);
    let revision = registry.npc_equipment(actor).unwrap().revision();
    registry.mark_npc_equipment_script_step(actor);
    assert_eq!(registry.npc_equipment(actor).unwrap().revision(), revision);
    programs.refresh_equipment_state(&registry);
    assert!(!programs.get(actor).unwrap().can_enter_wield("pistol"));
    registry.advance_host_tick();
    programs.refresh_equipment_state(&registry);
    assert!(programs.get(actor).unwrap().can_enter_wield("pistol"));
}

#[test]
fn npc_equipment_native_fallback_and_first_descriptor_catalog_match_runtime_lookup() {
    let (registry, actor, mut programs, descriptors) = setup(false);
    assert!(read(&mut programs, actor, "@carries.rifle"));
    assert!(!read(&mut programs, actor, "@carries.pistol"));
    assert!(read(&mut programs, actor, "@wields.rifle"));
    assert!(read(&mut programs, actor, "@wields.cannon"));
    assert!(programs.get(actor).unwrap().is_builtin_weapon("cannon"));
    let (registry2, actor2, mut programs2, _) = setup(true);
    let mut shadowed = vec![descriptor("pistol")];
    shadowed.extend(descriptors);
    programs2.sync(&registry2, &shadowed, 2, &mut HashSet::new());
    assert!(read(&mut programs2, actor2, "@carries.pistol"));
    assert!(
        !programs2.get(actor2).unwrap().can_enter_wield("pistol"),
        "first nonweapon descriptor blocks resolution"
    );
    // No same-generation descriptor rebinding is needed by a snapshot refresh.
    programs.refresh_equipment_state(&registry);
    assert!(programs.get(actor).unwrap().attack_available("shot"));
}

#[test]
fn npc_equipment_snapshot_guard_refresh_and_entry_predicates_allocate_nothing_when_stable() {
    let (mut registry, actor, mut programs, _) = setup(true);
    assert!(read(&mut programs, actor, "@carries.pistol"));
    assert!(read(&mut programs, actor, "@wields.rifle"));
    registry.begin_npc_equipment_switch(actor, "pistol", None);
    programs.refresh_equipment_state(&registry); // revision change may grow retained identities
    let allocations = AllocSnapshot::arm();
    for _ in 0..16 {
        programs.refresh_equipment_state(&registry);
        assert!(read(&mut programs, actor, "@carries.pistol"));
        assert!(!read(&mut programs, actor, "@wields.rifle"));
        let bound = programs.get(actor).unwrap();
        assert!(bound.attack_available("cannonShot"));
        assert!(!bound.can_enter_wield("pistol"));
        assert!(bound.keeps_wield_activity("pistol"));
    }
    assert_eq!(allocations.allocs_since(), 0);
}
