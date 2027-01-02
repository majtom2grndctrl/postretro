//! Built-in classname handler for `item_spawn` map entities, and the rewrite of
//! an item placed by its own classname into one.
//! See: context/lib/items.md §3 · context/lib/build_pipeline.md §Custom FGD
//!
//! Descriptor validation and initial item materialization run after classname
//! dispatch once the active level descriptor table is available.

use glam::Vec3;

use super::MapEntity;
use super::data_archetype::find_descriptor;
use super::host_replicated::descriptor_materializes_ai_enemy;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::item_spawn::{ItemPointKeys, ItemSpawnComponent, PointPrice};
use postretro_entities::provenance::{parse_bool, parse_f32};
use postretro_entities::registry::{EntityId, EntityRegistry, ReservedSlot, Transform};

/// FGD `classname` this handler binds to.
pub const CLASSNAME: &str = "item_spawn";

/// The keys by which a point hands its item out, which an item placed by its
/// own classname reads too.
const POINT_KEYS: [&str; 6] = [
    "respawn_ms",
    "per_player",
    "keep_taken",
    "price",
    "price_resource",
    "on_taken",
];

/// An item placed by its own classname is an `item_spawn` naming it that starts
/// filled; every other placement stays as it is. An enemy a player can pick up
/// is no item, and the point keys do nothing on it.
pub fn placed_item_as_point(
    mut entity: MapEntity,
    descriptors: &[EntityTypeDescriptor],
) -> MapEntity {
    let Some(descriptor) = find_descriptor(descriptors, &entity.classname) else {
        return entity;
    };
    if descriptor_materializes_ai_enemy(descriptor) {
        let keys: Vec<&str> = POINT_KEYS
            .into_iter()
            .filter(|key| authored(&entity, key).is_some())
            .collect();
        if !keys.is_empty() {
            log::warn!(
                "[Loader] {}: `{}` is an enemy, never an item; `{}` does nothing on it",
                entity.diagnostic_origin(),
                entity.classname,
                keys.join("`, `"),
            );
        }
        return entity;
    }
    if is_item(descriptor) {
        let item = std::mem::replace(&mut entity.classname, CLASSNAME.to_string());
        entity.key_values.insert("item".to_string(), item);
        entity.key_values.remove("start_empty");
    }
    entity
}

/// An enemy a player can pick up is never one.
fn is_item(descriptor: &EntityTypeDescriptor) -> bool {
    descriptor.touchable.is_some() && !descriptor_materializes_ai_enemy(descriptor)
}

/// Whether a placement under `classname` is an item point.
pub fn is_item_point(classname: &str, descriptors: &[EntityTypeDescriptor]) -> bool {
    classname == CLASSNAME || find_descriptor(descriptors, classname).is_some_and(is_item)
}

/// The value under `key`; `None` where the mapper left it blank.
fn authored<'e>(entity: &'e MapEntity, key: &str) -> Option<&'e str> {
    let value = entity.key_values.get(key)?.trim();
    (!value.is_empty()).then_some(value)
}

/// The item canonical name an `item_spawn` placement names: its non-empty
/// `item` key. Silent, for model prediction; [`handle`] warns on an absent or
/// empty key.
pub fn authored_item(entity: &MapEntity) -> Option<&str> {
    authored(entity, "item")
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
    let Some(raw) = authored(entity, "start_empty") else {
        return false;
    };
    parse_bool(raw).unwrap_or_else(|| {
        log::warn!(
            "[Loader] {}: `start_empty` value `{raw}` is not 0 or 1; starting filled",
            entity.diagnostic_origin()
        );
        false
    })
}

/// What the point says for itself; a blank key, or a wrong one after its
/// warning, is the game's to say.
fn keys_from_entity(entity: &MapEntity) -> ItemPointKeys {
    fn read<T>(
        entity: &MapEntity,
        key: &str,
        expected: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        let raw = authored(entity, key)?;
        let value = parse(raw);
        if value.is_none() {
            log::warn!(
                "[Loader] {}: `{key}` value `{raw}` is not {expected}; using the mod's default",
                entity.diagnostic_origin()
            );
        }
        value
    }
    ItemPointKeys {
        respawn_ms: read(
            entity,
            "respawn_ms",
            "a number of milliseconds, 0 or more",
            |raw| parse_f32(raw).filter(|ms| *ms >= 0.0),
        ),
        per_player: read(entity, "per_player", "0 or 1", parse_bool),
        keep_taken: read(entity, "keep_taken", "0 or 1", parse_bool),
    }
}

