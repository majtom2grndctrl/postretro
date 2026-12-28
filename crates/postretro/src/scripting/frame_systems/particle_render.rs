// Particle-pool and projectile billboard collection into shared renderer instance bytes.
// See: context/lib/entity_model.md §8 · context/lib/rendering_pipeline.md §7.4
//
// `collect`: the per-frame walk into each view. `collections`: registration and
// per-collection buffers. `culling`: what each view keeps. `pack`: the instance a
// particle or body draws as. `sheet`: a collection's art and the frame shown.

use std::collections::{HashMap, HashSet};

use collections::CollectionBuffer;
use culling::ViewCells;
pub(crate) use pack::projectile_sprite_body;
use postretro_render_cpu::smoke::DEFAULT_PIXELS_PER_METER;
pub(crate) use sheet::SpriteArt;

#[path = "particle_render/collect.rs"]
mod collect;
#[path = "particle_render/collections.rs"]
mod collections;
#[path = "particle_render/culling.rs"]
mod culling;
#[path = "particle_render/pack.rs"]
mod pack;
#[path = "particle_render/sheet.rs"]
mod sheet;
#[cfg(test)]
#[path = "particle_render/tests/mod.rs"]
mod tests;

/// The game layer owns collection bookkeeping; GPU resources remain in SmokePass.
#[derive(Clone)]
pub(crate) struct ParticleRenderCollector {
    buffers: Vec<CollectionBuffer>,
    sprite_to_collection: HashMap<String, usize>,
    /// Ids the level has nothing to draw for, each logged once.
    reported_missing: HashSet<String>,
    cells: ViewCells,
    /// The mod's sprite pixels to a metre.
    pixels_per_meter: f32,
}

impl ParticleRenderCollector {
    pub(crate) fn new() -> Self {
        Self {
            buffers: Vec::new(),
            sprite_to_collection: HashMap::new(),
            reported_missing: HashSet::new(),
            cells: ViewCells::default(),
            pixels_per_meter: DEFAULT_PIXELS_PER_METER,
        }
    }

    /// Size art that names none, and cull, by the grid the renderer draws on.
    pub(crate) fn set_pixels_per_meter(&mut self, pixels_per_meter: f32) {
        self.pixels_per_meter = pixels_per_meter;
    }
}

impl Default for ParticleRenderCollector {
    fn default() -> Self {
        Self::new()
    }
}
