// Descriptor component materialization and placement-seeded NPC policies.
// See: context/lib/entity_model.md §2, §7c · context/lib/scripting.md §2

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::agent::attach_agent;
use postretro_entities::components::brain::{attach_brain_graph, validate_brain_animation_states};
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::immersion::ImmersionComponent;
use postretro_entities::components::mesh::{
    MeshAnimation, MeshComponent, ZeroPhaseStates, capsule_center_to_feet_origin_offset,
};
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_speed::{
    WeaponSpeedComponent, evaluate_weapon_speeds_now,
};
use postretro_entities::provenance::{
    DescriptorComponentKind, DescriptorProvenance, DescriptorSpawnPath, parse_bool,
};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{ARCHETYPE_TOLERANCE_STATE_FIELD, BehaviorDrawSalt, NavAgentParams};
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

use super::super::host_replicated::descriptor_carries_brain;
use super::{
    DEFAULT_AGENT_PARAMS, MapEntity, ai_capsule_center_from_feet_offset,
    apply_emitter_kvp_overrides, apply_light_kvp_overrides, descriptor_body_frame,
    descriptor_light_component,
};

pub(crate) struct DescriptorSpawnInputs<'a> {
    pub attach_weapon: bool,
    pub spawn_path: DescriptorSpawnPath,
    pub agent_params: Option<NavAgentParams>,
    pub known_weapons: &'a BTreeSet<String>,
    pub draw_salt: Option<BehaviorDrawSalt>,
    pub spawner: Option<EntityId>,
}

