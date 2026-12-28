// The data-archetype sweep: every map placement a registered descriptor claims
// becomes an entity.
// See: context/lib/build_pipeline.md §Built-in Classname Routing

use std::collections::{BTreeSet, HashSet};

use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::registry::{EntityId, EntityRegistry, ReservedSlot};
use postretro_foundation::NavAgentParams;
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

use super::super::npc_equipment;
use super::{
    DescriptorSpawnInputs, MapEntity, PLAYER_START_CLASSNAME, fill_descriptor_slot, find_descriptor,
};

fn is_directly_map_placeable(descriptor: &EntityTypeDescriptor) -> bool {
    descriptor.light.is_some()
        || descriptor.emitter.is_some()
        || descriptor.movement.is_some()
        || descriptor.mesh.is_some()
        || descriptor.health.is_some()
        || descriptor.touchable.is_some()
}

/// The descriptor a placement no built-in handler claims spawns from: one a map
/// may place directly. Such a placement makes exactly one entity; any other
/// makes none.
pub fn placed_archetype<'a>(
    descriptors: &'a [EntityTypeDescriptor],
    entity: &MapEntity,
) -> Option<&'a EntityTypeDescriptor> {
    find_descriptor(descriptors, &entity.classname)
        .filter(|descriptor| is_directly_map_placeable(descriptor))
}

/// One level's sweep, a placement at a time: what it says once, and the
/// classnames it spawned.
pub struct ArchetypeSweep {
    known_weapons: BTreeSet<String>,
    collision_warned: HashSet<String>,
    unknown_warned: HashSet<String>,
    spawned: HashSet<String>,
}

impl ArchetypeSweep {
    pub fn new(descriptors: &[EntityTypeDescriptor]) -> Self {
        Self {
            known_weapons: npc_equipment::resolved_weapon_names(descriptors),
            collision_warned: HashSet::new(),
            unknown_warned: HashSet::new(),
            spawned: HashSet::new(),
        }
    }

    /// The classnames at least one entity spawned for.
    pub fn into_spawned(self) -> HashSet<String> {
        self.spawned
    }

    /// Say why `entity` spawns nothing here, when that is worth a warning. For
    /// a placement [`placed_archetype`] refuses, or a built-in handler claims.
    pub fn pass_over(
        &mut self,
        entity: &MapEntity,
        descriptors: &[EntityTypeDescriptor],
        built_in: bool,
    ) {
        let cls = entity.classname.as_str();
        let described = find_descriptor(descriptors, cls).is_some();
        // worldspawn and player_spawn are structural markers routed elsewhere.
        let is_structural = cls == "worldspawn" || cls == PLAYER_START_CLASSNAME;
        if described && built_in {
            // Built-in wins even when its spawn found the registry exhausted.
            if self.collision_warned.insert(cls.to_string()) {
                log::warn!(
                    "[Loader] {origin}: classname `{cls}` is registered both as a built-in handler \
                     and a data-script entity descriptor; built-in handler wins",
                    origin = entity.diagnostic_origin(),
                );
            }
        } else if !described
            && !built_in
            && !is_structural
            && self.unknown_warned.insert(cls.to_string())
        {
            log::warn!(
                "[Loader] {origin}: classname `{cls}` has no registered descriptor; placement dropped",
                origin = entity.diagnostic_origin(),
            );
        }
    }

    /// Spawn `entity` from the `descriptor` [`placed_archetype`] gave it, into
    /// `slot`; `None` for a slot the registry had no room to reserve.
    pub fn spawn(
        &mut self,
        entity: &MapEntity,
        descriptor: &EntityTypeDescriptor,
        slot: Option<ReservedSlot>,
        registry: &mut EntityRegistry,
        agent_params: Option<NavAgentParams>,
    ) -> Option<EntityId> {
        let Some(slot) = slot else {
            log::warn!(
                "[Loader] {origin}: entity registry exhausted; dropping descriptor-spawned `{cls}`",
                origin = entity.diagnostic_origin(),
                cls = entity.classname,
            );
            return None;
        };
        let id = fill_descriptor_slot(
            registry,
            slot,
            descriptor,
            entity,
            DescriptorSpawnInputs {
                attach_weapon: descriptor.touchable.is_some(),
                spawn_path: DescriptorSpawnPath::MapPlacement,
                agent_params,
                known_weapons: &self.known_weapons,
                draw_salt: None,
                spawner: None,
            },
        );
        // Mirror the per-placement KVP bag so `getEntityProperty` works
        // uniformly across spawn paths. Always write — even an empty bag —
        // to honor the invariant that every map-spawned entity has a
        // `kvp_table` entry (matches the built-in dispatch path).
        let _ = registry.set_map_kvps(id, entity.key_values.clone());
        self.spawned.insert(entity.classname.clone());
        Some(id)
    }
}

/// Spawn descriptor-driven entities for every `MapEntity` whose classname
/// matches a registered descriptor AND was not already handled by the
/// built-in dispatch.
///
/// # Returns
///
/// The set of classnames for which at least one descriptor-spawned entity was
/// successfully materialized (i.e. `registry.try_spawn` returned `Some`).
/// Classnames that were skipped because they appear in `handled_by_builtin`
/// are excluded — even if no entity actually landed via the built-in path
/// (registry exhausted), the classname is still considered owned by built-in
/// dispatch and is not included here. This means callers must not union this
/// set with the built-in set to derive "all claimed classnames": the built-in
/// set already covers the collision cases. Contrast with
/// [`super::super::apply_classname_dispatch`], which includes every classname a
/// handler was attempted for, independent of spawn success.
///
/// Placements whose classname is not found in either the descriptor list or
/// `handled_by_builtin`, and is not in the structural exclusion set
/// (`worldspawn`, `player_spawn`), log a `warn!` once per distinct classname
/// per sweep.
pub fn apply_data_archetype_dispatch(
    entities: &[MapEntity],
    descriptors: &[EntityTypeDescriptor],
    handled_by_builtin: &HashSet<String>,
    registry: &mut EntityRegistry,
    agent_params: Option<NavAgentParams>,
) -> HashSet<String> {
    let mut sweep = ArchetypeSweep::new(descriptors);
    for entity in entities {
        let built_in = handled_by_builtin.contains(&entity.classname);
        match placed_archetype(descriptors, entity).filter(|_| !built_in) {
            Some(descriptor) => {
                let slot = registry.reserve_slot();
                sweep.spawn(entity, descriptor, slot, registry, agent_params);
            }
            None => sweep.pass_over(entity, descriptors, built_in),
        }
    }
    sweep.into_spawned()
}