/// What the point asks. Whether the mod registers the resource is known only at
/// resolution.
fn price_from_entity(entity: &MapEntity) -> PointPrice {
    let Some(raw) = authored(entity, "price") else {
        if let (Some(item), Some(resource)) =
            (authored_item(entity), authored(entity, "price_resource"))
        {
            log::warn!(
                "[Loader] {}: `price_resource` `{resource}` is set but `price` is blank; the item `{item}` is free",
                entity.diagnostic_origin()
            );
        }
        return PointPrice::Free;
    };
    let whole = parse_f32(raw)
        .filter(|price| *price >= 1.0 && price.fract() == 0.0 && *price <= u32::MAX as f32);
    let Some(amount) = whole else {
        log::warn!(
            "[Loader] {}: `price` value `{raw}` is not a whole number of at least 1; the point stays empty",
            entity.diagnostic_origin()
        );
        return PointPrice::Unreadable;
    };
    PointPrice::Asks {
        amount: amount as u32,
        resource: authored(entity, "price_resource")
            .unwrap_or_default()
            .to_string(),
    }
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
            keys: keys_from_entity(entity),
            price: price_from_entity(entity),
            on_taken: authored(entity, "on_taken").unwrap_or_default().to_string(),
            ..ItemSpawnComponent::default()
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
    fn handler_reads_every_point_key_and_keeps_the_tags() {
        let mut registry = EntityRegistry::new();
        let id = handle(
            &entity_with_kvps(&[
                ("item", "medkit"),
                ("start_empty", "1"),
                ("respawn_ms", "0"),
                ("per_player", "1"),
                ("keep_taken", ""),
                ("on_taken", " ambush "),
                ("price", "400"),
                ("price_resource", "cash"),
            ]),
            &mut registry,
        )
        .expect("item_spawn should fit");

        assert_eq!(
            registry.get_component::<ItemSpawnComponent>(id).unwrap(),
            &ItemSpawnComponent {
                item_name: "medkit".into(),
                start_empty: true,
                keys: ItemPointKeys {
                    respawn_ms: Some(0.0),
                    per_player: Some(true),
                    keep_taken: None,
                },
                price: PointPrice::Asks {
                    amount: 400,
                    resource: "cash".into(),
                },
                on_taken: "ambush".into(),
                ..ItemSpawnComponent::default()
            }
        );
        assert_eq!(registry.get_tags(id).unwrap(), &["cache"]);
    }

    #[test]
    fn a_wrong_point_key_warns_naming_it_and_reads_as_blank() {
        let log = postretro_test_log_capture::LogCapture::start();
        let wrong = [
            ("respawn_ms", "-1"),
            ("per_player", "maybe"),
            ("keep_taken", "2"),
        ];
        let keys = keys_from_entity(&entity_with_kvps(&wrong));
        assert_eq!(keys, ItemPointKeys::default());
        for (key, value) in wrong {
            log.assert_logged_once(log::Level::Warn, &format!("`{key}` value `{value}`"));
        }
    }

    #[test]
    fn a_price_is_a_whole_number_of_at_least_one_and_a_blank_one_is_free() {
        let price = |raw: &str| {
            price_from_entity(&entity_with_kvps(&[
                ("price", raw),
                ("price_resource", "cash"),
            ]))
        };
        assert_eq!(price(" "), PointPrice::Free);
        assert!(matches!(price("1"), PointPrice::Asks { amount: 1, .. }));
        for wrong in ["0", "-5", "1.5", "cheap", "inf"] {
            let log = postretro_test_log_capture::LogCapture::start();
            assert_eq!(price(wrong), PointPrice::Unreadable, "{wrong}");
            log.assert_logged_once(log::Level::Warn, &format!("`price` value `{wrong}`"));
        }
    }
}
