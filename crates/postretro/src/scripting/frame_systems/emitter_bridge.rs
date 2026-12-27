// Frame-time emitter bridge: reads emitter entities and spawns anonymous pool particles.
// See: context/lib/scripting.md
//
// `entity`: emitters that are entities. `attached`: status emitters attached to
// afflicted entities. `state`: per-emitter state and seeding. `spawn`: one particle.

use std::collections::HashMap;

use postretro_entities::registry::EntityId;

use state::EmitterBridgeState;

// Names `emitter_bridge_tests.rs` reaches through `super::*`.
#[cfg(test)]
use crate::scripting_systems::particle_render::ParticleRenderCollector;
#[cfg(test)]
use crate::sprite_collection::derive_collection_id;
#[cfg(test)]
use glam::Vec3;
#[cfg(test)]
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
#[cfg(test)]
use postretro_entities::registry::{ComponentKind, EntityRegistry, Transform};
#[cfg(test)]
use postretro_render_cpu::smoke::MAX_SPRITES;
#[cfg(test)]
use postretro_sim::particle_pool::{ParticleParameters, ParticlePool};

#[path = "emitter_bridge/attached.rs"]
mod attached;
#[path = "emitter_bridge/entity.rs"]
mod entity;
#[path = "emitter_bridge/spawn.rs"]
mod spawn;
#[path = "emitter_bridge/state.rs"]
mod state;

/// Emitter bridge owning the per-emitter transient state. Constructed once and
/// run via [`EmitterBridge::update`] each frame after the script `tick`
/// dispatch and before the particle simulation.
pub(crate) struct EmitterBridge {
    states: HashMap<EntityId, EmitterBridgeState>,
    /// Status-presentation emitters attached to afflicted entities, keyed by
    /// entity and status (`crate::status_presentation`).
    attached: HashMap<(EntityId, u16), EmitterBridgeState>,
}

impl EmitterBridge {
    pub(crate) fn new() -> Self {
        Self {
            states: HashMap::new(),
            attached: HashMap::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.states.clear();
        self.attached.clear();
    }

    /// Number of live tracked emitter entries. Exposed for tests asserting
    /// state cleanup; not used by production paths yet.
    #[allow(dead_code)]
    pub(crate) fn tracked_count(&self) -> usize {
        self.states.len()
    }
}

impl Default for EmitterBridge {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "emitter_bridge/tests/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "emitter_bridge_tests.rs"]
mod integration_tests;