/// Attach descriptor components to an already-spawned entity. `initial_*` KVP
/// overrides are applied to `emitter` and `light` before attachment;
/// `movement` receives descriptor values verbatim. Weapon attachment is opt-in
/// because direct map placements may be otherwise-placeable without becoming
/// wieldable instances.
/// The light is always forced dynamic regardless of the descriptor's
/// `is_dynamic` field (baked indirect lighting is not supported for
/// descriptor-spawned lights), with a `warn!` if the descriptor had it set to
/// `false`.
pub(crate) fn attach_descriptor_components(
    registry: &mut EntityRegistry,
    id: EntityId,
    descriptor: &EntityTypeDescriptor,
    entity: &MapEntity,
    inputs: DescriptorSpawnInputs<'_>,
) {
    let DescriptorSpawnInputs {
        attach_weapon,
        spawn_path,
        agent_params,
        known_weapons,
        draw_salt,
        spawner,
    } = inputs;
    let draw_salt = draw_salt.unwrap_or_else(|| placement_draw_salt(id, entity));
    let identity = descriptor
        .canonical_name
        .as_deref()
        .unwrap_or(&entity.classname);
    super::super::npc_equipment::equip_at_spawn(
        registry,
        id,
        descriptor,
        entity,
        known_weapons,
        postretro_foundation::behavior_draw_seed(identity, draw_salt),
        spawner,
    );
    let mut owned_components = BTreeSet::new();
    let mut map_overrides = BTreeSet::new();

    if let Some(emitter) = descriptor.emitter.clone() {
        let mut component = emitter;
        map_overrides.extend(apply_emitter_kvp_overrides(&mut component, entity));
        // `set_component` only fails on a stale id — the id was just returned.
        let _ = registry.set_component(id, component);
        owned_components.insert(DescriptorComponentKind::Emitter);
    }

    if let Some(light_desc) = descriptor.light.clone() {
        let mut light_desc = light_desc;
        map_overrides.extend(apply_light_kvp_overrides(&mut light_desc, entity));

        if !light_desc.is_dynamic {
            log::warn!(
                "[Loader] {origin}: descriptor-spawned light `{cls}` was authored \
                 `is_dynamic = false`; forcing dynamic (baked indirect not supported \
                 for descriptor-spawned lights)",
                origin = entity.diagnostic_origin(),
                cls = entity.classname,
            );
        }

        let component = descriptor_light_component(&light_desc, entity.origin);
        let _ = registry.set_component(id, component);
        owned_components.insert(DescriptorComponentKind::Light);
    }

    if let Some(movement_desc) = descriptor.movement.as_ref() {
        let mut component = PlayerMovementComponent::from_descriptor(movement_desc);
        if let Some(states) = descriptor.life_states.as_ref() {
            let (id, profile) = states.initial_state();
            postretro_foundation::enter_life_state(
                &mut component,
                id,
                profile,
                states.table_revision,
            );
        }
        let _ = registry.set_component(id, component);
        // Dry until host movement's first tick writes the resolved immersion.
        let _ = registry.set_component(id, ImmersionComponent::default());
        owned_components.insert(DescriptorComponentKind::Movement);
    }

    if let Some(component) = descriptor_mesh_component_with_equipment(
        descriptor,
        agent_params,
        registry
            .npc_equipment(id)
            .map(|equipment| equipment.items()),
    ) {
        let component = component.with_body_frame(descriptor_body_frame(descriptor, spawn_path));
        let _ = registry.set_component(id, component);
        owned_components.insert(DescriptorComponentKind::Mesh);
    }

    if let Some(health_desc) = descriptor.health.as_ref() {
        let mut component = HealthComponent::from_descriptor(health_desc);
        let origin_shift = ai_capsule_center_from_feet_offset(descriptor, agent_params);
        if let Some(hitbox) = component.hitbox.as_mut() {
            hitbox.offset -= origin_shift;
        }
        let _ = registry.set_component(id, component);
        // Layers spawn full beside the health they drain before, at the
        // capacity their parameters evaluate to now: a hit on the spawn tick
        // drains the layer, not health.
        if let Some(mut layers) =
            postretro_entities::components::defense_layers::DefenseLayersComponent::from_descriptor(
                health_desc,
            )
        {
            layers.descriptor = descriptor.canonical_name.clone();
            if let Some(equipment) = registry.npc_equipment(id) {
                for layer in &mut layers.layers {
                    if let Some(capacity) = equipment.items().layer_capacities.get(&layer.name) {
                        layer.capacity = super::super::npc_equipment::layer_capacity(*capacity);
                    }
                }
            }
            if let Some(source) = registry.defense_parameters().cloned() {
                source.evaluate(registry, id, &mut layers);
            }
            layers.fill();
            let _ = registry.set_component(id, layers);
        }
        owned_components.insert(DescriptorComponentKind::Health);
    }

    if let Some(touchable_desc) = descriptor.touchable.as_ref() {
        let _ = registry.set_component(id, TouchableComponent::from_descriptor(touchable_desc));
        owned_components.insert(DescriptorComponentKind::Touchable);
    }

    crate::sim::allegiance::stamp_spawn_faction(registry, id, spawn_path, Some(descriptor));

    // A behavior graph materializes the engine-owned brain AND a movable
    // navigation agent (the tick drives the agent each tick).
    //
    // The agent's capsule is seeded from the navmesh's baked `NavAgentParams`
    // (passed down from the attach call site — never read inside the component).
    // When the map has no navmesh (`agent_params == None`), the capsule falls
    // back to an engine default and the agent simply cannot path. Move speed
    // comes from the graph. After both components land, the brain's state →
    // animation-state map is validated against the entity's mesh
    // (cross-component: neither block could see the mesh at its own parse).
    let brain_move_speed = if let Some(behavior) = descriptor.behavior.as_ref() {
        let _ = attach_brain_graph(registry, id, Arc::clone(behavior));
        Some(behavior.move_speed)
    } else {
        None
    };
    if let Some(move_speed) = brain_move_speed {
        let aggro_armed = ai_aggro_armed_on_spawn(entity);
        let home_anchor = registry
            .get_component::<Transform>(id)
            .expect("newly spawned descriptor entity carries a Transform")
            .position;
        if let Ok(mut brain) = registry
            .get_component::<postretro_entities::components::brain::BrainComponent>(id)
            .cloned()
        {
            brain.aggro_armed = aggro_armed;
            brain.always_active = always_active_on_spawn(entity);
            brain.home_anchor = home_anchor;
            brain.seed_identity(
                descriptor
                    .canonical_name
                    .as_deref()
                    .unwrap_or(&entity.classname),
                draw_salt,
            );
            let _ = registry.set_component(id, brain);
        }
        if registry.is_npc(id) {
            registry.bind_npc_life_states(id, descriptor.life_states.as_ref(), None);
            if keep_corpse_on_spawn(entity) {
                registry.set_keep_corpse(id);
            }
        }
        if let Some(tolerance) = descriptor.tolerance {
            registry
                .entity_state_mut(id)
                .expect("newly spawned descriptor entity carries entity state")
                .set(ARCHETYPE_TOLERANCE_STATE_FIELD, tolerance);
        }

        let params = agent_params.unwrap_or(DEFAULT_AGENT_PARAMS);
        let _ = attach_agent(registry, id, &params, move_speed);
        if let Ok(mut agent) = registry
            .get_component::<postretro_entities::components::agent::AgentComponent>(id)
            .cloned()
        {
            agent.set_movement(&descriptor.npc_shared_movement());
            let _ = registry.set_component(id, agent);
        }

        // Warn-once per undeclared animation-state name; the tick keeps the prior
        // animation for those states. Called here for its spawn-time side
        // effects — the return value (unmapped state names) is not consumed; the
        // tick handles `UnknownState` at tick time. It also reconciles the
        // graph's rest animation with the mesh's `defaultState`, which is why it
        // runs AFTER the mesh block above has attached the mesh.
        let _ = validate_brain_animation_states(registry, id);
    }

    // After the tolerance seed above, which an expression may read. A switch
    // or reload begun on the spawn tick already runs at these speeds.
    if let Some(speeds) = descriptor.weapon_speed.as_ref() {
        let _ = registry.set_component(
            id,
            WeaponSpeedComponent::from_descriptor(speeds, descriptor.canonical_name.as_deref()),
        );
        evaluate_weapon_speeds_now(registry, id);
    }

    if attach_weapon && let Some(weapon_desc) = descriptor.weapon.as_ref() {
        let component = WeaponComponent::from_descriptor_with_canonical(
            weapon_desc,
            descriptor.canonical_name.as_deref(),
        );
        let _ = registry.set_component(id, component);
        owned_components.insert(DescriptorComponentKind::Weapon);
    }

    if let Some(canonical_name) = descriptor.canonical_name.clone() {
        let provenance = DescriptorProvenance {
            canonical_name,
            owned_components,
            map_overrides,
            spawn_path,
        };
        let _ = registry.set_component(id, provenance);
    }

    if descriptor
        .health
        .as_ref()
        .is_some_and(|health| health.max_expr.is_some())
    {
        registry.set_health_pending_settle(
            id,
            postretro_entities::components::health::HealthPendingSettle::Fill,
        );
        postretro_entities::components::health::settle_health_now(registry, id, |_| {});
    }

    if descriptor.movement.is_some() {
        let vocab = registry.resources().clone();
        let _ =
            registry.set_component(id, postretro_entities::AmmoReserve::from_vocabulary(&vocab));
        postretro_entities::components::ammo_reserve::settle_resources_now(registry, id, |_| {});
    }
}

