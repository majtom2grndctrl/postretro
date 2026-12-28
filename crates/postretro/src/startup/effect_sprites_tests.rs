// The sprite names of registered effects, against the folders on disk.

use std::path::Path;

use postretro_foundation::{
    DrawRange, ParticleBlend, ParticleEffect, ParticleEffectRegistry, ParticleLayer,
    engine_particles,
};
use postretro_level_format::sprite_collection::find_sprite_collection;
use postretro_test_log_capture::LogCapture;

use super::*;

fn effect(name: &str, sprites: &[&str]) -> ParticleEffect {
    ParticleEffect {
        name: name.to_owned(),
        layers: sprites
            .iter()
            .map(|sprite| {
                ParticleLayer::new(ParticleBlend::Additive, sprite, DrawRange::fixed(100.0))
            })
            .collect(),
    }
}

/// The engine's own `core/`.
fn engine_core() -> CoreRoot {
    CoreRoot::at(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core"))
}

fn write_file(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"frame").unwrap();
}

#[test]
fn a_misspelled_sprite_warns_with_its_effect_layer_and_the_nearest_folder() {
    let content = tempfile::tempdir().unwrap();
    let textures = content.path().join("textures");
    write_file(&textures.join("gore/flesh_bit/flesh_bit_00.png"));
    write_file(&textures.join("gore/splat/drop.png"));
    let roots = sprite_texture_roots(content.path(), &engine_core());
    let gore = effect(
        "gore",
        &[
            "Gore/Flesh_Bit",
            "gore/flesh_bti",
            "impact/chip",
            "gore/splat",
        ],
    );

    let log = LogCapture::start();
    warn_missing_effect_sprites(&ParticleEffectRegistry::new(vec![gore]), &roots);

    log.assert_logged_once(
        log::Level::Warn,
        "effect `gore` layers[1].sprite: \"gore/flesh_bti\" names no sprite folder; the nearest is \"gore/flesh_bit\"",
    );
    log.assert_logged_once(
        log::Level::Warn,
        "effect `gore` layers[3].sprite: \"gore/splat\"",
    );
    log.assert_logged_once(log::Level::Warn, "splat_00.png");
    assert_eq!(
        log.records().len(),
        2,
        "the good names and the engine's are quiet"
    );

    // The name corrected, as a reload brings it.
    drop(log);
    let log = LogCapture::start();
    let fixed = effect("gore", &["gore/flesh_bit"]);
    warn_missing_effect_sprites(&ParticleEffectRegistry::new(vec![fixed]), &roots);
    assert_eq!(log.records().len(), 0);
}

#[test]
fn every_engine_effects_sprite_is_shipped_art() {
    let textures = engine_core().asset_path("textures");
    for effect in engine_particles() {
        for layer in effect.layers.iter() {
            let collection = find_sprite_collection(&[&textures], &layer.sprite)
                .unwrap_or_else(|| panic!("{}: no art for {}", effect.name, layer.sprite));
            for frame in &collection.diffuse {
                let image = image::open(frame)
                    .unwrap_or_else(|error| panic!("{}: {error}", frame.display()))
                    .to_rgba8();
                let grey = image
                    .pixels()
                    .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]);
                assert!(grey, "{}: its hue is the layer's colour", frame.display());
                assert!(
                    layer.blend == ParticleBlend::Additive
                        || image.pixels().all(|pixel| matches!(pixel[3], 0 | 255)),
                    "{}: cutout art has hard edges",
                    frame.display()
                );
            }
        }
    }
}
