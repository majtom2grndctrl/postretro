// Built-in classname handler for `billboard_emitter` map entities.
// See: context/lib/build_pipeline.md §Built-in Classname Routing
//
// Naming intent (load-bearing — please don't speculatively rename):
//   "BillboardEmitter" is the built-in type name. The rendering primitive
//   (camera-facing billboard sprite) lives in the type name. "ParticleEmitter"
//   is reserved for future mesh-particle work. Future contributors: this
//   distinction is the whole point — billboard is one rendering primitive
//   among several we expect to add (mesh, ribbon, decal). Renaming this to a
//   generic "ParticleEmitter" would collapse that distinction and force a
//   later, breaking re-rename when mesh particles land.

use glam::Vec3;

use super::MapEntity;
use postretro_entities::components::billboard_emitter::{
    BillboardEmitterComponent, LAYER_OWNED_EMITTER_KEYS, MAX_RATE_SCALE, is_rate_scale,
};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::ParticleEffectRegistry;

/// FGD `classname` this handler binds to.
pub(crate) const CLASSNAME: &str = "billboard_emitter";

/// Map keys whose fields moved onto an effect's layers, beside those of
/// [`LAYER_OWNED_EMITTER_KEYS`]: a vector was three keys.
const SPLIT_LAYER_OWNED_KEYS: [&str; 6] = [
    "initial_velocity_x",
    "initial_velocity_y",
    "initial_velocity_z",
    "color_r",
    "color_g",
    "color_b",
];

/// Warn of each `prefix`ed key a layer now owns, so none is dropped in silence.
/// Sorted: the entity's own keys have no order.
pub(super) fn warn_layer_owned_keys(entity: &MapEntity, moved: &[&str], prefix: &str) {
    let mut found: Vec<&str> = entity
        .key_values
        .keys()
        .map(String::as_str)
        .filter(|key| {
            key.strip_prefix(prefix)
                .is_some_and(|key| moved.contains(&key))
        })
        .collect();
    found.sort_unstable();
    for key in found {
        log::warn!(
            "[Loader] {origin}: key `{key}` has moved; author it on a layer of the effect `{prefix}particles` names instead",
            origin = entity.diagnostic_origin(),
        );
    }
}

/// Warn of each placement that names an effect nothing registers, with its
/// place in the map. It draws nothing until a reload registers the effect.
pub(super) fn warn_unknown_effects(entities: &[MapEntity], effects: &ParticleEffectRegistry) {
    for entity in entities {
        let key = if entity.classname == CLASSNAME {
            "particles"
        } else {
            "initial_particles"
        };
        let name = entity.key_values.get(key).map(|name| name.trim());
        if let Some(name) = name.filter(|name| !name.is_empty() && effects.get(name).is_none()) {
            log::warn!(
                "[Loader] {origin}: `{key}` names `{name}`, which is no registered effect; it draws nothing",
                origin = entity.diagnostic_origin(),
            );
        }
    }
}

/// The effect the placement names and the scale it authors over its rates.
fn component_from_entity(entity: &MapEntity) -> BillboardEmitterComponent {
    warn_layer_owned_keys(entity, &LAYER_OWNED_EMITTER_KEYS, "");
    warn_layer_owned_keys(entity, &SPLIT_LAYER_OWNED_KEYS, "");
    let particles = entity
        .key_values
        .get("particles")
        .map_or("", |name| name.trim());
    if particles.is_empty() {
        log::warn!(
            "[Loader] {origin}: `particles` names no effect; it draws nothing",
            origin = entity.diagnostic_origin(),
        );
    }
    let mut component = BillboardEmitterComponent::new(particles);
    if let Some(raw) = entity.key_values.get("rate_scale") {
        match raw.trim().parse::<f32>() {
            Ok(scale) if is_rate_scale(scale) => component.rate_scale = scale,
            _ => log::warn!(
                "[Loader] {origin}: key `rate_scale` must be from 0 to {MAX_RATE_SCALE}, got `{raw}`; using 1",
                origin = entity.diagnostic_origin(),
            ),
        }
    }
    component
}

/// Spawn an ECS entity carrying a `BillboardEmitterComponent` configured from
/// the map entity's KVPs. Returns `None` when the registry is exhausted.
pub(crate) fn handle(entity: &MapEntity, registry: &mut EntityRegistry) -> Option<EntityId> {
    let component = component_from_entity(entity);

    let transform = Transform {
        position: entity.origin,
        // The top of this frame is the way out. An emitter has no front, so it
        // keeps the authored frame unturned.
        rotation: entity.rotation_quat(),
        scale: Vec3::ONE,
    };
    let id = registry.try_spawn(transform, &entity.tags).or_else(|| {
        log::warn!(
            "[Loader] {origin}: entity registry exhausted; dropping billboard_emitter",
            origin = entity.diagnostic_origin(),
        );
        None
    })?;

    // `set_component` only fails on a stale id — the id was just returned by
    // `try_spawn` so it must be live.
    let _ = registry.set_component(id, component);
    // Tags are attached via `try_spawn`; per-placement KVP mirroring is
    // performed uniformly by `apply_classname_dispatch` after this handler
    // returns. Built-in handlers need not call `set_tags` or `set_map_kvps`
    // themselves.
    Some(id)
}

