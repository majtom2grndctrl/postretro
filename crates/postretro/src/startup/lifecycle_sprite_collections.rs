//! Which sprite collections a level draws from, and their registration at its
//! install.
//! See: context/lib/boot_sequence.md §3 · context/lib/rendering_pipeline.md §7.4

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::data_registry::DataRegistry;
use postretro_entities::{ComponentKind, ComponentValue, EntityRegistry};
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_format::sprite_collection::canonical_sprite_name;

use crate::render;
use crate::scripting::builtins::data_archetype::{
    ProjectileBodySprite, find_descriptor, projectile_presentation_assets,
};
use crate::scripting::builtins::{PLAYER_START_CLASSNAME, descriptor_is_host_replicated};
use crate::scripting_systems::particle_render::{ParticleRenderCollector, SpriteArt};
use crate::sprite_collection::{
    DEFAULT_SPRITE_SPECULAR_EXPONENT, DEFAULT_SPRITE_SPECULAR_INTENSITY, derive_collection_id,
};
use crate::weapon;

/// One sprite a level draws, under the collection id its sprites carry.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LevelSprite {
    collection_id: String,
    /// The name as authored, which finds the art.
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
            asset: sprite.to_owned(),
            emissive: 0.0,
            frame_duration_ms: None,
        }
    }

    /// A projectile's body: a collection for each look the sprite is given.
    fn body(body: ProjectileBodySprite) -> Self {
        Self {
            collection_id: derive_collection_id(
                &body.sprite,
                None,
                body.frame_duration_ms,
                body.emissive,
                None,
                None,
            ),
            asset: body.sprite,
            emissive: body.emissive,
            frame_duration_ms: body.frame_duration_ms,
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

/// Every sprite the level can draw, each once: its emitters', every registered
/// effect's, projectiles' bodies and trails, and the default impact burst's.
/// Emitters that come later count too: those of suppressed placements, empty
/// outside a connected client, and of the archetypes a resolved spawner makes.
/// No other descriptor's emitter does.
pub(super) fn level_sprites(
    registry: &EntityRegistry,
    data: &DataRegistry,
    suppressed_placements: &[MapEntityRecord],
) -> Vec<LevelSprite> {
    let mut sprites = Vec::new();
    for (_, value) in registry.iter_with_kind(ComponentKind::BillboardEmitter) {
        if let ComponentValue::BillboardEmitter(emitter) = value {
            sprites.push(LevelSprite::particles(&emitter.sprite));
        }
    }
    // World install partitions pawn starts before its descriptor filter.
    let suppressed = suppressed_placements
        .iter()
        .filter(|placement| placement.classname != PLAYER_START_CLASSNAME)
        .filter_map(|placement| find_descriptor(&data.entities, &placement.classname))
        .filter(|descriptor| descriptor_is_host_replicated(descriptor));
    let spawned = registry
        .iter_with_kind(ComponentKind::Spawner)
        .filter_map(|(_, value)| match value {
            ComponentValue::Spawner(SpawnerComponent {
                archetype_name,
                resolved: true,
                ..
            }) => find_descriptor(&data.entities, archetype_name),
            _ => None,
        });
    sprites.extend(
        suppressed
            .chain(spawned)
            .filter_map(|descriptor| descriptor.emitter.as_ref())
            .map(|emitter| LevelSprite::particles(&emitter.sprite)),
    );
    sprites.extend(
        data.particles
            .iter()
            .flat_map(|effect| effect.layers.iter())
            .map(|layer| LevelSprite::particles(&layer.sprite)),
    );
    let projectiles = projectile_presentation_assets(&data.entities);
    sprites.extend(
        projectiles
            .trail_sprites
            .iter()
            .map(|sprite| LevelSprite::particles(sprite)),
    );
    sprites.extend(projectiles.body_sprites.into_iter().map(LevelSprite::body));
    sprites.push(LevelSprite::particles(weapon::impact_sprite_collection()));

    let mut seen = HashSet::new();
    sprites.retain(|sprite| !sprite.asset.is_empty() && seen.insert(sprite.collection_id.clone()));
    sprites
}

/// Where a level's sprite art and its baked files are.
pub(super) struct SpriteSources<'a> {
    /// The mod's textures, then the engine's.
    pub(super) texture_roots: &'a [PathBuf],
    pub(super) prm_cache_root: &'a Path,
}

/// Registers those of `sprites` no earlier pass over the level settled. One
/// with nothing to draw is left unregistered, so what names it draws nothing.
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
        let loaded = renderer.register_smoke_collection(
            &sprite.collection_id,
            &sprite.asset,
            sources.texture_roots,
            sources.prm_cache_root,
            render::SpriteCollectionRegistration {
                spec_intensity: DEFAULT_SPRITE_SPECULAR_INTENSITY,
                spec_exponent: DEFAULT_SPRITE_SPECULAR_EXPONENT,
            },
        );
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
