//! Item points: install-time resolution, the item a point makes, and `fire`.
//! What a take leaves behind, and when it is undone, is `hand_out`'s.
//! See: context/lib/items.md §3 · context/lib/boot_sequence.md §3

mod hand_out;

use std::collections::{BTreeSet, HashMap, HashSet};

use glam::Vec3;
use postretro_entities::components::item_spawn::{ItemSpawnComponent, PointPrice};
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, EntityTypeDescriptor, ScriptCtx, Transform,
};
use postretro_foundation::{Credits, NavAgentParams};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

use crate::level_memory::{EmptiedPlaces, Gone};
use crate::scripting::builtins::data_archetype::{
    DescriptorSpawnInputs, attach_descriptor_components, find_descriptor,
};
use crate::scripting::builtins::{descriptor_materializes_ai_enemy, descriptor_mesh_models};
use crate::scripting::map_entity::MapEntity;
use crate::spawner::SpawnContext;

pub use hand_out::Price;
pub(crate) use hand_out::{
    HandOuts, advance_item_points, another_item, forget_takes_of, hands_to_each, reattribute_takes,
    record_take, taken_items, ticks_last,
};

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
    /// The points whose items the run remembers as gone.
    emptied: EmptiedPlaces,
    diagnostics: ItemSpawnInstallDiagnostics,
    resolved: HashMap<String, EntityTypeDescriptor>,
    warned_names: HashSet<(&'static str, String)>,
    /// Every weapon name a spawned item may equip, read once per install.
    known_weapons: Option<BTreeSet<String>>,
}

impl ItemSpawnResolution {
    pub fn remembering(emptied: EmptiedPlaces) -> Self {
        Self {
            emptied,
            ..Self::default()
        }
    }