#[cfg(test)]
mod content_gate_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_foundation::ENGINE_SPARKS;
    use postretro_test_log_capture::LogCapture;
    use std::collections::HashMap;

    fn entity_with_kvps(pairs: &[(&str, &str)]) -> MapEntity {
        let mut kv = HashMap::new();
        for (k, v) in pairs {
            kv.insert((*k).to_string(), (*v).to_string());
        }
        MapEntity {
            map_ordinal: None,
            classname: CLASSNAME.to_string(),
            origin: Vec3::new(1.0, 2.0, 3.0),
            angles: Vec3::ZERO,
            key_values: kv,
            tags: vec![],
        }
    }

    fn spawned(pairs: &[(&str, &str)]) -> BillboardEmitterComponent {
        let mut registry = EntityRegistry::new();
        let id = handle(&entity_with_kvps(pairs), &mut registry).expect("spawn should succeed");
        registry
            .get_component::<BillboardEmitterComponent>(id)
            .unwrap()
            .clone()
    }

    fn warned_of(capture: &LogCapture, text: &str) -> bool {
        capture.records().iter().any(|record| {
            record.level == log::Level::Warn
                && record.message.contains(text)
                && record
                    .message
                    .contains("billboard_emitter @ (1.000, 2.000, 3.000)")
        })
    }

    #[test]
    fn keys_give_the_effect_and_a_scale_of_one_when_unauthored() {
        let capture = LogCapture::start();
        assert_eq!(
            spawned(&[("particles", "steam")]),
            BillboardEmitterComponent::new("steam")
        );
        assert_eq!(
            spawned(&[("particles", "steam"), ("rate_scale", "0")]).rate_scale,
            0.0
        );
        assert!(capture.records().is_empty());
        for bad in ["bad", "-1", "inf", "1e30"] {
            let emitter = spawned(&[("particles", "steam"), ("rate_scale", bad)]);
            assert_eq!(emitter.rate_scale, 1.0);
            assert!(warned_of(
                &capture,
                &format!("`rate_scale` must be from 0 to 1000, got `{bad}`")
            ));
        }
    }

    #[test]
    fn an_emitter_that_names_no_effect_spawns_and_warns_with_its_place() {
        for pairs in [vec![], vec![("particles", " ")]] {
            let capture = LogCapture::start();
            assert_eq!(spawned(&pairs), BillboardEmitterComponent::new(""));
            assert!(warned_of(&capture, "`particles` names no effect"));
        }

        let capture = LogCapture::start();
        let mut entity = entity_with_kvps(&[("particles", "gone")]);
        let known = entity_with_kvps(&[("particles", ENGINE_SPARKS)]);
        let effects = ParticleEffectRegistry::default();
        warn_unknown_effects(&[known, entity.clone()], &effects);
        assert_eq!(capture.records().len(), 1);
        assert!(warned_of(&capture, "names `gone`"));

        entity.classname = "vent".into();
        entity.key_values = HashMap::from([("initial_particles".into(), "gone".into())]);
        warn_unknown_effects(&[entity], &effects);
        assert!(
            capture.records()[1]
                .message
                .contains("vent @ (1.000, 2.000, 3.000): `initial_particles` names `gone`")
        );
    }

    #[test]
    fn a_key_a_layer_owns_warns_where_to_author_it() {
        for key in LAYER_OWNED_EMITTER_KEYS
            .into_iter()
            .chain(SPLIT_LAYER_OWNED_KEYS)
        {
            let capture = LogCapture::start();
            spawned(&[("particles", "steam"), (key, "1")]);
            assert_eq!(capture.records().len(), 1, "{key}");
            assert!(warned_of(
                &capture,
                &format!("key `{key}` has moved; author it on a layer")
            ));
        }
    }

    #[test]
    fn entity_spawns_at_map_origin() {
        let mut reg = EntityRegistry::new();
        let entity = entity_with_kvps(&[]);

        let id = handle(&entity, &mut reg).expect("spawn should succeed");
        let transform = reg.get_component::<Transform>(id).unwrap();
        assert_eq!(transform.position, Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn tags_are_copied_onto_entity() {
        let mut reg = EntityRegistry::new();
        let mut entity = entity_with_kvps(&[]);
        entity.tags = vec!["smoke_a".into(), "campfires".into()];

        let id = handle(&entity, &mut reg).expect("spawn should succeed");
        let tags = reg.get_tags(id).unwrap();
        assert_eq!(tags, &["smoke_a".to_string(), "campfires".to_string()]);
    }

    #[test]
    fn dispatch_routes_billboard_emitter_classname_to_handler() {
        // End-to-end through the dispatch table: the level loader walks map
        // entities and looks up classnames; this test covers that path.
        let mut dispatch = super::super::ClassnameDispatch::new();
        super::super::register_builtins(&mut dispatch);

        let entity = entity_with_kvps(&[("particles", "steam")]);
        let handler = dispatch
            .lookup(&entity.classname)
            .expect("billboard_emitter should be registered");

        let mut reg = EntityRegistry::new();
        let id = handler(&entity, &mut reg).expect("spawn should succeed");
        let stored = reg.get_component::<BillboardEmitterComponent>(id).unwrap();
        assert_eq!(stored.particles, "steam");
    }
}
