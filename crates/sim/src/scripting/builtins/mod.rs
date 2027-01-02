// Built-in classname dispatch: map FGD `classname` → handler that spawns an
// engine-native entity with components configured from FGD KVPs.
// See: context/lib/build_pipeline.md §Built-in Classname Routing

use std::collections::{HashMap, HashSet};

use postretro_entities::registry::{EntityId, EntityRegistry, ReservedSlot};

pub(crate) mod attack_pool;
pub(crate) mod billboard_emitter;
pub mod data_archetype;
#[cfg(not(feature = "test-support"))]
pub(crate) mod entity_spawner;
#[cfg(feature = "test-support")]
pub mod entity_spawner;
pub mod host_replicated;
#[cfg(not(feature = "test-support"))]
pub(crate) mod item_spawn;
#[cfg(feature = "test-support")]
pub mod item_spawn;
pub mod net_descriptor;
pub(crate) mod npc_equipment;
pub mod npc_mounts;
pub mod player_spawn;
pub(crate) mod projectile_trap;
pub(crate) mod prop_mesh;
#[cfg(test)]
mod real_dummy_hit_tests;
pub(crate) mod wieldable_inventory;
pub(crate) mod world_attachments;
pub use wieldable_inventory::refresh_quick_melee;

// Shared descriptor/placement builders used by both `data_archetype`'s own
// `mod tests` and the netcode-side agreement test. See testing_guide.md §4.
#[cfg(any(test, feature = "test-support"))]
pub mod data_archetype_test_fixtures;

// Used by `main.rs` for the level-load sweep. The `gen-script-types` bin
// includes the scripting tree via `#[path]` but never references this
// re-export, so the warning fires there only.
#[allow(unused_imports)]
pub use data_archetype::apply_data_archetype_dispatch;
#[allow(unused_imports)]
pub use data_archetype::{
    PLAYER_START_CLASSNAME, PlayerSpawned, player_spawn_entity_class, spawn_from_player_starts,
    spawn_from_player_starts_with_carried_loadout,
};
// Connected-client host-authoritative map-placement suppression. `gen-script-types`
// pulls in the scripting tree but never installs a level, so the import is unused there.
#[allow(unused_imports)]
pub use data_archetype::{
    descriptor_mesh_models, movement_descriptor_mesh_models, touchable_wieldable_world_models,
    weapon_presentation_models,
};
// Silent placement readers for the level-load model prediction, which mirrors
// the built-in handlers' model rules without spawning.
#[allow(unused_imports)]
pub use entity_spawner::{
    CLASSNAME as ENTITY_SPAWNER_CLASSNAME, authored_archetype as entity_spawner_archetype,
};
#[allow(unused_imports)]
pub use host_replicated::{
    client_suppresses_placement, descriptor_is_host_replicated, descriptor_materializes_ai_enemy,
    filter_out_client_host_replicated_placements, suppressed_client_host_replicated_mesh_models,
};
#[allow(unused_imports)]
pub use item_spawn::{
    CLASSNAME as ITEM_SPAWN_CLASSNAME, authored_item as item_spawn_item, is_item_point,
    placed_item_as_point,
};
#[allow(unused_imports)]
pub use prop_mesh::{CLASSNAME as PROP_MESH_CLASSNAME, authored_model as prop_mesh_model};

/// Use the real ownership chokepoints in cross-crate gameplay harnesses.
#[cfg(any(test, feature = "test-support"))]
pub fn release_wieldable_for_test(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    slot: usize,
) -> Option<EntityId> {
    wieldable_inventory::release_wieldable(registry, pawn, slot)
}

#[cfg(any(test, feature = "test-support"))]
pub fn acquire_wieldable_at_for_test(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    slot: usize,
    item: EntityId,
) -> bool {
    wieldable_inventory::acquire_wieldable_at(registry, pawn, slot, item)
}

/// Take `item` where `pawn`'s limit leaves room, as a settlement does.
#[cfg(any(test, feature = "test-support"))]
pub fn acquire_wieldable_for_test(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    item: EntityId,
) -> Option<usize> {
    let inventory =
        registry.get_component::<postretro_entities::components::inventory::Inventory>(pawn);
    if !inventory.is_ok_and(|inventory| inventory.has_free_wieldable_slot()) {
        return None;
    }
    wieldable_inventory::acquire_wieldable(registry, pawn, item)
}