/// The behavior draw salt a descriptor spawn knows at attach: its authored
/// entity index. A runtime spawner supplies its final placement/count salt
/// before attach (`spawner.rs`). A synthetic placement with no
/// map ordinal falls back to the entity's registry id, the nearest identity
/// that is replay-stable under a fixed spawn order.
fn placement_draw_salt(id: EntityId, entity: &MapEntity) -> BehaviorDrawSalt {
    entity.map_ordinal.map_or(
        BehaviorDrawSalt::Entity(id.to_raw()),
        BehaviorDrawSalt::Placement,
    )
}

/// [`descriptor_mesh_component_with_equipment`] with no instance items: the
/// connected client's materialize, before the carried items arrive, and
/// non-NPC callers. A local NPC spawn passes its canonical items instead.
pub(crate) fn descriptor_mesh_component(
    descriptor: &EntityTypeDescriptor,
    agent_params: Option<NavAgentParams>,
) -> Option<MeshComponent> {
    descriptor_mesh_component_with_equipment(descriptor, agent_params, None)
}

/// Materialize the descriptor-owned mesh presentation shared by local spawns
/// and connected-client remote enemies. Descriptor state maps already carry
/// validated `travelSpeed` overrides; this seam also applies the shared
/// absent-`speedScale` default and capsule-center-to-feet render-origin offset
/// for AI and movement pawns. It leaves the body frame at `Model`: a movement
/// descriptor alone cannot tell a pawn from a world copy, so the step that
/// knows the body is a pawn sets the frame ([`descriptor_body_frame`] on the
/// host, the viewer-role step on a client).
///
/// `equipment` is the instance's carried items, and its mounts compose from
/// them. `None` means no instance metadata: an NPC then mounts the legacy
/// attack-weapon list, even when its descriptor declares `equipment`
/// (`npc_mounts::compose_carried_attachments`).
pub(crate) fn descriptor_mesh_component_with_equipment(
    descriptor: &EntityTypeDescriptor,
    agent_params: Option<NavAgentParams>,
    equipment: Option<&postretro_entities::NpcEquipmentItems>,
) -> Option<MeshComponent> {
    let mesh_desc = descriptor.mesh.as_ref()?;
    let origin_offset = if let Some(movement) = descriptor.movement.as_ref() {
        // Player transforms are their collision-capsule centers, while player
        // meshes are authored at their feet. `half_height` names the distance
        // from the center to each spherical-cap center, so the total capsule
        // height is twice `(half_height + radius)`.
        let capsule = &movement.capsule;
        capsule_center_to_feet_origin_offset(
            capsule.radius,
            2.0 * (capsule.half_height + capsule.radius),
        )
    } else if descriptor_carries_brain(descriptor) {
        let params = agent_params.unwrap_or(DEFAULT_AGENT_PARAMS);
        capsule_center_to_feet_origin_offset(params.radius, params.height)
    } else {
        Vec3::ZERO
    };
    let mut component = match &mesh_desc.default_state {
        Some(default_state) => MeshComponent::animated(
            mesh_desc.model.clone(),
            MeshAnimation::new(mesh_desc.animations.clone(), default_state.clone())
                .with_speed_scale(mesh_desc.speed_scale())
                .with_zero_phase_states(ZeroPhaseStates::of(
                    descriptor
                        .behavior
                        .as_deref()
                        .into_iter()
                        .flat_map(postretro_foundation::repeating_release_states),
                )),
        ),
        None => MeshComponent::stateless(mesh_desc.model.clone()),
    };
    // Descriptor maps are unordered. Give the component a stable attachment
    // order so later presentation collection is deterministic across runs.
    component.attachments =
        super::super::npc_mounts::compose_carried_attachments(descriptor, mesh_desc, equipment);
    Some(
        component
            .with_origin_offset(origin_offset)
            .with_shadow_bias_scale(mesh_desc.shadow_bias_scale)
            .with_shadow_only(mesh_desc.shadow_only)
            .with_glow(mesh_desc.glow.clone()),
    )
}