    /// Resolve one point and, when `materialize_initial` and it does not start
    /// empty, place its first item. One whose item the run remembers as gone
    /// starts as its takes left it.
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
        point.takes.clear();
        let for_sale = can_ask(registry, id, &point);
        if let Some(descriptor) = self
            .item_for(descriptors, registry, id, &point.item_name)
            .filter(|_| for_sale)
        {
            self.resolved
                .insert(point.item_name.clone(), descriptor.clone());
            point.resolved = true;
            let everyone = descriptor
                .touchable
                .as_ref()
                .is_some_and(|touchable| touchable.credits == Credits::Everyone);
            if everyone && point.keys.per_player == Some(true) {
                log::warn!(
                    "[Loader] {}: `per_player` does nothing for `{}`, which `credits` everyone; the point hands it out once",
                    point_label(registry, id),
                    point.item_name
                );
            }
            let at = registry.get_component::<Transform>(id);
            let gone = at.is_ok_and(|at| {
                let gone = self.emptied.take_from(&mut point, descriptor, at.position);
                gone == Gone::ForEveryone
            });
            let stands = !point.start_empty && !gone;
            if materialize_initial && stands && spawn_context.runtime_spawn_authority() {
                let known_weapons = self.known_weapons.get_or_insert_with(|| {
                    crate::scripting::builtins::npc_equipment::resolved_weapon_names(descriptors)
                });
                point.active_item = spawn_item_instance(
                    registry,
                    id,
                    descriptor,
                    agent_params,
                    known_weapons,
                    DescriptorSpawnPath::MapPlacement,
                    spawn_context,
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
        registry: &EntityRegistry,
        id: EntityId,
        name: &str,
    ) -> Option<&'d EntityTypeDescriptor> {
        let Some(descriptor) = find_descriptor(descriptors, name) else {
            self.diagnostics.missing_item += 1;
            if !name.is_empty() && self.warned_names.insert(("missing", name.to_string())) {
                log::warn!(
                    "[Loader] {}: unknown item `{name}`; it will yield nothing",
                    point_label(registry, id)
                );
            }
            return None;
        };
        if descriptor_materializes_ai_enemy(descriptor) {
            self.diagnostics.enemy_item += 1;
            if self.warned_names.insert(("enemy", name.to_string())) {
                log::warn!(
                    "[Loader] {}: `{name}` is an AI enemy; use entity_spawner instead",
                    point_label(registry, id)
                );
            }
            return None;
        }
        if descriptor.touchable.is_none() {
            self.diagnostics.non_touchable_item += 1;
            if self.warned_names.insert(("untouchable", name.to_string())) {
                log::warn!(
                    "[Loader] {}: `{name}` has no `touchable` component; it will yield nothing",
                    point_label(registry, id)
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
        self.emptied.report_unplaced();
        spawn_context.replace_item_level_data(self.resolved, agent_params, descriptors);
        self.diagnostics
    }
}

/// What a warning calls the point `id`: where it stands, which is how an author
/// finds it in their map.
fn point_label(registry: &EntityRegistry, id: EntityId) -> String {
    let at = registry
        .get_component::<Transform>(id)
        .map_or(Vec3::ZERO, |transform| transform.position);
    format!("item_spawn @ ({:.3}, {:.3}, {:.3})", at.x, at.y, at.z)
}

/// Whether the point `id` can hand its item out for its price. One whose
/// resource is blank or not registered by the mod warns, and the point stays
/// empty.
fn can_ask(registry: &EntityRegistry, id: EntityId, point: &ItemSpawnComponent) -> bool {
    let item = &point.item_name;
    match &point.price {
        PointPrice::Free => true,
        PointPrice::Unreadable => false,
        PointPrice::Asks { amount, resource } if resource.is_empty() => {
            log::warn!(
                "[Loader] {}: `price` {amount} of `{item}` needs a `price_resource` to be paid in; the point stays empty",
                point_label(registry, id)
            );
            false
        }
        PointPrice::Asks { resource, .. } => {
            let registered = registry.resources().index_of(resource).is_some();
            if !registered {
                log::warn!(
                    "[Loader] {}: `price_resource` `{resource}` of `{item}` names no resource registered in `defineMod({{ resources }})`; the point stays empty",
                    point_label(registry, id)
                );
            }
            registered
        }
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

/// Fire one item point: a trigger's `fire`, a script's `s.fire()` or
/// `on.itemSpawn.fire()`. It undoes every take: an empty point gets a fresh
/// item, and everyone who took one that still stands may have it again.
pub fn fire_item_spawn_member(registry: &mut EntityRegistry, id: EntityId, context: &SpawnContext) {
    if !context.runtime_spawn_authority() {
        return;
    }
    let Ok(mut point) = registry.get_component::<ItemSpawnComponent>(id).cloned() else {
        log::warn!("[ItemSpawn] fire target {id:?} is not an item_spawn; skipping");
        return;
    };
    if !point.resolved || !fill(registry, id, &mut point, context) {
        return;
    }
    point.takes.clear();
    let _ = registry.set_component(id, point);
}

/// Register the id-keyed `fireItemSpawn` sequence step that a point member's
/// `fire()` emits.
pub fn register_sequenced_item_spawn_primitives(
    registry: &mut SequencedPrimitiveRegistry,
    ctx: ScriptCtx,
    context: SpawnContext,
) {
    registry.register("fireItemSpawn", move |id, _args| {
        fire_item_spawn_member(&mut ctx.registry.borrow_mut(), id, &context);
        Ok(())
    });
}

/// See that `point`, at the entity `id`, has an item standing on it. Returns
/// whether it does: a full registry has no room for one.
fn fill(
    registry: &mut EntityRegistry,
    id: EntityId,
    point: &mut ItemSpawnComponent,
    context: &SpawnContext,
) -> bool {
    if !item_remains_on_point(registry, point.active_item) {
        point.active_item = make_item(registry, id, &point.item_name, context);
    }
    point.active_item.is_some()
}

/// A fresh one of the point's item, in the running level.
fn make_item(
    registry: &mut EntityRegistry,
    id: EntityId,
    item_name: &str,
    context: &SpawnContext,
) -> Option<EntityId> {
    let (descriptor, agent_params, known_weapons) = context.item_spawn_inputs(item_name)?;
    let item = spawn_item_instance(
        registry,
        id,
        &descriptor,
        agent_params,
        &known_weapons,
        DescriptorSpawnPath::RuntimeSpawn,
        context,
    )?;
    if registry.has_component_kind(item, ComponentKind::Mesh) == Ok(true) {
        context.queue_mesh_clip_resolve(item);
    }
    Some(item)
}

/// Spawn `descriptor` where the point `id` stands. Every item it makes carries
/// the point's tags and has its `initial_*` keys.
fn spawn_item_instance(
    registry: &mut EntityRegistry,
    id: EntityId,
    descriptor: &EntityTypeDescriptor,
    agent_params: Option<NavAgentParams>,
    known_weapons: &BTreeSet<String>,
    spawn_path: DescriptorSpawnPath,
    context: &SpawnContext,
) -> Option<EntityId> {
    let transform = *registry.get_component::<Transform>(id).ok()?;
    let tags = registry.get_tags(id).ok()?.to_vec();
    let Some(item_id) = registry.try_spawn(transform, &tags) else {
        context.warn_capacity_exhaustion_once();
        return None;
    };
    let placement = MapEntity {
        map_ordinal: None,
        classname: descriptor.canonical_name.clone().unwrap_or_default(),
        origin: transform.position,
        angles: Vec3::ZERO,
        key_values: registry.map_kvps(id).cloned().unwrap_or_default(),
        tags,
    };
    attach_descriptor_components(
        registry,
        item_id,
        descriptor,
        &placement,
        DescriptorSpawnInputs {
            attach_weapon: descriptor.weapon.is_some(),
            spawn_path,
            agent_params,
            known_weapons,
            draw_salt: None,
            spawner: None,
        },
    );
    Some(item_id)
}
