//! Built-in classname handler for `item_spawn` map entities.
//! See: context/lib/items.md §3 · context/lib/build_pipeline.md §Custom FGD
//!
//! Descriptor validation and initial item materialization run after classname
//! dispatch once the active level descriptor table is available.

use glam::Vec3;

use super::MapEntity;
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::provenance::parse_bool;
use postretro_entities::registry::{EntityId, EntityRegistry, ReservedSlot, Transform};

/// FGD `classname` this handler binds to.
pub const CLASSNAME: &str = "item_spawn";

/// The item canonical name an `item_spawn` placement names: its non-empty
/// `item` key. Silent, for model prediction; [`handle`] warns on an absent or
/// empty key.
pub fn authored_item(entity: &MapEntity) -> Option<&str> {
    entity
        .key_values
        .get("item")
        .map(String::as_str)
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

fn item_from_entity(entity: &MapEntity) -> String {
    if let Some(item) = authored_item(entity) {
        return item.to_string();
    }
    match entity.key_values.get("item") {
        Some(_) => {
            log::warn!(
                "[Loader] {}: key `item` is empty; item_spawn will yield nothing",
                entity.diagnostic_origin()
            );
            String::new()
        }
        None => {
            log::warn!(
                "[Loader] {}: required key `item` is absent; item_spawn will yield nothing",
                entity.diagnostic_origin()
            );
            String::new()
        }
    }
}

fn start_empty_from_entity(entity: &MapEntity) -> bool {
    let Some(raw) = entity.key_values.get("start_empty") else {
        return false;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    parse_bool(trimmed).unwrap_or_else(|| {
        log::warn!(
            "[Loader] {}: `start_empty` value `{raw}` is not 0 or 1; starting filled",
            entity.diagnostic_origin()
        );
        false
    })
}

/// Spawn an unresolved `item_spawn` point configuration. Level install resolves
/// `item_name` against the active descriptor table and materializes the initial
/// item when `!start_empty`.
pub fn handle(entity: &MapEntity, registry: &mut EntityRegistry, slot: ReservedSlot) -> EntityId {
    let transform = Transform {
        position: entity.origin,
        rotation: entity.model_rotation_quat(),
        scale: Vec3::ONE,
    };
    let id = registry.spawn_reserved(slot, transform, &entity.tags);
    let _ = registry.set_component(
        id,
        ItemSpawnComponent {
            item_name: item_from_entity(entity),
            start_empty: start_empty_from_entity(entity),
            active_item: None,
            resolved: false,
        },
    );
    id
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn handle(entity: &MapEntity, registry: &mut EntityRegistry) -> Option<EntityId> {
        super::super::handle_in_next_slot(super::handle, entity, registry)
    }

    fn entity_with_kvps(pairs: &[(&str, &str)]) -> MapEntity {
        let key_values = pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect::<HashMap<_, _>>();
        MapEntity {
            map_ordinal: None,
            classname: CLASSNAME.to_string(),
            origin: Vec3::new(1.0, 2.0, 3.0),
            angles: Vec3::ZERO,
            key_values,
            tags: vec!["cache".to_string()],
        }
    }

    #[test]
    fn handler_preserves_item_start_empty_and_tags() {
        let mut registry = EntityRegistry::new();
        let id = handle(
            &entity_with_kvps(&[("item", "medkit"), ("start_empty", "1")]),
            &mut registry,
        )
        .expect("item_spawn should fit");

        assert_eq!(
            registry.get_component::<ItemSpawnComponent>(id).unwrap(),
            &ItemSpawnComponent {
                item_name: "medkit".into(),
                start_empty: true,
                active_item: None,
                resolved: false,
            }
        );
        assert_eq!(registry.get_tags(id).unwrap(), &["cache"]);
    }
}