#[cfg(any(test, feature = "test-support"))]
pub fn compose_wieldable_inventory_for_test(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    placement: &MapEntity,
    descriptors: &[postretro_scripting_core::data_descriptors::EntityTypeDescriptor],
    pawn_descriptor: &postretro_scripting_core::data_descriptors::EntityTypeDescriptor,
    carried_loadout: Option<&postretro_combat_model::CarriedState>,
) -> Option<EntityId> {
    wieldable_inventory::compose_wieldable_inventory(
        registry,
        pawn,
        pawn_descriptor,
        placement,
        descriptors,
        carried_loadout,
    )
}

/// Warn, with its place in the map, of each placement whose emitter names an
/// effect nothing registers.
pub fn warn_unknown_effects(
    entities: &[MapEntity],
    effects: &postretro_foundation::ParticleEffectRegistry,
) {
    billboard_emitter::warn_unknown_effects(entities, effects);
}

// Re-export so call sites that say `super::MapEntity` (handlers, tests) keep
// working unchanged. The struct itself lives in `scripting::map_entity`.
pub use crate::scripting::map_entity::MapEntity;

/// Built-in classname handler. Reads KVPs from `entity`, applies any defaults,
/// spawns its one ECS entity into `slot` (with a `Transform` at
/// `entity.origin`), copies tags, and attaches the configured component(s).
///
/// Handlers do not fail on bad KVP data; per the spec they
/// log-and-fall-back so `level_load` keeps going.
pub type ClassnameHandler =
    fn(entity: &MapEntity, registry: &mut EntityRegistry, slot: ReservedSlot) -> EntityId;

/// Run `handler` on the next free slot; `None` when the registry is exhausted.
#[cfg(any(test, feature = "test-support"))]
pub fn handle_in_next_slot(
    handler: ClassnameHandler,
    entity: &MapEntity,
    registry: &mut EntityRegistry,
) -> Option<EntityId> {
    let slot = registry.reserve_slot()?;
    Some(handler(entity, registry, slot))
}

/// Engine-wide dispatch table of built-in classname handlers. Built once at
/// engine init via [`register_builtins`]; survives level unload — built-in
/// handlers are never cleared.
#[derive(Default)]
pub struct ClassnameDispatch {
    handlers: HashMap<&'static str, ClassnameHandler>,
}

impl ClassnameDispatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a handler for a classname. Panics on duplicate registration —
    /// the built-in table is built once at engine init from a fixed list, so a
    /// duplicate indicates a programming error, not a recoverable runtime
    /// condition.
    pub fn register(&mut self, classname: &'static str, handler: ClassnameHandler) {
        let prior = self.handlers.insert(classname, handler);
        assert!(
            prior.is_none(),
            "[Loader] duplicate classname handler registered: {classname}"
        );
    }

    pub fn lookup(&self, classname: &str) -> Option<ClassnameHandler> {
        self.handlers.get(classname).copied()
    }

    /// Every classname a built-in handler claims, in no fixed order. A level
    /// load snapshots it at dispatch for its model prediction.
    pub fn classnames(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.handlers.keys().copied()
    }

    /// Test-only: count of registered handlers. Used by unit tests asserting
    /// that `register_builtins` covers the expected set.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.handlers.len()
    }
}

/// Populate `dispatch` with every built-in classname handler. Called once at
/// engine init, before any level loads. The level loader consults the
/// resulting dispatch table via [`apply_classname_dispatch`] when sweeping
/// map entities.
pub fn register_builtins(dispatch: &mut ClassnameDispatch) {
    dispatch.register(
        billboard_emitter::CLASSNAME,
        billboard_emitter::handle as ClassnameHandler,
    );
    dispatch.register(prop_mesh::CLASSNAME, prop_mesh::handle as ClassnameHandler);
    dispatch.register(
        entity_spawner::CLASSNAME,
        entity_spawner::handle as ClassnameHandler,
    );
    dispatch.register(
        item_spawn::CLASSNAME,
        item_spawn::handle as ClassnameHandler,
    );
    dispatch.register(
        projectile_trap::CLASSNAME,
        projectile_trap::handle as ClassnameHandler,
    );
    dispatch.register(
        attack_pool::CLASSNAME,
        attack_pool::handle as ClassnameHandler,
    );
}

