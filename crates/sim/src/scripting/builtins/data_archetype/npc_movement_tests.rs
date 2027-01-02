// Tests: an authored descriptor with `behavior` and `movement` spawns as an
// NPC in every respect, moving by that block.

use std::collections::BTreeSet;

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{
    ComponentKind, DescriptorSpawnPath, EntityId, EntityRegistry, EntityTypeDescriptor, NpcBody,
};
use postretro_foundation::{FACTION_STATE_FIELD, KnockbackResponse, SlopeParams};
use postretro_scripting_core::data_descriptors::entity_descriptor_from_lua;
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};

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
    assert_eq!(agent.slopes.climb_angle, 35.0);
}

#[test]
fn an_npc_without_a_movement_block_moves_by_the_defaults() {
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &brute(""));

    assert!(registry.is_npc(id));
    let agent = registry.get_component::<AgentComponent>(id).unwrap();
    assert_eq!(agent.knockback, KnockbackResponse::default());
    assert_eq!(agent.authored_spacing_radius, None);
    assert_eq!(*agent.slopes, SlopeParams::default());
}

#[test]
fn a_reload_rewrites_how_a_live_npc_moves_and_nothing_else_about_it() {
    let spawned = brute("movement = { slopes = { climbAngle = 35 }, spacingRadius = 0.8 },");
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &spawned);
    let mut walking = registry
        .get_component::<AgentComponent>(id)
        .unwrap()
        .clone();
    walking.path = vec![Vec3::X, Vec3::X * 4.0];
    walking.destination = Some(Vec3::X * 4.0);
    walking.planned_destination = walking.destination;
    walking.knockback_velocity = Vec3::Z;
    registry.set_component(id, walking.clone()).unwrap();

    let mut reload = |old: &EntityTypeDescriptor, movement: &str| {
        let mut new = brute(movement);
        std::sync::Arc::make_mut(new.behavior.as_mut().unwrap()).move_speed = 9.0;
        let plan = plan_descriptor_refresh(
            std::slice::from_ref(old),
            std::slice::from_ref(&new),
            &registry,
        );
        let applied = apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        assert!(applied.changed_movement_entities.is_empty(), "no player's");
        let agent = registry
            .get_component::<AgentComponent>(id)
            .unwrap()
            .clone();
        (new, agent, applied.applied_actions)
    };

    // A new distance alone leaves the route it holds.
    let (edited, agent, _) = reload(
        &spawned,
        "movement = { slopes = { climbAngle = 35 }, knockback = { scale = 0.5 }, spacingRadius = 1.2 },",
    );
    walking.knockback.scale = 0.5;
    walking.authored_spacing_radius = Some(1.2);
    assert_eq!(agent, walking);

    // New slopes owe it a plan. A dropped entry returns to its default.
    let (edited, agent, _) = reload(&edited, "movement = { slopes = { climbAngle = 60 } },");
    walking.knockback = KnockbackResponse::default();
    walking.authored_spacing_radius = None;
    walking.slopes = std::sync::Arc::new(SlopeParams {
        climb_angle: 60.0,
        ..SlopeParams::default()
    });
    walking.planned_destination = None;
    assert_eq!(agent, walking);

    // So does the whole block.
    let (dropped, agent, _) = reload(&edited, "");
    walking.slopes = Default::default();
    assert_eq!(agent, walking);
    let (_, agent, actions) = reload(&dropped, "");
    assert_eq!(agent, walking);
    assert_eq!(actions, 0, "an unchanged block does nothing");
}

#[test]
fn a_reload_that_drops_behavior_leaves_a_live_npc_moving_as_it_was() {
    let spawned = brute("movement = { slopes = { climbAngle = 35 } },");
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &spawned);
    let mut prop = spawned.clone();
    prop.behavior = None;
    prop.npc_movement = None;
    let plan = plan_descriptor_refresh(&[spawned], &[prop], &registry);
    apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
    let agent = registry.get_component::<AgentComponent>(id).unwrap();
    assert_eq!(agent.slopes.climb_angle, 35.0);
}
