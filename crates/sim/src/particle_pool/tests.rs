// Pool lifecycle, the values a layer gives its particles, and the live budget.
// See: context/lib/entity_model.md §8.

use std::sync::Arc;

use super::*;
use postretro_foundation::SurfaceId;
use postretro_foundation::{DrawRange, ParticleEffect};
use postretro_physics::collision::particle_queries::ParticleHit;
use postretro_test_log_capture::LogCapture;

pub(super) fn effect(name: &str, layers: Vec<ParticleLayer>) -> ParticleEffect {
    ParticleEffect {
        name: name.to_owned(),
        layers: layers.into(),
    }
}

/// `effect` thrown up from the origin as a step begins.
pub(super) fn throw_of(effect: &ParticleEffect) -> EffectThrow<'_> {
    EffectThrow {
        effect,
        point: Vec3::ZERO,
        normal: Vec3::Y,
        struck: false,
        shot: None,
        velocity: Vec3::ZERO,
        tick: 1,
        order: 0,
        age: 0.0,
    }
}

/// Step with nothing pulling or pushing.
pub(super) fn coast(pool: &mut ParticlePool, delta: f32) {
    pool.step(delta, |_| (0.0, Vec3::ZERO));
}

pub(super) fn warnings(capture: &LogCapture, text: &str) -> usize {
    capture
        .records()
        .iter()
        .filter(|record| record.level == log::Level::Warn && record.message.contains(text))
        .count()
}

/// Every particle by its lifetime, which a layer of ranges draws apart for
/// each: pool order carries no meaning.
pub(super) fn by_lifetime(pool: &ParticlePool) -> Vec<ParticleView> {
    let mut particles: Vec<_> = pool.iter().collect();
    particles.sort_by(|a, b| a.lifetime.total_cmp(&b.lifetime));
    particles
}

/// The same particles, in the same places.
pub(super) fn assert_same(actual: &[ParticleView], expected: &[ParticleView], run: &str) {
    assert_eq!(actual.len(), expected.len(), "{run}: how many");
    for (actual, expected) in actual.iter().zip(expected) {
        close(actual.lifetime, expected.lifetime);
        close_vec(actual.velocity, expected.velocity);
        let apart = actual.position.distance(expected.position);
        assert!(apart < 2e-3, "{run}: {apart} m apart");
        assert!((actual.age - expected.age).abs() < 1e-3, "{run}: age");
    }
}

/// One particle that ages, falls and slows.
pub(super) fn smoke() -> ParticleLayer {
    ParticleLayer {
        burst: [1, 1],
        gravity_scale: DrawRange::fixed(1.0),
        drag: DrawRange::fixed(0.2),
        size: Some(DrawRange::fixed(1.0)),
        size_over_lifetime: Arc::from([1.0, 3.0]),
        opacity_over_lifetime: Arc::from([1.0, 0.5]),
        color: [[0.3, 0.5, 0.7]; 2],
        ..ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(2000.0))
    }
}

/// Throw `layer` from `position`, its particles leaving at exactly `velocity`.
/// A sprite's collection is its name's length.
pub(super) fn launch(
    pool: &mut ParticlePool,
    layer: &ParticleLayer,
    position: Vec3,
    velocity: Vec3,
) {
    let layer = ParticleLayer {
        inherit_velocity: 1.0,
        ..layer.clone()
    };
    let launched = effect("launched", vec![layer]);
    let throw = EffectThrow {
        point: position,
        velocity,
        ..throw_of(&launched)
    };
    pool.throw(&throw, |sprite| Some(sprite.len()));
}

pub(super) fn close(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1e-5,
        "got {actual}, expected {expected}"
    );
}

pub(super) fn close_vec(actual: Vec3, expected: Vec3) {
    assert!(
        (actual - expected).abs().max_element() < 1e-5,
        "got {actual}, expected {expected}"
    );
}

