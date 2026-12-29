// Shared harness for the emitter bridge tests.

use glam::{Quat, Vec3};
use postretro_entities::registry::Transform;
use postretro_foundation::{DrawRange, ParticleBlend, ParticleEffect, ParticleLayer};

use super::*;

mod cleanup;
mod emission;
mod frame;
mod trails;

/// The effect every test emitter throws.
const PUFF: &str = "puff";

struct Harness {
    registry: EntityRegistry,
    effects: ParticleEffectRegistry,
    bridge: EmitterBridge,
    pool: ParticlePool,
    collector: ParticleRenderCollector,
}

impl Harness {
    /// Emitters of [`PUFF`], which throws `layers`.
    fn new(layers: Vec<ParticleLayer>) -> Self {
        let mut collector = ParticleRenderCollector::new();
        collector.register_sprite("smoke");
        let mut harness = Self {
            registry: EntityRegistry::new(),
            effects: ParticleEffectRegistry::default(),
            bridge: EmitterBridge::new(),
            pool: ParticlePool::new(),
            collector,
        };
        harness.reload(layers);
        harness
    }

    /// Replace the registered effects, as a staged reload does.
    fn reload(&mut self, layers: Vec<ParticleLayer>) {
        self.effects = ParticleEffectRegistry::new(vec![ParticleEffect {
            name: PUFF.to_owned(),
            layers: layers.into(),
        }]);
    }

    fn spawn(&mut self) -> EntityId {
        self.spawn_at(Transform::default())
    }

    fn spawn_at(&mut self, pose: Transform) -> EntityId {
        let id = self.registry.spawn(pose);
        self.registry
            .set_component(id, BillboardEmitterComponent::new(PUFF))
            .unwrap();
        id
    }

    fn scale(&mut self, id: EntityId, rate_scale: f32) {
        let component = BillboardEmitterComponent {
            rate_scale,
            ..BillboardEmitterComponent::new(PUFF)
        };
        self.registry.set_component(id, component).unwrap();
    }

    fn place(&mut self, id: EntityId, position: Vec3) {
        let pose = Transform {
            position,
            ..Transform::default()
        };
        self.registry.set_component(id, pose).unwrap();
    }

    /// Throw for `delta` seconds without stepping what is thrown.
    fn emit(&mut self, delta: f32) {
        self.bridge.update(
            &self.registry,
            &mut EmitterFrame {
                effects: &self.effects,
                delta,
                pool: &mut self.pool,
                collector: &mut self.collector,
            },
        );
    }

    /// One whole frame, with nothing pulling or pushing.
    fn frame(&mut self, delta: f32) {
        self.emit(delta);
        self.pool.step(delta, |_| (0.0, Vec3::ZERO));
    }

    fn velocities(&self) -> Vec<Vec3> {
        self.pool.iter().map(|particle| particle.velocity).collect()
    }
}

/// A layer whose particles last five seconds and stay where they start. It
/// throws nothing until `burst` or `rate` is set.
fn layer() -> ParticleLayer {
    ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(5000.0))
}

fn burst(count: u32) -> ParticleLayer {
    ParticleLayer {
        burst: [count; 2],
        ..layer()
    }
}

fn rate(per_second: f32) -> ParticleLayer {
    ParticleLayer {
        rate: per_second,
        ..layer()
    }
}

#[track_caller]
fn assert_close(actual: Vec3, expected: Vec3) {
    assert!(
        actual.distance(expected) < 1.0e-4,
        "{actual}, not {expected}"
    );
}
