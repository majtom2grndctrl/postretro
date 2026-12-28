// Where sprites are found, and the check that names each effect layer whose
// sprite is not there.
// See: context/lib/resource_management.md §1.3 · context/lib/scripting.md §2

use std::path::{Path, PathBuf};

use postretro_foundation::ParticleEffectRegistry;
use postretro_level_format::sprite_collection::sprite_name_fault;
use postretro_ui::CoreRoot;

/// The texture roots a sprite is looked for in, in order: the mod's, then the
/// engine's.
pub(crate) fn sprite_texture_roots(content_root: &Path, core_root: &CoreRoot) -> [PathBuf; 2] {
    [
        content_root.join("textures"),
        core_root.asset_path("textures"),
    ]
}

/// Warns once for each effect layer whose sprite name finds no art. Runs when
/// a mod's effects are committed, at load and at each reload, so a wrong name
/// shows before anything throws the effect.
pub(crate) fn warn_missing_effect_sprites(
    particles: &ParticleEffectRegistry,
    texture_roots: &[PathBuf],
) {
    for effect in particles.iter() {
        for (index, layer) in effect.layers.iter().enumerate() {
            if let Some(fault) = sprite_name_fault(texture_roots, &layer.sprite) {
                log::warn!(
                    "[Particles] effect `{}` layers[{index}].sprite: \"{}\" {fault}; the layer draws nothing",
                    effect.name,
                    layer.sprite,
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "effect_sprites_tests.rs"]
mod tests;
