// The trail of another client's bolt, as an observer draws it.
// See: context/lib/entity_model.md §8

use postretro_foundation::{
    DrawRange, ParticleBlend, ParticleDirection, ParticleEffect, ParticleEffectRegistry,
    ParticleLayer,
};
use postretro_sim::particle_pool::ParticlePool;

use super::struck_body_tests::{arms, throwing_bolts};
use super::*;
use crate::scripting_systems::emitter_bridge::{EmitterBridge, EmitterFrame};
use crate::scripting_systems::particle_render::ParticleRenderCollector;

const TRAIL: &str = "smoke trail";
/// Each layer's sprite, and the way it leaves.
const LAYERS: [(&str, ParticleDirection); 5] = [
    ("normal", ParticleDirection::Normal),
    ("shot", ParticleDirection::Shot),
    ("reflect", ParticleDirection::Reflect),
    ("up", ParticleDirection::Up),
    ("along", ParticleDirection::Along([0.0, 0.0, 2.0])),
];

/// The host's copies of the shooter's bolts, which the fixture leaves out.
#[derive(Default)]
struct Flights {
    copies: netcode::HostProjectilePresentations,
    /// How many of the shooter's launches have a copy.
    launched: usize,
}

impl Flights {
    /// Give each new launch a copy that flies along `way`, run the tick that
    /// publishes it, and fly every copy on.
    fn step(&mut self, watched: &mut Watched, command: sim::SimCommand, way: Vec3) {
        let fixture = &mut watched.fixture;
        for launch in &fixture.presentations[self.launched..] {
            let mut launch = launch.clone();
            (launch.direction, launch.range) = (way, 20.0);
            self.copies.spawn_remote(
                &mut fixture.host.borrow_mut(),
                &mut fixture.allocator,
                &mut fixture.receive.as_mut().unwrap().set,
                &mut fixture.replication,
                &launch,
                fixture.tick.wrapping_add(1),
            );
        }
        self.launched = fixture.presentations.len();
        watched.step(command);
        self.copies.mark_current_poses_ingested();
        let fixture = &mut watched.fixture;
        self.copies.advance(
            &mut fixture.host.borrow_mut(),
            &mut fixture.allocator,
            &mut fixture.receive.as_mut().unwrap().set,
            &mut fixture.replication,
            &fixture.open,
            DT,
        );
    }
}

/// The trail's effect: one particle of each layer at once, then a stream.
fn trail() -> ParticleEffectRegistry {
    let layers = LAYERS.map(|(sprite, direction)| ParticleLayer {
        burst: [1, 1],
        rate: 60.0,
        direction,
        speed: DrawRange::fixed(1.0),
        ..ParticleLayer::new(ParticleBlend::Additive, sprite, DrawRange::fixed(5000.0))
    });
    ParticleEffectRegistry::new(vec![ParticleEffect {
        name: TRAIL.to_owned(),
        layers: layers.into(),
    }])
}

#[test]
fn an_observer_sees_a_trail_leave_by_the_back_of_the_flight_from_its_first_particle() {
    let model = ProjectileBodyVisual::Model {
        model: "props/bolt.glb".to_owned(),
        glow: None,
    };
    for body in [None, Some(model)] {
        let mut cast = throwing_bolts(arms());
        cast.edit(0, |_, weapon| {
            let visual = &mut weapon.projectile.as_mut().unwrap().visual;
            visual.trail = Some(TRAIL.to_owned());
            if let Some(body) = body.clone() {
                visual.body = body;
            }
        });
        let mut watched = Watched::new(cast, LinkConfig::perfect());
        let index = watched.watch_and_settle(LinkConfig::perfect());
        // The shot itself strikes the target, and its cue would end the copy.
        watched.watchers[index].cueless = true;

        let effects = trail();
        let mut collector = ParticleRenderCollector::new();
        let sprites = LAYERS.map(|(sprite, _)| collector.register_sprite(sprite));
        let mut flights = Flights::default();
        for way in [Vec3::X, Vec3::new(-2.0, 1.0, 2.0).normalize(), Vec3::NEG_Y] {
            let mut bridge = EmitterBridge::new();
            let mut pool = ParticlePool::new();
            for tick in 0..90 {
                let command = if tick == 0 { firing() } else { neutral() };
                flights.step(&mut watched, command, way);
                bridge.update(
                    &watched.watchers[index].peer.registry,
                    &mut EmitterFrame {
                        effects: &effects,
                        delta: DT,
                        pool: &mut pool,
                        collector: &mut collector,
                    },
                );
            }
            for ((sprite, _), collection) in LAYERS.into_iter().zip(sprites) {
                let case = format!("{sprite}, flying {way}, model {}", body.is_some());
                let expected = match sprite {
                    "up" => Vec3::Y,
                    "along" => Vec3::Z,
                    _ => -way,
                };
                let thrown = pool.iter().filter(|piece| piece.collection == collection);
                let left: Vec<_> = thrown.map(|piece| piece.velocity).collect();
                assert!(left.len() > 10, "{case}: {} particles", left.len());
                for left in left {
                    assert!(left.distance(expected) < 0.02, "{case}: {left}");
                }
            }
        }
    }
}
