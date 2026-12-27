// Shared harness and component builders for the emitter bridge tests.

use std::collections::HashMap;

use super::*;
use postretro_entities::components::billboard_emitter::SpinAnimation;

mod cleanup;
mod cone;
mod emission;
mod replication;
mod spin;

struct Harness {
    bridge: EmitterBridge,
    pool: ParticlePool,
    collector: ParticleRenderCollector,
}
impl Harness {
    fn new() -> Self {
        let mut collector = ParticleRenderCollector::new();
        collector.register_sprite(&derive_collection_id(
            "smoke",
            Some(5.0),
            None,
            0.0,
            None,
            None,
        ));
        Self {
            bridge: EmitterBridge::new(),
            pool: ParticlePool::new(),
            collector,
        }
    }
    fn update(
        &mut self,
        registry: &mut EntityRegistry,
        delta: f32,
        spin_delta: f32,
        time: f32,
        _legacy_counts: &HashMap<EntityId, usize>,
    ) {
        self.bridge.update(
            registry,
            delta,
            spin_delta,
            time,
            &mut self.pool,
            &mut self.collector,
        );
    }
}
impl std::ops::Deref for Harness {
    type Target = EmitterBridge;
    fn deref(&self) -> &EmitterBridge {
        &self.bridge
    }
}
impl std::ops::DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut EmitterBridge {
        &mut self.bridge
    }
}
fn update_bridge(
    bridge: &mut Harness,
    registry: &mut EntityRegistry,
    delta: f32,
    current_time: f32,
) {
    bridge.update(registry, delta, delta, current_time, &HashMap::new());
}

fn base_component(rate: f32) -> BillboardEmitterComponent {
    BillboardEmitterComponent {
        rate,
        burst: None,
        spread: 0.0,
        lifetime: 5.0,
        velocity: [0.0, 1.0, 0.0],
        buoyancy: 0.0,
        drag: 0.0,
        size_over_lifetime: [1.0].into(),
        opacity_over_lifetime: [1.0].into(),
        color: [1.0, 1.0, 1.0],
        sprite: "smoke".into(),
        spin_rate: 0.0,
        spin_animation: None,
    }
}

fn count_particles_for(pool: &ParticlePool, parent: EntityId) -> usize {
    pool.live_count(parent)
}

fn spawn_emitter(registry: &mut EntityRegistry, component: BillboardEmitterComponent) -> EntityId {
    let id = registry.spawn(Transform::default());
    registry.set_component(id, component).unwrap();
    id
}
