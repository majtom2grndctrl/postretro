//! A reaction that stops and resumes emitters, on a host and two clients.
//! See: context/lib/networking.md §Presentation events vs. replicated state
use super::*;
use crate::scripting_systems::emitter_bridge::EmitterFrame;
use postretro_foundation::{
    DrawRange, ParticleBlend, ParticleEffect, ParticleEffectRegistry, ParticleLayer,
};

/// One the level places on every machine, and one the host alone places and
/// replicates, with how far along the level each stands.
const EMITTERS: [(&str, f32); 2] = [("emitter_only", 8.0), ("lit_prop", 12.0)];

fn machines(h: &mut Harness) -> impl Iterator<Item = &mut App> {
    std::iter::once(&mut h.host).chain(h.peers.iter_mut().map(|peer| &mut peer.app))
}

/// Run `frames`, throwing and ageing every machine's own particles.
fn run(h: &mut Harness, frames: usize) {
    let delta = DT as f32;
    for _ in 0..frames {
        h.step();
        for app in machines(h) {
            let ctx = script_ctx(app);
            let state = &mut app.presentation;
            state.emitter_bridge.update(
                &ctx.registry.borrow(),
                &mut EmitterFrame {
                    effects: &ctx.data_registry.borrow().particles,
                    delta,
                    pool: &mut state.particle_pool,
                    collector: &mut state.particle_render,
                },
            );
            state.particle_pool.step(delta, |_| (0.0, Vec3::ZERO));
        }
    }
}

/// Check the ages, in frames, of what each emitter has in the air everywhere.
#[track_caller]
fn assert_ages(h: &mut Harness, when: &str, holds: impl Fn(&[f32]) -> bool) {
    for (machine, app) in machines(h).enumerate() {
        for (emitter, x) in EMITTERS {
            let particles = app.presentation.particle_pool.iter();
            let ages: Vec<_> = particles
                .filter(|particle| (particle.position.x - x).abs() < 0.5)
                .map(|particle| particle.age / DT as f32)
                .collect();
            assert!(holds(&ages), "{when}: {emitter} on {machine}: {ages:?}");
        }
    }
}

#[test]
fn a_rate_scale_of_zero_stops_an_emitter_on_every_machine_and_one_resumes_it() {
    let mut h = Harness::new();
    h.connect_late();
    h.advance(40);
    for app in machines(&mut h) {
        // Half a second of particles, a frame apart.
        let puff = ParticleLayer {
            rate: 60.0,
            ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(500.0))
        };
        let effects = ParticleEffectRegistry::new(vec![ParticleEffect {
            name: "puff".to_owned(),
            layers: [puff].into(),
        }]);
        let ctx = script_ctx(app);
        ctx.data_registry.borrow_mut().replace_particles(effects);
        app.presentation.particle_render.register_sprite("smoke");
    }
    let mut reactions = Vec::new();
    for (tag, _) in EMITTERS {
        for (event, scale) in [("changes", 0.0), ("plate", 1.0)] {
            let args = json!({ "scale": scale });
            reactions.push(primitive(event, "setEmitterRate", Some(tag), args));
        }
    }
    h.install_reactions(reactions);

    run(&mut h, 60);
    assert_ages(&mut h, "running", |ages| ages.iter().any(|&age| age < 3.0));

    h.fire_plate(200.0, &[1]);
    // The link takes a few of these to bring the clients the change.
    run(&mut h, 17);
    assert_ages(&mut h, "stopped", |ages| {
        !ages.is_empty() && ages.iter().all(|&age| age > 4.0)
    });
    run(&mut h, 40);
    assert_ages(&mut h, "finished", <[f32]>::is_empty);

    h.fire_plate(100.0, &[1]);
    run(&mut h, 17);
    assert_ages(&mut h, "resumed", |ages| ages.iter().any(|&age| age < 3.0));
}
