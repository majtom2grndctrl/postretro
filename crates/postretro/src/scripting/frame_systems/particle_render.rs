// Particle-pool and projectile billboard collection into shared renderer instance bytes.
// See: context/lib/entity_model.md §8 · context/lib/rendering_pipeline.md §7.4
//
// `collect`: the per-frame walk into each view. `collections`: registration and
// per-collection buffers. `culling`: what each view keeps. `pack`: instance bytes.

use std::collections::{HashMap, HashSet};

use collections::CollectionBuffer;
use culling::ViewCells;
pub(crate) use pack::projectile_sprite_body;

#[path = "particle_render/collect.rs"]
mod collect;
#[path = "particle_render/collections.rs"]
mod collections;
#[path = "particle_render/culling.rs"]
mod culling;
#[path = "particle_render/pack.rs"]
mod pack;
#[cfg(test)]
#[path = "particle_render/tests/mod.rs"]
mod tests;

/// The game layer owns collection bookkeeping; GPU resources remain in SmokePass.
pub(crate) struct ParticleRenderCollector {
    buffers: Vec<CollectionBuffer>,
    sprite_to_collection: HashMap<String, usize>,
    default_collection: Option<usize>,
    warned_unregistered: HashSet<String>,
    cells: ViewCells,
}

impl ParticleRenderCollector {
    pub(crate) fn new() -> Self {
        Self {
            buffers: Vec::new(),
            sprite_to_collection: HashMap::new(),
            default_collection: None,
            warned_unregistered: HashSet::new(),
            cells: ViewCells::default(),
        }
    }
}

impl Default for ParticleRenderCollector {
    fn default() -> Self {
        Self::new()
    }
}