#[test]
fn integration_matches_euler_steps_curves_drag_and_spin() {
    let mut pool = ParticlePool::new();
    let sizes = [0.5, 1.25, 0.25];
    let opacities = [1.0, 0.75, 0.0];
    let spin = 1.25_f32;
    let layer = ParticleLayer {
        lifetime_ms: DrawRange::fixed(5000.0),
        size_over_lifetime: Arc::from(sizes),
        opacity_over_lifetime: Arc::from(opacities),
        spin_degrees_per_second: DrawRange::fixed(spin.to_degrees()),
        ..smoke()
    };
    let mut position = Vec3::new(1.0, 2.0, -3.0);
    let mut velocity = Vec3::new(2.0, 3.0, -1.0);
    launch(&mut pool, &layer, position, velocity);
    let dt = 1.0 / 120.0;
    let mut age = 0.0;
    for _ in 0..480 {
        age += dt;
        position += velocity * dt;
        velocity.y += -9.81 * dt;
        velocity *= 1.0 - 0.2 * dt;
        pool.step(dt, |_| (-9.81, Vec3::ZERO));
        let particle = pool.iter().next().unwrap();
        close_vec(particle.position, position);
        close_vec(particle.velocity, velocity);
        close(particle.age, age);
        close(particle.rotation, spin * age);
        // Independent three-knot interpolation, including the segment switch.
        let t = age / 5.0;
        let (a, b, fraction) = if t < 0.5 {
            (0, 1, t * 2.0)
        } else {
            (1, 2, (t - 0.5) * 2.0)
        };
        let between = |knots: [f32; 3]| knots[a] * (1.0 - fraction) + knots[b] * fraction;
        close(particle.across(1.0), between(sizes));
        close(particle.opacity, between(opacities));
    }
    assert_eq!(pool.len(), 1);
}

#[test]
fn each_particle_samples_its_advanced_position_and_own_acceleration() {
    let mut pool = ParticlePool::new();
    let layer = ParticleLayer {
        drag: DrawRange::ZERO,
        ..smoke()
    };
    launch(&mut pool, &layer, Vec3::X * -1.0, Vec3::X * 2.0);
    launch(&mut pool, &layer, Vec3::X * -3.0, Vec3::X);
    let mut calls = 0;
    pool.step(1.0, |position| {
        calls += 1;
        if position.x > 0.0 {
            (-2.0, Vec3::Z * 3.0)
        } else {
            (-8.0, Vec3::Z * -4.0)
        }
    });
    assert_eq!(calls, 2);
    let particles: Vec<_> = pool.iter().collect();
    close_vec(particles[0].position, Vec3::X);
    close_vec(particles[0].velocity, Vec3::new(2.0, -2.0, 3.0));
    close_vec(particles[1].position, Vec3::X * -2.0);
    close_vec(particles[1].velocity, Vec3::new(1.0, -8.0, -4.0));
}

#[test]
fn particles_of_two_layers_move_age_and_draw_by_their_own_values() {
    let mut pool = ParticlePool::new();
    launch(&mut pool, &smoke(), Vec3::ZERO, Vec3::ZERO);
    let other = ParticleLayer {
        lifetime_ms: DrawRange::fixed(4000.0),
        gravity_scale: DrawRange::fixed(-2.0),
        drag: DrawRange::fixed(0.8),
        size_over_lifetime: Arc::from([4.0, 8.0]),
        opacity_over_lifetime: Arc::from([0.8, 0.2]),
        sprite: "other".repeat(2),
        color: [[0.9, 0.2, 0.1]; 2],
        ..smoke()
    };
    launch(&mut pool, &other, Vec3::ZERO, Vec3::ZERO);
    pool.step(0.5, |_| (-10.0, Vec3::ZERO));
    let particles = by_lifetime(&pool);
    for (particle, lifetime, rise, across, opacity, collection, color) in [
        (particles[0], 2.0, -4.5, 1.5, 0.875, 5, [0.3, 0.5, 0.7]),
        (particles[1], 4.0, 6.0, 4.5, 0.725, 10, [0.9, 0.2, 0.1]),
    ] {
        close(particle.lifetime, lifetime);
        close(particle.velocity.y, rise);
        close(particle.across(1.0), across);
        close(particle.opacity, opacity);
        assert_eq!(particle.collection, collection);
        close_vec(Vec3::from(particle.color), Vec3::from(color));
    }
    coast(&mut pool, 1.5);
    assert_eq!(pool.len(), 1);
    assert_eq!(pool.iter().next().unwrap().collection, 10);
}

