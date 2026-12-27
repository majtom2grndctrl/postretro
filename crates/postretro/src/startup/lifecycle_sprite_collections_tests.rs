//! Which sprites a level finds to load, and that it loads their baked files.

use std::path::Path;

use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::{DataRegistry, Transform};
use postretro_foundation::{
    DrawRange, ParticleBlend, ParticleEffect, ParticleEffectRegistry, ParticleLayer,
};
use postretro_level_format::prm::{
    PrmFile, PrmFormat, PrmHeader, PrmSlot, PrmSlots, STAGE_VERSION, cache_filename_for_key,
    expected_level_count,
};
use postretro_level_format::sprite_collection::find_sprite_collection;

use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, mesh_descriptor,
};

fn emitter(sprite: &str) -> BillboardEmitterComponent {
    BillboardEmitterComponent {
        rate: 0.0,
        burst: Some(1),
        spread: 0.0,
        lifetime: 0.5,
        velocity: [0.0; 3],
        buoyancy: 0.0,
        drag: 0.0,
        size_over_lifetime: vec![1.0].into(),
        opacity_over_lifetime: vec![1.0].into(),
        color: [1.0; 3],
        sprite: sprite.to_string(),
        spin_rate: 0.0,
        spin_animation: None,
    }
}

fn effects(sprites: &[&str]) -> ParticleEffectRegistry {
    ParticleEffectRegistry::new(vec![ParticleEffect {
        name: "burst".to_owned(),
        layers: sprites
            .iter()
            .map(|sprite| {
                ParticleLayer::new(ParticleBlend::Cutout, sprite, DrawRange::fixed(100.0))
            })
            .collect(),
    }])
}

fn ids(sprites: &[LevelSprite]) -> Vec<&str> {
    sprites
        .iter()
        .map(|sprite| sprite.collection_id.as_str())
        .collect()
}

// Regression: suppressed Health/Mesh+Emitter placements registered no sprite
// before their display copies emitted, so particles drew another's.
#[test]
fn a_suppressed_placements_emitter_is_loaded_before_its_display_copy_emits() {
    use crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
    use crate::scripting::builtins::filter_out_client_host_replicated_placements;
    use crate::scripting::builtins::net_descriptor::materialize_net_descriptor_presentation;
    use crate::scripting::map_entity::MapEntity;
    use crate::scripting_systems::emitter_bridge::EmitterBridge;
    use postretro_scripting_core::data_descriptors::HealthDescriptor;

    for health_only in [true, false] {
        let mut descriptor = mesh_descriptor("networked_plume", false);
        if health_only {
            descriptor.mesh = None;
            descriptor.health = Some(HealthDescriptor {
                max: 30.0,
                hitbox: None,
                zone_multipliers: Default::default(),
                ..Default::default()
            });
        }
        descriptor.emitter = Some(emitter("Unique_Plume"));
        let mut data = DataRegistry::new();
        data.entities = vec![descriptor];
        let records = vec![MapEntityRecord {
            classname: "networked_plume".to_string(),
            ..Default::default()
        }];
        let placements: Vec<MapEntity> = records.iter().cloned().map(Into::into).collect();
        let kept = filter_out_client_host_replicated_placements(&placements, &data.entities);
        assert!(
            kept.is_empty(),
            "the real connected-client filter suppresses this placement"
        );
        let mut registry = EntityRegistry::new();
        apply_data_archetype_dispatch(&kept, &data.entities, &HashSet::new(), &mut registry, None);
        let mut collector = ParticleRenderCollector::new();
        for sprite in level_sprites(&registry, &data, &records) {
            collector.register_sprite(&sprite.collection_id);
        }

        let display = registry.spawn(Transform::default());
        assert!(materialize_net_descriptor_presentation(
            "networked_plume",
            &data.entities,
            &mut registry,
            display,
            None,
        ));
        let mut pool = postretro_sim::particle_pool::ParticlePool::new();
        EmitterBridge::new().update(
            &mut registry,
            1.0 / 60.0,
            1.0 / 60.0,
            0.0,
            &mut pool,
            &mut collector,
        );
        let particle = pool
            .iter()
            .next()
            .expect("display copy emits its authored burst");
        assert_eq!(
            Some(particle.collection),
            collector.find_collection("unique_plume")
        );
    }
}