/// A placed NPC's `always_active` key: forced on or off, or the archetype's
/// value when absent. `prl-build` refuses any other value; a PRL carrying one
/// anyway logs an error and takes the archetype's value.
fn always_active_on_spawn(
    entity: &MapEntity,
) -> postretro_entities::components::brain::AlwaysActive {
    use postretro_entities::components::brain::AlwaysActive;
    let Some(raw) = entity.key_values.get("always_active") else {
        return AlwaysActive::FromArchetype;
    };
    AlwaysActive::from_placement_key(raw).unwrap_or_else(|| {
        log::error!(
            "[Loader] {}: `always_active` value `{raw}` is not 0 or 1; using the archetype's \
             `alwaysActive`",
            entity.diagnostic_origin(),
        );
        AlwaysActive::FromArchetype
    })
}

/// Read the corpse-budget exemption shared by enemies and spawners.
pub(in super::super) fn keep_corpse_on_spawn(entity: &MapEntity) -> bool {
    let Some(raw) = entity.key_values.get("keep_corpse") else {
        return false;
    };
    match raw.trim() {
        "1" => true,
        "0" => false,
        _ => {
            log::error!(
                "[Loader] {}: `keep_corpse` value `{raw}` is not 0 or 1; counting corpses toward the budget",
                entity.diagnostic_origin(),
            );
            false
        }
    }
}

/// Seed an AI brain's aggro gate from a map placement.
///
/// This deliberately consumes the bare `enabled_on_spawn` KVP instead of the
/// usual `initial_*` descriptor-override namespace: it is a set-piece gate,
/// not descriptor-owned gameplay tuning. The descriptor refresh planner does
/// not replace `BrainComponent`, so a hot descriptor reload preserves this
/// placement-seeded host state rather than reopening a sealed enemy.
fn ai_aggro_armed_on_spawn(entity: &MapEntity) -> bool {
    // Left out means open. No word of it: a horde would log a line an NPC, on
    // the frames that place it.
    let Some(raw) = entity.key_values.get("enabled_on_spawn") else {
        return true;
    };
    match parse_bool(raw) {
        Some(value) => value,
        None => {
            log::warn!(
                "[Loader] {}: AI enemy `enabled_on_spawn` value `{raw}` is not boolean; \
                 defaulting aggro gate open",
                entity.diagnostic_origin(),
            );
            true
        }
    }
}
