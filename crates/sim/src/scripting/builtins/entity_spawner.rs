//! Built-in classname handler for `entity_spawner` map entities.
//! See: context/lib/build_pipeline.md §Built-in Classname Routing
//!
//! Descriptor validation happens after all classname dispatch, once the active
//! level descriptor table is available. This handler only preserves authored
//! configuration in a serde-friendly ECS component.

use glam::Vec3;

use super::MapEntity;
use super::data_archetype::keep_corpse_on_spawn;
use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::registry::{EntityId, EntityRegistry, ReservedSlot, Transform};

/// FGD `classname` this handler binds to.
pub const CLASSNAME: &str = "entity_spawner";

/// The archetype an `entity_spawner` placement names: its non-empty
/// `archetype` key. Silent, for a reader that predicts the model sweep;
/// [`handle`] warns about an absent or empty key.
pub fn authored_archetype(entity: &MapEntity) -> Option<&str> {
    entity
        .key_values
        .get("archetype")
        .map(String::as_str)
        .filter(|archetype| !archetype.is_empty())
}

fn archetype_from_entity(entity: &MapEntity) -> String {
    if let Some(archetype) = authored_archetype(entity) {
        return archetype.to_string();
    }
    match entity.key_values.get("archetype") {
        Some(_) => {
            log::warn!(
                "[Loader] {}: key `archetype` is empty; entity_spawner will spawn nothing",
                entity.diagnostic_origin()
            );
            String::new()
        }
        None => {
            log::warn!(
                "[Loader] {}: required key `archetype` is absent; entity_spawner will spawn nothing",
                entity.diagnostic_origin()
            );
            String::new()
        }
    }
}

fn count_from_entity(entity: &MapEntity) -> u32 {
    let raw = entity.key_values.get("count").map(String::as_str);
    match raw.and_then(|value| value.parse::<u32>().ok()) {
        Some(count) if count > 0 => count,
        _ => {
            let reason = match raw {
                None => "is absent",
                Some("") => "is empty",
                Some("0") => "is zero",
                Some(_) => "is malformed or zero",
            };
            log::warn!(
                "[Loader] {}: key `count` {reason}; entity_spawner will spawn nothing",
                entity.diagnostic_origin()
            );
            0
        }
    }
}

/// Tags each spawned NPC carries. Space-delimited like `_tags`, which the
/// level compiler pre-splits the same way; `spawned_tags` stays in the raw KVP
/// table, so it splits here. Absent or blank → untagged spawns.
fn spawned_tags_from_entity(entity: &MapEntity) -> Vec<String> {
    entity
        .key_values
        .get("spawned_tags")
        .map(|raw| raw.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Spawn an inert, unresolved spawner configuration. Its own tags are attached
/// at spawn and never pass to its spawns; `spawned_tags` labels those.
/// The common dispatch layer writes the raw KVP table.
pub fn handle(entity: &MapEntity, registry: &mut EntityRegistry, slot: ReservedSlot) -> EntityId {
    let transform = Transform {
        position: entity.origin,
        // The spawner's rotation is the one its `+Z`-front enemies spawn with,
        // so they face the authored arrow.
        rotation: entity.model_rotation_quat(),
        scale: Vec3::ONE,
    };
    let id = registry.spawn_reserved(slot, transform, &entity.tags);
    let _ = registry.set_component(
        id,
        SpawnerComponent {
            archetype_name: archetype_from_entity(entity),
            count: count_from_entity(entity),
            spawned_tags: spawned_tags_from_entity(entity),
            keep_corpse: keep_corpse_on_spawn(entity),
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
            tags: vec!["closet".to_string()],
        }
    }

    /// Spawned enemies copy the spawner's rotation, so its `+Z` front — theirs —
    /// faces the map arrow: yaw 90 is engine `-X` (Quake `+Y`).
    #[test]
    fn spawner_front_faces_the_map_arrow() {
        let mut registry = EntityRegistry::new();
        let mut entity = entity_with_kvps(&[("archetype", "grunt"), ("count", "2")]);
        entity.angles = Vec3::new(0.0, std::f32::consts::FRAC_PI_2, 0.0);
        let id = handle(&entity, &mut registry).expect("spawner spawns");
        let front = registry.get_component::<Transform>(id).unwrap().rotation * Vec3::Z;
        assert!(
            front.abs_diff_eq(Vec3::NEG_X, 1e-6),
            "spawner front {front}"
        );
    }

    #[test]
    fn handler_preserves_configuration_and_tags() {
        let mut registry = EntityRegistry::new();
        let id = handle(
            &entity_with_kvps(&[("archetype", "cultist"), ("count", "3")]),
            &mut registry,
        )
        .expect("spawner should fit");

        assert_eq!(
            registry.get_component::<SpawnerComponent>(id).unwrap(),
            &SpawnerComponent {
                archetype_name: "cultist".into(),
                count: 3,
                spawned_tags: Vec::new(),
                keep_corpse: false,
                resolved: false,
            }
        );
        assert_eq!(registry.get_tags(id).unwrap(), &["closet"]);
    }

    // Parse path: the space-delimited `spawned_tags` KVP reaches the
    // component split like `_tags`, apart from the spawner's own tags.
    #[test]
    fn spawned_tags_kvp_reaches_the_component_apart_from_the_spawner_tags() {
        let mut registry = EntityRegistry::new();
        let id = handle(
            &entity_with_kvps(&[
                ("archetype", "cultist"),
                ("count", "2"),
                ("spawned_tags", "  wave_1\twave_2 "),
            ]),
            &mut registry,
        )
        .expect("spawner should fit");

        assert_eq!(
            registry
                .get_component::<SpawnerComponent>(id)
                .unwrap()
                .spawned_tags,
            vec!["wave_1".to_string(), "wave_2".to_string()]
        );
        assert_eq!(registry.get_tags(id).unwrap(), &["closet"]);

        for kvps in [vec![], vec![("spawned_tags", "   ")]] {
            let mut registry = EntityRegistry::new();
            let id = handle(&entity_with_kvps(&kvps), &mut registry).expect("spawner should fit");
            assert!(
                registry
                    .get_component::<SpawnerComponent>(id)
                    .unwrap()
                    .spawned_tags
                    .is_empty(),
                "absent or blank `spawned_tags` spawns untagged NPCs"
            );
        }
    }

    #[test]
    fn missing_or_invalid_count_is_inert() {
        for kvps in [vec![], vec![("count", "0")], vec![("count", "bad")]] {
            let mut registry = EntityRegistry::new();
            let id = handle(&entity_with_kvps(&kvps), &mut registry).expect("spawner should fit");
            assert_eq!(
                registry
                    .get_component::<SpawnerComponent>(id)
                    .unwrap()
                    .count,
                0
            );
        }
    }
}
