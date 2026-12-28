// Frame-time emitter bridge: runs the named effect of every shown emitter, be it
// an entity's, a projectile's trail or a status's.
// See: context/lib/entity_model.md §8
//
// `emitter`: one emitter's run from frame to frame. `source`: where it stands,
// which way is out of it and how it moves.

use std::collections::HashMap;

use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::registry::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::ParticleEffectRegistry;
use postretro_sim::particle_pool::ParticlePool;

use crate::scripting_systems::particle_render::ParticleRenderCollector;
use crate::status_presentation::StatusPresentation;
use emitter::Emitter;

#[path = "emitter_bridge/emitter.rs"]
mod emitter;
#[path = "emitter_bridge/source.rs"]
mod source;

/// Sets a status's draws apart from those of an entity's own emitter.
const STATUS_ID: u64 = 1 << 63;

/// What a frame's emitters throw, and the time they throw for.
pub(crate) struct EmitterFrame<'a> {
    pub(crate) effects: &'a ParticleEffectRegistry,
    /// Seconds, the same the pool then steps by.
    pub(crate) delta: f32,
    pub(crate) pool: &'a mut ParticlePool,
    pub(crate) collector: &'a mut ParticleRenderCollector,
}

/// Runs every emitter's effect while the emitter is shown. A hidden one keeps
/// its place in its effect. One that is gone throws nothing more, and what it
/// threw lives on. Runs after the script tick and before the particle step.
#[derive(Clone, Default)]
pub(crate) struct EmitterBridge {
    entities: HashMap<EntityId, Emitter>,
    /// By [`AttachedEmitter::track`](crate::status_presentation::AttachedEmitter::track),
    /// which ends with its status and not with a frame that hides it.
    statuses: HashMap<u64, Emitter>,
}

impl EmitterBridge {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// End every emitter, as a level unload does.
    pub(crate) fn clear(&mut self) {
        self.entities.clear();
        self.statuses.clear();
    }

    /// Emitters held, hidden ones included.
    #[cfg(test)]
    pub(crate) fn tracked_count(&self) -> usize {
        self.entities.len() + self.statuses.len()
    }

    /// Run every drawn entity's [`BillboardEmitterComponent`], trails included.
    pub(crate) fn update(&mut self, registry: &EntityRegistry, frame: &mut EmitterFrame<'_>) {
        self.entities.retain(|&id, _| {
            registry
                .get_component::<BillboardEmitterComponent>(id)
                .is_ok()
        });
        if frame.delta <= 0.0 {
            return;
        }
        self.entities.values_mut().for_each(Emitter::begin_frame);
        for (id, value) in registry
            .presentation()
            .iter_with_kind(ComponentKind::BillboardEmitter)
        {
            let ComponentValue::BillboardEmitter(component) = value else {
                continue;
            };
            let emitter = self
                .entities
                .entry(id)
                .or_insert_with(|| Emitter::new(u64::from(id.to_raw())));
            let source = if source::flies(registry, id) {
                source::trail(registry, id, emitter, frame.delta)
            } else {
                source::entity(registry, id, None, emitter, frame.delta)
            };
            if let Some(source) = source {
                emitter.run(frame, &component.particles, component.rate_scale, source);
            }
        }
    }

    /// Run the effect of every status attached this frame, from its entity's
    /// body centre. The attached list is built before the frame-end pass, so an
    /// entity despawned since then throws nothing.
    pub(crate) fn update_statuses(
        &mut self,
        registry: &EntityRegistry,
        presentation: &StatusPresentation,
        frame: &mut EmitterFrame<'_>,
    ) {
        self.statuses
            .retain(|&track, _| presentation.is_tracked(track));
        if frame.delta <= 0.0 {
            return;
        }
        self.statuses.values_mut().for_each(Emitter::begin_frame);
        for attached in presentation.attached() {
            let Some(particles) = presentation.particles(attached.status) else {
                continue;
            };
            let emitter = self
                .statuses
                .entry(attached.track)
                .or_insert_with(|| Emitter::new(attached.track | STATUS_ID));
            let centre = Some(attached.origin);
            let source = source::entity(registry, attached.entity, centre, emitter, frame.delta);
            if let Some(source) = source {
                emitter.run(frame, particles, 1.0, source);
            }
        }
    }
}

#[cfg(test)]
#[path = "emitter_bridge/tests/mod.rs"]
mod tests;
