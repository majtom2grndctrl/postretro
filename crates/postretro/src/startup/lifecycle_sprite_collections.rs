//! Which sprite collections a level draws from, their requests to its load, and
//! their registration at its install.
//! See: context/lib/boot_sequence.md §3 · context/lib/rendering_pipeline.md §7.4

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use postretro_entities::EntityTypeDescriptor;
use postretro_foundation::ParticleEffectRegistry;
use postretro_level_format::sprite_collection::{canonical_sprite_name, is_loose_sprite};

use crate::render;
use crate::scripting::builtins::data_archetype::{
    ProjectileBodySprite, projectile_presentation_assets,
};
use crate::scripting_systems::particle_render::{ParticleRenderCollector, SpriteArt};
use crate::sprite_collection::{
    DEFAULT_SPRITE_SPECULAR_EXPONENT, DEFAULT_SPRITE_SPECULAR_INTENSITY, derive_collection_id,
};

const REGISTRATION: render::SpriteCollectionRegistration = render::SpriteCollectionRegistration {
    spec_intensity: DEFAULT_SPRITE_SPECULAR_INTENSITY,
    spec_exponent: DEFAULT_SPRITE_SPECULAR_EXPONENT,
};

/// One sprite a level draws, under the collection id its sprites carry.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LevelSprite {
    collection_id: String,
    /// The name that finds the art: a folder's in one spelling, so it is
    /// uploaded once, and a loose image's path as authored.
    asset: String,
    /// A body's emissive strength; a particle carries its own.
    emissive: f32,
    /// A body shows each frame this many milliseconds; `None` plays them all
    /// once a second.
    frame_duration_ms: Option<f32>,
}

impl LevelSprite {
    /// What particles draw: one collection a sprite, whatever throws it.
    fn particles(sprite: &str) -> Self {
        Self {
            collection_id: canonical_sprite_name(sprite),
            asset: asset_name(sprite),
            emissive: 0.0,
            frame_duration_ms: None,
        }
    }

    /// A projectile's body: a collection for each look the sprite is given.
    fn body(body: ProjectileBodySprite) -> Self {
        Self {
            collection_id: derive_collection_id(
                &body.sprite,
                body.frame_duration_ms,
                body.emissive,
            ),
            asset: asset_name(&body.sprite),
            emissive: body.emissive,
            frame_duration_ms: body.frame_duration_ms,
        }
    }

    fn request(&self, sources: &SpriteSources<'_>) -> render::SmokeCollectionRequest {
        render::SmokeCollectionRequest {
            collection_id: self.collection_id.clone(),
            asset: self.asset.clone(),
            texture_roots: sources.texture_roots.to_vec(),
            prm_cache_root: sources.prm_cache_root.to_path_buf(),
            registration: REGISTRATION,
        }
    }

    /// What the collector needs of the art the renderer `loaded`.
    fn art(&self, loaded: render::LoadedSpriteArt) -> SpriteArt {
        SpriteArt {
            frame_count: loaded.frame_count,
            width: loaded.width,
            body_loop: self
                .frame_duration_ms
                .map_or(1.0, |ms| ms / 1_000.0 * loaded.frame_count as f32),
            body_emissive: self.emissive,
        }
    }
}

fn asset_name(sprite: &str) -> String {
    if is_loose_sprite(sprite) {
        sprite.to_owned()
    } else {
        canonical_sprite_name(sprite)
    }
}

/// Every sprite a level can draw, each once: the `effects`', the engine's
/// included, whatever throws them, and the bodies of what `descriptors` fire.
pub(super) fn level_sprites(
    effects: &ParticleEffectRegistry,
    descriptors: &[EntityTypeDescriptor],
) -> Vec<LevelSprite> {
    let mut sprites: Vec<LevelSprite> = effects
        .iter()
        .flat_map(|effect| effect.layers.iter())
        .map(|layer| LevelSprite::particles(&layer.sprite))
        .collect();
    let bodies = projectile_presentation_assets(descriptors).body_sprites;
    sprites.extend(bodies.into_iter().map(LevelSprite::body));

    let mut seen = HashSet::new();
    sprites.retain(|sprite| !sprite.asset.is_empty() && seen.insert(sprite.collection_id.clone()));
    sprites
}

/// Where a level's sprite art and its baked files are.
pub(crate) struct SpriteSources<'a> {
    /// The mod's textures, then the engine's.
    pub(crate) texture_roots: &'a [PathBuf],
    pub(crate) prm_cache_root: &'a Path,
}

/// [`level_sprites`], as a load's set build takes them. The install still asks
/// for every one, so a sprite this misses is only loaded late.
pub(crate) fn level_sprite_requests(
    effects: &ParticleEffectRegistry,
    descriptors: &[EntityTypeDescriptor],
    sources: &SpriteSources<'_>,
) -> Vec<render::SmokeCollectionRequest> {
    level_sprites(effects, descriptors)
        .iter()
        .map(|sprite| sprite.request(sources))
        .collect()
}

/// Registers those of `sprites` not settled already, loading only what the
/// level's set was not built with. One with nothing to draw is left
/// unregistered, so what names it draws nothing.
pub(super) fn install_sprites(
    renderer: &mut render::Renderer,
    particle_render: &mut ParticleRenderCollector,
    sources: &SpriteSources<'_>,
    sprites: &[LevelSprite],
) {
    for sprite in sprites {
        if particle_render.is_settled(&sprite.collection_id) {
            continue;
        }
        let loaded = match renderer.sprite_collection_load(&sprite.collection_id) {
            render::SpriteCollectionLoad::Loaded(art) => Some(art),
            render::SpriteCollectionLoad::Missing => None,
            render::SpriteCollectionLoad::Untried => renderer.register_smoke_collection(
                &sprite.collection_id,
                &sprite.asset,
                sources.texture_roots,
                sources.prm_cache_root,
                REGISTRATION,
            ),
        };
        if let Some(loaded) = loaded {
            let index = particle_render.register_sprite(&sprite.collection_id);
            particle_render.set_sprite_art(index, sprite.art(loaded));
        } else {
            particle_render.note_missing(&sprite.collection_id);
        }
    }
}

#[cfg(test)]
#[path = "lifecycle_sprite_collections_tests.rs"]
mod tests;
