//! Install-time resolution and runtime `fire` execution for `item_spawn` points.
//! See: context/lib/items.md §3 · context/lib/boot_sequence.md §3

use std::collections::{BTreeSet, HashMap, HashSet};

use glam::Vec3;
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, EntityTypeDescriptor, Transform,
};
use postretro_foundation::NavAgentParams;

use crate::scripting::builtins::data_archetype::{
    DescriptorSpawnInputs, attach_descriptor_components, find_descriptor,
};
use crate::scripting::builtins::{descriptor_materializes_ai_enemy, descriptor_mesh_models};
use crate::scripting::map_entity::MapEntity;
use crate::spawner::SpawnContext;

/// Outcome of validating map-authored `item_spawn` points at level install.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ItemSpawnInstallDiagnostics {
    pub missing_item: usize,
    pub non_touchable_item: usize,
    pub enemy_item: usize,
}

impl ItemSpawnInstallDiagnostics {
    pub fn invalid_total(self) -> usize {
        self.missing_item + self.non_touchable_item + self.enemy_item
    }
}

/// Whether `active_item` is still sitting untouched on its point in the world.
pub fn item_remains_on_point(registry: &EntityRegistry, active_item: Option<EntityId>) -> bool {
    let Some(id) = active_item else {
        return false;
    };
    matches!(
        registry.has_component_kind(id, ComponentKind::Touchable),
        Ok(true)
    ) && !registry
        .is_marked_for_end_of_frame_removal(id)
        .unwrap_or(true)
}

/// Resolve every placed `item_spawn` against `descriptors`, cache valid item
/// descriptors in `spawn_context`, and materialize initial items for points
/// with `!start_empty` when `materialize_initial` is true.
pub fn resolve_item_spawns_for_level(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    agent_params: Option<NavAgentParams>,
    spawn_context: &SpawnContext,
    materialize_initial: bool,
) -> ItemSpawnInstallDiagnostics {
    let mut diagnostics = ItemSpawnInstallDiagnostics::default();
    let mut resolved_descriptors = HashMap::new();
    let mut points: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::ItemSpawn)
        .map(|(id, _)| id)
        .collect();
    points.sort_unstable();

    let known_weapons =
        crate::scripting::builtins::npc_equipment::resolved_weapon_names(descriptors);
    let mut warned_names = HashSet::new();

    for id in points {
        let mut point = registry
            .get_component::<ItemSpawnComponent>(id)
            .expect("iter_with_kind(ComponentKind::ItemSpawn) must yield ItemSpawnComponent")
            .clone();
        let Some(descriptor) = find_descriptor(descriptors, &point.item_name) else {
            diagnostics.missing_item += 1;
            if !point.item_name.is_empty()
                && warned_names.insert(("missing", point.item_name.clone()))
            {
                log::warn!(
                    "[Loader] item_spawn {id}: unknown item `{}`; it will yield nothing",
                    point.item_name
                );
            }
            point.resolved = false;
            point.active_item = None;
            let _ = registry.set_component(id, point);
            continue;
        };
        if descriptor_materializes_ai_enemy(descriptor) {
            diagnostics.enemy_item += 1;
            if warned_names.insert(("enemy", point.item_name.clone())) {
                log::warn!(
                    "[Loader] item_spawn {id}: `{}` is an AI enemy; use entity_spawner instead",
                    point.item_name
                );
            }
            point.resolved = false;
            point.active_item = None;
            let _ = registry.set_component(id, point);
            continue;
        }
        if descriptor.touchable.is_none() {
            diagnostics.non_touchable_item += 1;
            if warned_names.insert(("untouchable", point.item_name.clone())) {
                log::warn!(
                    "[Loader] item_spawn {id}: `{}` has no `touchable` component; it will yield nothing",
                    point.item_name
                );
            }
            point.resolved = false;
            point.active_item = None;
            let _ = registry.set_component(id, point);
            continue;
        }

        let canonical_name = descriptor
            .canonical_name
            .as_ref()
            .expect("find_descriptor matches only descriptors with canonical names")
            .clone();
        resolved_descriptors.insert(canonical_name, descriptor.clone());
        point.resolved = true;
        point.active_item =
            if materialize_initial && !point.start_empty && spawn_context.runtime_spawn_authority()
            {
                let point_transform = *registry
                    .get_component::<Transform>(id)
                    .expect("item_spawn carries Transform");
                spawn_item_instance(
                    registry,
                    point_transform,
                    descriptor,
                    agent_params,
                    &known_weapons,
                    DescriptorSpawnPath::MapPlacement,
                    spawn_context,
                    false,
                )
            } else {
                None
            };
        let _ = registry.set_component(id, point);
    }

    spawn_context.replace_item_level_data(resolved_descriptors, agent_params, descriptors);
    diagnostics
}