#[test]
fn a_burst_shares_one_block_that_goes_with_its_last_particle() {
    let mut pool = ParticlePool::new();
    assert_eq!(pool.parameter_block_count(), 0);
    let burst = ParticleLayer {
        burst: [3, 3],
        ..smoke()
    };
    launch(&mut pool, &burst, Vec3::ZERO, Vec3::ZERO);
    assert_eq!(pool.parameter_block_count(), 1);
    launch(&mut pool, &burst, Vec3::X, Vec3::ZERO);
    assert_eq!(pool.parameter_block_count(), 2);
    coast(&mut pool, 2.0);
    assert!(pool.is_empty());
    assert_eq!(pool.parameter_block_count(), 0);
}

#[test]
fn a_recycled_block_never_lends_an_emitter_another_effects_look() {
    let source = EffectSource {
        point: Vec3::ZERO,
        normal: Vec3::Y,
        struck: false,
        shot: None,
        axes: glam::Quat::IDENTITY,
        velocity: Vec3::ZERO,
    };
    let step = RunStep {
        from: source,
        to: source,
        delta: 0.1,
        rate_scale: 1.0,
    };
    let puffs = ParticleLayer {
        burst: [0, 0],
        rate: 4.0,
        lifetime_ms: DrawRange::fixed(150.0),
        ..smoke()
    };
    let mut pool = ParticlePool::new();
    let mut vent = EffectRun::new(&effect("vent", vec![puffs]), 1, |_| Some(1));
    let mut advance = |pool: &mut ParticlePool| {
        vent.advance(pool, &step);
        coast(pool, step.delta);
        vent.live(pool)
    };
    assert_eq!(advance(&mut pool), 1);
    assert_eq!(advance(&mut pool), 0, "its first particle has died");
    launch(&mut pool, &smoke(), Vec3::ZERO, Vec3::ZERO);
    assert_eq!(advance(&mut pool), 1);
    let mut collections: Vec<_> = pool.iter().map(|view| view.collection).collect();
    collections.sort_unstable();
    assert_eq!(collections, [1, 5]);
}

#[test]
fn expiry_swap_removes_both_edges_without_skipping_or_repeating_survivors() {
    let mut pool = ParticlePool::new();
    for (index, lifetime) in [100.0, 1000.0, 100.0, 2000.0, 100.0]
        .into_iter()
        .enumerate()
    {
        let layer = ParticleLayer {
            lifetime_ms: DrawRange::fixed(lifetime),
            drag: DrawRange::ZERO,
            ..smoke()
        };
        launch(&mut pool, &layer, Vec3::X * index as f32, Vec3::X);
    }
    let mut calls = 0;
    pool.step(0.1, |_| {
        calls += 1;
        (0.0, Vec3::ZERO)
    });
    assert_eq!(calls, 5);
    let survivors = by_lifetime(&pool);
    assert_eq!(survivors.len(), 2);
    for (survivor, x) in survivors.iter().zip([1.1, 3.1]) {
        close(survivor.age, 0.1);
        close(survivor.position.x, x);
    }
    coast(&mut pool, 2.0);
    assert!(pool.is_empty());
    assert_eq!(pool.parameter_block_count(), 0);
}

