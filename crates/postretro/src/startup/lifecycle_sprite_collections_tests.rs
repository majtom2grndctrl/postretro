//! Which sprites a level finds to load, and that it loads their baked files.

use std::path::Path;

use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::{DataRegistry, EntityRegistry, Transform};
use postretro_foundation::{
    DrawRange, ParticleBlend, ParticleEffect, ParticleEffectRegistry, ParticleLayer,
};
use postretro_level_format::prm::{
    PrmFile, PrmFormat, PrmHeader, PrmSlot, PrmSlots, STAGE_VERSION, cache_filename_for_key,
    expected_level_count,
};
use postretro_level_format::sprite_collection::find_sprite_collection;

use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::mesh_descriptor;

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
    use crate::scripting::builtins::net_descriptor::materialize_net_descriptor_presentation;
    use crate::scripting_systems::emitter_bridge::{EmitterBridge, EmitterFrame};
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
        descriptor.emitter = Some(BillboardEmitterComponent::new("plume"));
        let mut layer = ParticleLayer::new(
            ParticleBlend::Additive,
            "Unique_Plume",
            DrawRange::fixed(500.0),
        );
        layer.burst = [1, 1];
        let mut data = DataRegistry::new();
        data.entities = vec![descriptor];
        data.replace_particles(ParticleEffectRegistry::new(vec![ParticleEffect {
            name: "plume".to_owned(),
            layers: [layer].into(),
        }]));
        let mut collector = ParticleRenderCollector::new();
        for sprite in level_sprites(&data.particles, &data.entities) {
            collector.register_sprite(&sprite.collection_id);
        }

        let mut registry = EntityRegistry::new();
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
            &registry,
            &mut EmitterFrame {
                effects: &data.particles,
                delta: 1.0 / 60.0,
                pool: &mut pool,
                collector: &mut collector,
            },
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
fn a_level_loads_every_registered_effects_sprites_once_each() {
    let mut data = DataRegistry::new();
    data.replace_particles(effects(&["Gore/Drop", "smoke", "gore/drop"]));

    let sprites = level_sprites(&data.particles, &data.entities);
    let mut expected = vec!["gore/drop", "smoke"];
    let engine = postretro_foundation::engine_particles()
        .iter()
        .flat_map(|effect| effect.layers.iter())
        .map(|layer| layer.sprite.as_str());
    for sprite in engine {
        if !expected.contains(&sprite) {
            expected.push(sprite);
        }
    }
    assert_eq!(ids(&sprites), expected);
}

// The renderer keeps one upload for each name it is given.
#[test]
fn a_folder_is_loaded_by_one_name_however_it_is_spelled_and_a_loose_image_by_its_own() {
    let body = |sprite: &str| {
        LevelSprite::body(ProjectileBodySprite {
            sprite: sprite.to_owned(),
            emissive: 0.0,
            frame_duration_ms: None,
        })
    };
    assert_eq!(LevelSprite::particles("Gore\\Drop").asset, "gore/drop");
    assert_eq!(body("GORE/drop").asset, "gore/drop");
    assert_eq!(body("Gore/Drop_00.png").asset, "Gore/Drop_00.png");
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

// Regression: a suspend dropped the renderer and its art and kept the record of
// what was loaded, so the next install loaded nothing and particles had no art.
#[test]
fn a_platform_suspend_forgets_the_levels_sprites_and_particles() {
    let mut app = crate::startup::lifecycle::tests::test_app();
    let state = &mut app.presentation;
    let smoke = state.particle_render.register_sprite("smoke");
    let mut layer = ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(500.0));
    layer.burst = [1, 1];
    let effect = ParticleEffect {
        name: "puff".to_owned(),
        layers: [layer].into(),
    };
    state.particle_pool.throw(
        &postretro_sim::particle_pool::EffectThrow {
            effect: &effect,
            point: glam::Vec3::ZERO,
            normal: glam::Vec3::Y,
            shot: None,
            struck: false,
            velocity: glam::Vec3::ZERO,
            tick: 0,
            order: 0,
            age: 0.0,
        },
        |_| Some(smoke),
    );
    state
        .particle_pool
        .step(1.0 / 60.0, |_| (0.0, glam::Vec3::ZERO));
    assert_eq!(state.particle_pool.len(), 1);

    app.suspend_platform();
    assert!(app.presentation.particle_pool.is_empty());
    assert!(!app.presentation.particle_render.is_settled("smoke"));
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

    let sprites = level_sprites(&data.particles, &data.entities);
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