/// Walk `entities` and dispatch each one through the built-in classname
/// handler table ([`dispatch_placement`]).
///
/// # Returns
///
/// The set of classnames *claimed* by a built-in handler — every classname
/// for which a handler exists in `dispatch`, regardless of whether an entity
/// spawned. A classname that appears in this set must not be re-processed by
/// [`apply_data_archetype_dispatch`]; built-in dispatch always wins, even when
/// the registry was exhausted and no entity actually landed. Contrast with
/// [`apply_data_archetype_dispatch`], which returns only classnames for which
/// at least one entity was materialized.
pub fn apply_classname_dispatch(
    entities: &[MapEntity],
    dispatch: &ClassnameDispatch,
    registry: &mut EntityRegistry,
) -> HashSet<String> {
    let mut handled: HashSet<String> = HashSet::new();
    for entity in entities {
        let handler = dispatch.lookup(&entity.classname);
        let slot = handler.and_then(|_| registry.reserve_slot());
        if dispatch_placement(entity, handler, slot, registry) {
            handled.insert(entity.classname.clone());
        }
    }
    handled
}

/// Spawn one placement through its built-in handler, into `slot`; `None` for a
/// slot the registry had no room to reserve. Returns whether a built-in claims
/// the classname, spawned or not.
///
/// A classname without a handler is skipped with a `log::debug!` — not an
/// error: a level legitimately may carry classnames the engine doesn't handle
/// natively (mod-defined types, future engine types). Per the
/// data-script-setup error policy, the loader logs and continues; bad data in
/// one entity must not fail the level load.
pub fn dispatch_placement(
    entity: &MapEntity,
    handler: Option<ClassnameHandler>,
    slot: Option<ReservedSlot>,
    registry: &mut EntityRegistry,
) -> bool {
    let Some(handler) = handler else {
        log::debug!(
            "[Loader] unknown classname '{}', skipping",
            entity.classname,
        );
        return false;
    };
    let Some(slot) = slot else {
        log::warn!(
            "[Loader] {origin}: entity registry exhausted; dropping {classname}",
            origin = entity.diagnostic_origin(),
            classname = entity.classname,
        );
        return true;
    };
    let entity_id = handler(entity, registry, slot);
    // Uniform KVP-write point for all built-in handlers. Writing the KVP bag
    // for every map-spawned entity (even those with no KVPs) keeps
    // `getEntityProperty` consistent across spawn paths and lets callers
    // distinguish map-spawned entities (always have a kvp_table entry) from
    // runtime-spawned ones (never do). New built-in handlers inherit this
    // behavior without needing to call `set_map_kvps` themselves. (The
    // data-archetype path is separate and handles its own KVP write.)
    let _ = registry.set_map_kvps(entity_id, entity.key_values.clone());
    if let Some(ordinal) = entity.map_ordinal {
        let _ = registry.set_component(
            entity_id,
            postretro_entities::components::map_ordinal::MapOrdinal(ordinal),
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use postretro_entities::registry::ComponentKind;

    #[test]
    fn authored_map_ordinals_do_not_shift_after_failed_placement_spawn() {
        use postretro_entities::components::map_ordinal::MapOrdinal;
        let mut registry = EntityRegistry::new();
        let mut dispatch = ClassnameDispatch::new();
        register_builtins(&mut dispatch);
        let mut placements = [
            data_archetype_test_fixtures::placement("billboard_emitter", &[]),
            data_archetype_test_fixtures::placement("billboard_emitter", &[]),
        ];
        placements[0].map_ordinal = Some(4);
        placements[1].map_ordinal = Some(9);
        registry.set_test_capacity_limit(0);
        apply_classname_dispatch(&placements[..1], &dispatch, &mut registry);
        registry.set_test_capacity_limit(1);
        apply_classname_dispatch(&placements[1..], &dispatch, &mut registry);
        let ordinals: Vec<_> = registry
            .iter_with_kind(ComponentKind::MapOrdinal)
            .map(|(id, _)| registry.get_component::<MapOrdinal>(id).unwrap().0)
            .collect();
        assert_eq!(ordinals, [9]);
    }

    #[test]
    fn register_builtins_registers_billboard_emitter() {
        let mut dispatch = ClassnameDispatch::new();
        register_builtins(&mut dispatch);
        assert!(
            dispatch.lookup("billboard_emitter").is_some(),
            "billboard_emitter should be registered"
        );
        assert!(
            dispatch.lookup("prop_mesh").is_some(),
            "prop_mesh should be registered"
        );
        assert!(
            dispatch.lookup("entity_spawner").is_some(),
            "entity_spawner should be registered"
        );
        assert!(
            dispatch.lookup("projectile_trap").is_some(),
            "projectile_trap should be registered"
        );
        assert!(
            dispatch.lookup("ai_attack_pool").is_some(),
            "ai_attack_pool should be registered"
        );
        assert!(
            dispatch.lookup("item_spawn").is_some(),
            "item_spawn should be registered"
        );
        // Lock the count so adding a new built-in is a deliberate, reviewed
        // change rather than an accidental fall-through.
        assert_eq!(dispatch.len(), 6);
    }

    #[test]
    fn unregistered_classname_returns_none() {
        let mut dispatch = ClassnameDispatch::new();
        register_builtins(&mut dispatch);
        assert!(dispatch.lookup("never_registered").is_none());
    }

    #[test]
    fn apply_classname_dispatch_routes_known_classnames() {
        use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;

        let mut dispatch = ClassnameDispatch::new();
        register_builtins(&mut dispatch);

        let mut kv = HashMap::new();
        kv.insert("particles".to_string(), "steam".to_string());
        let entities = vec![MapEntity {
            map_ordinal: None,
            classname: "billboard_emitter".to_string(),
            origin: Vec3::new(1.0, 2.0, 3.0),
            key_values: kv,
            angles: Vec3::ZERO,
            tags: vec!["fx".into()],
        }];

        let mut registry = EntityRegistry::new();
        let handled = apply_classname_dispatch(&entities, &dispatch, &mut registry);
        assert_eq!(handled.len(), 1);
        assert!(handled.contains("billboard_emitter"));

        // Confirm the entity actually landed with the configured component.
        let found = registry
            .iter_with_kind(ComponentKind::BillboardEmitter)
            .next();
        let (id, _) = found.expect("a billboard_emitter entity should exist");
        let component = registry
            .get_component::<BillboardEmitterComponent>(id)
            .expect("component should be readable");
        assert_eq!(component.particles, "steam");
        let tags = registry.get_tags(id).expect("tags should be set");
        assert_eq!(tags, &["fx".to_string()]);
        // Verify the KVP bag was written: `set_map_kvps` runs inside
        // `apply_classname_dispatch` so `getEntityProperty` works uniformly.
        let kvp = registry
            .get_map_kvp(id, "particles")
            .expect("KVP lookup should not fail on a live id");
        assert_eq!(
            kvp.as_deref(),
            Some("steam"),
            "raw 'particles' KVP should be stored verbatim in the entity's KVP bag"
        );
    }

    #[test]
    fn apply_classname_dispatch_skips_unregistered_classnames() {
        let mut dispatch = ClassnameDispatch::new();
        register_builtins(&mut dispatch);

        let entities = vec![MapEntity {
            map_ordinal: None,
            classname: "never_registered".to_string(),
            origin: Vec3::ZERO,
            key_values: HashMap::new(),
            angles: glam::Vec3::ZERO,
            tags: vec![],
        }];

        let mut registry = EntityRegistry::new();
        let handled = apply_classname_dispatch(&entities, &dispatch, &mut registry);
        // No handler ran; no entity was spawned. Logged at debug level.
        assert!(handled.is_empty());
        assert!(
            registry
                .iter_with_kind(ComponentKind::BillboardEmitter)
                .next()
                .is_none()
        );
    }

    #[test]
    #[should_panic(expected = "duplicate classname handler")]
    fn duplicate_registration_panics() {
        let mut dispatch = ClassnameDispatch::new();
        dispatch.register(
            billboard_emitter::CLASSNAME,
            billboard_emitter::handle as ClassnameHandler,
        );
        dispatch.register(
            billboard_emitter::CLASSNAME,
            billboard_emitter::handle as ClassnameHandler,
        );
    }
}