#[test]
fn a_full_additive_budget_drops_newcomers_without_minting_or_evicting() {
    let mut pool = ParticlePool::new();
    let crowd = |count: usize, sprite: &str, lifetime_ms: f32| ParticleLayer {
        burst: [count as u32; 2],
        sprite: sprite.to_owned(),
        lifetime_ms: DrawRange::fixed(lifetime_ms),
        ..smoke()
    };
    let brief = crowd(9, "a", 200.0);
    let lasting = crowd(MAX_ADDITIVE_PARTICLES - 5, "bb", 2000.0);
    launch(&mut pool, &lasting, Vec3::ZERO, Vec3::ZERO);
    launch(&mut pool, &brief, Vec3::ZERO, Vec3::ZERO);
    let of = |pool: &ParticlePool, collection| {
        pool.iter()
            .filter(|view| view.collection == collection)
            .count()
    };
    assert_eq!(of(&pool, 1), 5, "as many as fit");
    let blocks = pool.parameter_block_count();
    launch(&mut pool, &crowd(9, "ccc", 200.0), Vec3::ZERO, Vec3::ZERO);
    assert_eq!(pool.parameter_block_count(), blocks);
    assert_eq!(of(&pool, 3), 0);
    assert_eq!(of(&pool, 2), MAX_ADDITIVE_PARTICLES - 5);

    coast(&mut pool, 0.3);
    assert_eq!(pool.len(), MAX_ADDITIVE_PARTICLES - 5);
    launch(&mut pool, &brief, Vec3::ZERO, Vec3::ZERO);
    assert_eq!(pool.len(), MAX_ADDITIVE_PARTICLES);
}

#[test]
fn overflow_warning_throttles_and_clear_resets_clock_and_warning() {
    let capture = LogCapture::start();
    let mut pool = ParticlePool::new();
    let full = ParticleLayer {
        burst: [MAX_ADDITIVE_PARTICLES as u32; 2],
        ..smoke()
    };
    let refused = |pool: &mut ParticlePool, time: f64| {
        pool.set_current_time(time);
        launch(pool, &smoke(), Vec3::ZERO, Vec3::ZERO);
        assert_eq!(pool.len(), MAX_ADDITIVE_PARTICLES);
    };
    launch(&mut pool, &full, Vec3::ZERO, Vec3::ZERO);
    for time in [50.0, 50.0, 50.9, 51.0] {
        refused(&mut pool, time);
    }
    pool.clear();
    launch(&mut pool, &full, Vec3::ZERO, Vec3::ZERO);
    refused(&mut pool, 0.1);
    assert_eq!(warnings(&capture, "[Particles] live budget"), 3);
}

#[test]
fn clear_empties_the_pool_and_keeps_its_storage() {
    let mut pool = ParticlePool::new();
    launch(&mut pool, &smoke(), Vec3::ZERO, Vec3::ZERO);
    let capacities = |pool: &ParticlePool| (pool.positions.capacity(), pool.blocks.capacity());
    let reserved = capacities(&pool);
    pool.clear();
    assert!(pool.is_empty());
    assert_eq!(pool.parameter_block_count(), 0);
    assert_eq!(capacities(&pool), reserved);
}

/// Pulls everything down and pushes it aside, and stops nothing.
struct Falling;

impl ParticleWorld for Falling {
    fn accelerations(&mut self, _: &[Vec3], accelerations: &mut [(f32, Vec3)]) {
        accelerations.fill((-9.8, Vec3::X));
    }

    fn cast(&mut self, _: Vec3, _: Vec3) -> Option<ParticleHit> {
        None
    }

    fn surface_of(&self, _: u16) -> Option<SurfaceId> {
        None
    }
}

#[test]
fn part_of_a_step_moves_particles_along_the_whole_steps_line_and_retires_none() {
    let brief = ParticleLayer {
        lifetime_ms: DrawRange::fixed(10.0),
        ..smoke()
    };
    let mut pool = ParticlePool::new();
    let velocity = Vec3::new(3.0, 6.0, -1.0);
    launch(&mut pool, &brief, Vec3::ONE, velocity);
    let step = 1.0 / 60.0;

    for part in [0.25, 0.5, 0.75, 1.0] {
        let mut copy = pool.clone();
        copy.move_in(step * part, &CollisionBudget::UNLIMITED, &mut Falling);
        assert_eq!(copy.len(), 1, "it dies with the step, not on the way");
        close_vec(
            copy.iter().next().unwrap().position,
            Vec3::ONE + velocity * step * part,
        );
    }
    pool.step_in(step, &CollisionBudget::UNLIMITED, &mut Falling);
    assert_eq!(pool.len(), 0);
}
