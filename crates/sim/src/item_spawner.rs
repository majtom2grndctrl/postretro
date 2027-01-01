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

/// What a level's `item_spawn` points resolve against, one point at a time, and
/// the item cache they fill.
#[derive(Default)]
pub struct ItemSpawnResolution {
    diagnostics: ItemSpawnInstallDiagnostics,
    resolved: HashMap<String, EntityTypeDescriptor>,
    warned_names: HashSet<(&'static str, String)>,
    /// Every weapon name a spawned item may equip, read once per install.
    known_weapons: Option<BTreeSet<String>>,
}

impl ItemSpawnResolution {
    /// Resolve one point and, when `materialize_initial` and it does not start
    /// empty, place its first item.
    pub fn resolve(
        &mut self,
        registry: &mut EntityRegistry,
        descriptors: &[EntityTypeDescriptor],
        agent_params: Option<NavAgentParams>,
        spawn_context: &SpawnContext,
        materialize_initial: bool,
        id: EntityId,
    ) {
        let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
            return;
        };
        point.resolved = false;
        point.active_item = None;
        if let Some(descriptor) = self.item_for(descriptors, id, &point.item_name) {
            self.resolved
                .insert(point.item_name.clone(), descriptor.clone());
            point.resolved = true;
            if materialize_initial && !point.start_empty && spawn_context.runtime_spawn_authority()
            {
                let point_transform = *registry
                    .get_component::<Transform>(id)
                    .expect("item_spawn carries Transform");
                let known_weapons = self.known_weapons.get_or_insert_with(|| {
                    crate::scripting::builtins::npc_equipment::resolved_weapon_names(descriptors)
                });
                point.active_item = spawn_item_instance(
                    registry,
                    point_transform,
                    descriptor,
                    agent_params,
                    known_weapons,
                    DescriptorSpawnPath::MapPlacement,
                    spawn_context,
                    false,
                );
            }
        }
        let _ = registry.set_component(id, point);
    }

    /// The touchable descriptor `name` stands for; `None`, warned once per name,
    /// when the point can never hand one out.
    fn item_for<'d>(
        &mut self,
        descriptors: &'d [EntityTypeDescriptor],
        id: EntityId,
        name: &str,
    ) -> Option<&'d EntityTypeDescriptor> {
        let Some(descriptor) = find_descriptor(descriptors, name) else {
            self.diagnostics.missing_item += 1;
            if !name.is_empty() && self.warned_names.insert(("missing", name.to_string())) {
                log::warn!(
                    "[Loader] item_spawn {id}: unknown item `{name}`; it will yield nothing"
                );
            }
            return None;
        };
        if descriptor_materializes_ai_enemy(descriptor) {
            self.diagnostics.enemy_item += 1;
            if self.warned_names.insert(("enemy", name.to_string())) {
                log::warn!(
                    "[Loader] item_spawn {id}: `{name}` is an AI enemy; use entity_spawner instead"
                );
            }
            return None;
        }
        if descriptor.touchable.is_none() {
            self.diagnostics.non_touchable_item += 1;
            if self.warned_names.insert(("untouchable", name.to_string())) {
                log::warn!(
                    "[Loader] item_spawn {id}: `{name}` has no `touchable` component; it will yield nothing"
                );
            }
            return None;
        }
        Some(descriptor)
    }

    /// Replace the session's item cache with what resolved.
    pub fn finish(
        self,
        descriptors: &[EntityTypeDescriptor],
        agent_params: Option<NavAgentParams>,
        spawn_context: &SpawnContext,
    ) -> ItemSpawnInstallDiagnostics {
        spawn_context.replace_item_level_data(self.resolved, agent_params, descriptors);
        self.diagnostics
    }
}

/// Every placed `item_spawn`, in resolution order.
pub fn map_item_spawns(registry: &EntityRegistry) -> Vec<EntityId> {
    let mut points: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::ItemSpawn)
        .map(|(id, _)| id)
        .collect();
    points.sort_unstable();
    points
}

/// The whole of the item points' resolution in one call.
#[cfg(any(test, feature = "test-support"))]
pub fn resolve_item_spawns_for_level(
    registry: &mut EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    agent_params: Option<NavAgentParams>,
    spawn_context: &SpawnContext,
    materialize_initial: bool,
) -> ItemSpawnInstallDiagnostics {
    let mut resolution = ItemSpawnResolution::default();
    for id in map_item_spawns(registry) {
        resolution.resolve(
            registry,
            descriptors,
            agent_params,
            spawn_context,
            materialize_initial,
            id,
        );
    }
    resolution.finish(descriptors, agent_params, spawn_context)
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
