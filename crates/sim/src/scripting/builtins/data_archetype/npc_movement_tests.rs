// Tests: an authored descriptor with `behavior` and `movement` spawns as an
// NPC in every respect, moving by that block.

use std::collections::BTreeSet;

use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{
    ComponentKind, DescriptorSpawnPath, EntityId, EntityRegistry, EntityTypeDescriptor, NpcBody,
};
use postretro_foundation::{FACTION_STATE_FIELD, KnockbackResponse};
use postretro_scripting_core::data_descriptors::entity_descriptor_from_lua;

use super::spawn_descriptor_instance;
use crate::scripting::builtins::data_archetype_test_fixtures::placement;

/// A brute read from Luau, with `movement` spliced into its components.
fn brute(movement: &str) -> EntityTypeDescriptor {
    let source = format!(
        r#"return {{ canonicalName = "brute", components = {{ {movement}
            behavior = {{
                initial = "idle",
                activities = {{ idle = {{ animation = "idle", motion = "hold" }} }},
                transitions = {{}},
                moveSpeed = 3,
            }},
            lifeStates = {{
                initial = "alive",
                states = {{ alive = {{}}, dead = {{ body = "corpse" }} }},
            }},
        }} }}"#
    );
    let lua = mlua::Lua::new();
    let mut descriptor = entity_descriptor_from_lua(lua.load(source).eval().unwrap()).unwrap();
    // Names a manifest resolves after it reads the descriptor.
    descriptor.faction = Some(3.0);
    descriptor.equipment = Some(
        serde_json::from_value(serde_json::json!([
            { "set": { "name": "default", "weapons": ["rifle"] } }
        ]))
        .unwrap(),
    );
    descriptor
}

fn spawn(registry: &mut EntityRegistry, descriptor: &EntityTypeDescriptor) -> EntityId {
    spawn_descriptor_instance(
        registry,
        descriptor,
        &placement("brute", &[]),
        false,
        DescriptorSpawnPath::MapPlacement,
        None,
        &BTreeSet::from(["rifle".to_string()]),
    )
    .unwrap()
}

#[test]
fn an_npc_with_a_movement_block_spawns_as_an_npc_and_moves_by_it() {
    let descriptor = brute(
        "movement = { slopes = { climbAngle = 35 }, knockback = { scale = 0.5 }, spacingRadius = 0.8 },",
    );
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptor);

    assert!(registry.is_npc(id));
    assert_eq!(
        registry.has_component_kind(id, ComponentKind::PlayerMovement),
        Ok(false)
    );
    assert_eq!(registry.npc_body(id), NpcBody::Living);
    assert!(
        registry.npc_life_state_id(id).is_some(),
        "its life states are bound as an NPC's"
    );
    assert_eq!(
        registry.npc_equipment(id).unwrap().items().carried_weapons,
        ["rifle"]
    );
    assert_eq!(
        registry
            .entity_state_mut(id)
            .unwrap()
            .get_opt(FACTION_STATE_FIELD),
        Some(3.0)
    );

    let agent = registry.get_component::<AgentComponent>(id).unwrap();
    assert_eq!(agent.move_speed, 3.0);
    assert_eq!(agent.knockback.scale, 0.5);
    assert_eq!(agent.authored_spacing_radius, Some(0.8));
}

#[test]
fn an_npc_without_a_movement_block_moves_by_the_defaults() {
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &brute(""));

    assert!(registry.is_npc(id));
    let agent = registry.get_component::<AgentComponent>(id).unwrap();
    assert_eq!(agent.knockback, KnockbackResponse::default());
    assert_eq!(agent.authored_spacing_radius, None);
}