#[test]
fn a_level_loads_its_emitters_effects_and_projectiles_but_no_unused_emitter() {
    let mut registry = EntityRegistry::new();
    let local = registry.spawn(Transform::default());
    registry.set_component(local, emitter("local")).unwrap();
    let mut data = DataRegistry::new();
    data.replace_particles(effects(&["Gore/Drop", "local"]));
    let mut resolved = behavior_enemy_descriptor("spawned_plume");
    resolved.emitter = Some(emitter("spawned"));
    let mut unused = mesh_descriptor("unused_plume", false);
    unused.emitter = Some(emitter("unused"));
    let mut unplaced = behavior_enemy_descriptor("unplaced_plume");
    unplaced.emitter = Some(emitter("unplaced"));
    data.entities = vec![resolved, unused, unplaced];
    for name in ["spawned_plume", "unused_plume", "missing"] {
        let id = registry.spawn(Transform::default());
        registry
            .set_component(
                id,
                SpawnerComponent {
                    archetype_name: name.to_string(),
                    count: 1,
                    spawned_tags: vec![],
                    keep_corpse: false,
                    resolved: false,
                },
            )
            .unwrap();
    }
    // Install's own resolver, whose AI-only gate leaves the non-AI descriptor
    // inert though a spawner names it.
    super::super::resolve_spawners_for_level(
        &mut registry,
        &data.entities,
        None,
        &crate::spawner::SpawnContext::default(),
    );

    let sprites = level_sprites(&registry, &data, &[]);
    let mut expected = vec!["local", "spawned", "gore/drop"];
    let engine: Vec<&str> = postretro_foundation::engine_particles()
        .iter()
        .flat_map(|effect| effect.layers.iter())
        .map(|layer| layer.sprite.as_str())
        .collect();
    for sprite in engine {
        if !expected.contains(&sprite) {
            expected.push(sprite);
        }
    }
    assert_eq!(ids(&sprites), expected);
}

#[test]
fn a_bodys_look_is_part_of_its_id_and_its_cadence_counts_the_frames() {
    let body = |emissive, frame_duration_ms| {
        LevelSprite::body(ProjectileBodySprite {
            sprite: "bolt".to_string(),
            emissive,
            frame_duration_ms,
        })
    };
    let still = body(0.0, None);
    let animated = body(2.5, Some(50.0));
    assert_ne!(still.collection_id, animated.collection_id);
    assert_ne!(
        still.collection_id,
        LevelSprite::particles("bolt").collection_id
    );

    let loaded = render::LoadedSpriteArt {
        frame_count: 3,
        width: 16,
    };
    let art = animated.art(loaded);
    assert_eq!((art.frame_count, art.width), (3, 16));
    assert!((art.body_loop - 0.15).abs() <= f32::EPSILON);
    assert_eq!(art.body_emissive, 2.5);
    assert_eq!(still.art(loaded).body_loop, 1.0);
}

/// A frame file no decoder reads, so that only a baked file can load it.
fn write_unreadable_frame(textures: &Path, name: &str) {
    let folder = textures.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let stem = name.rsplit('/').next().unwrap();
    std::fs::write(folder.join(format!("{stem}_00.png")), name).unwrap();
}

/// The baked file of the collection `name` in `textures`.
fn write_baked(textures: &Path, name: &str, baked: &Path) {
    let key = find_sprite_collection(&[textures], name)
        .expect("the frame was written")
        .filename_key();
    let (width, height) = (2, 2);
    let level_count = expected_level_count(width, height);
    let texels: usize = (0..level_count)
        .map(|level| usize::from((width >> level).max(1)) * usize::from((height >> level).max(1)))
        .sum();
    let file = PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask: PrmSlots::DIFFUSE,
            bundle_hash: key,
            total_body_bytes: 0,
            layer_count: 1,
        },
        slots: [
            Some(PrmSlot {
                format: PrmFormat::Rgba8UnormSrgb,
                width,
                height,
                level_count,
                payload: vec![200; texels * 4],
            }),
            None,
            None,
            None,
        ],
    };
    std::fs::write(
        baked.join(format!("{}.prm", cache_filename_for_key(&key))),
        file.to_bytes().unwrap(),
    )
    .unwrap();
}

#[test]
fn install_loads_an_effects_sprites_from_their_baked_files_and_leaves_missing_ones_out() {
    let test =
        "install_loads_an_effects_sprites_from_their_baked_files_and_leaves_missing_ones_out";
    let Some(mut renderer) = crate::level_load::test_support::offscreen_renderer_or_skip(test)
    else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let roots = [dir.path().join("mod"), dir.path().join("engine")];
    write_unreadable_frame(&roots[0], "gore/drop");
    write_baked(&roots[0], "gore/drop", dir.path());
    write_unreadable_frame(&roots[1], "impact/spark");
    write_baked(&roots[1], "impact/spark", dir.path());
    write_unreadable_frame(&roots[0], "unbaked");
    let mut data = DataRegistry::new();
    data.replace_particles(effects(&["Gore/Drop", "unbaked", "absent"]));

    let sprites = level_sprites(&EntityRegistry::new(), &data, &[]);
    let mut collector = ParticleRenderCollector::new();
    let sources = SpriteSources {
        texture_roots: &roots,
        prm_cache_root: dir.path(),
    };
    install_sprites(&mut renderer, &mut collector, &sources, &sprites);

    for (sprite, loads) in [
        ("gore/drop", true),
        ("impact/spark", true),
        ("unbaked", false),
        ("absent", false),
    ] {
        assert_eq!(
            collector.find_collection(sprite).is_some(),
            loads,
            "{sprite}"
        );
    }
}