/// Collect renderable mesh handles referenced by resolved `item_spawn` points
/// (including `start_empty` points whose mesh has not yet materialized).
pub fn resolved_item_spawn_mesh_models(
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for (id, _) in registry.iter_with_kind(ComponentKind::ItemSpawn) {
        let Ok(point) = registry.get_component::<ItemSpawnComponent>(id) else {
            continue;
        };
        if !point.resolved {
            continue;
        }
        let Some(descriptor) = find_descriptor(descriptors, &point.item_name) else {
            continue;
        };
        for model in descriptor_mesh_models(descriptor) {
            if seen.insert(model) {
                models.push(model.to_string());
            }
        }
    }
    models
}

/// Fire one `item_spawn` point (`TriggerCommand::Fire` or script `s.fire()`).
/// While its item remains in the world, `fire` does nothing.
pub fn fire_item_spawn_member(registry: &mut EntityRegistry, id: EntityId, context: &SpawnContext) {
    if !context.runtime_spawn_authority() {
        return;
    }
    let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
        log::warn!("[ItemSpawn] fire target {id:?} is not an item_spawn; skipping");
        return;
    };
    if !point.resolved || item_remains_on_point(registry, point.active_item) {
        return;
    }
    let Ok(point_transform) = registry.get_component::<Transform>(id).copied() else {
        return;
    };
    let Some((descriptor, agent_params, known_weapons)) =
        context.item_spawn_inputs(&point.item_name)
    else {
        return;
    };
    if let Some(spawned) = spawn_item_instance(
        registry,
        point_transform,
        &descriptor,
        agent_params,
        &known_weapons,
        DescriptorSpawnPath::RuntimeSpawn,
        context,
        true,
    ) {
        point.active_item = Some(spawned);
        let _ = registry.set_component(id, point);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_item_instance(
    registry: &mut EntityRegistry,
    point_transform: Transform,
    descriptor: &EntityTypeDescriptor,
    agent_params: Option<NavAgentParams>,
    known_weapons: &BTreeSet<String>,
    spawn_path: DescriptorSpawnPath,
    context: &SpawnContext,
    queue_runtime_mesh_resolve: bool,
) -> Option<EntityId> {
    let canonical_name = descriptor.canonical_name.clone().unwrap_or_default();
    let Some(item_id) = registry.try_spawn(point_transform, &[]) else {
        context.warn_capacity_exhaustion_once();
        return None;
    };
    let synthetic_map_entity = MapEntity {
        map_ordinal: None,
        classname: canonical_name,
        origin: point_transform.position,
        angles: Vec3::ZERO,
        key_values: HashMap::new(),
        tags: Vec::new(),
    };
    attach_descriptor_components(
        registry,
        item_id,
        descriptor,
        &synthetic_map_entity,
        DescriptorSpawnInputs {
            attach_weapon: descriptor.weapon.is_some(),
            spawn_path,
            agent_params,
            known_weapons,
            draw_salt: None,
            spawner: None,
        },
    );
    if queue_runtime_mesh_resolve
        && matches!(
            registry.has_component_kind(item_id, ComponentKind::Mesh),
            Ok(true)
        )
    {
        context.queue_mesh_clip_resolve(item_id);
    }
    Some(item_id)
}
