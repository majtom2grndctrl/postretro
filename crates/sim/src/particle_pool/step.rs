// Chunked frame-time particle integration and expiry.
// See: context/lib/entity_model.md §8.

use glam::Vec3;
use postretro_entities::EntityRegistry;
use postretro_physics::collision::particle_queries::ParticleHit;

use super::flight::{Flight, accelerate};
use super::{ParticlePool, ParticleWorld};

const ACCELERATION_BATCH_SIZE: usize = 64;

/// A world of accelerations alone: nothing in it stops a particle.
struct OpenWorld<F>(F);

impl<F: FnMut(&[Vec3], &mut [(f32, Vec3)])> ParticleWorld for OpenWorld<F> {
    fn accelerations(&mut self, positions: &[Vec3], accelerations: &mut [(f32, Vec3)]) {
        (self.0)(positions, accelerations);
    }

    fn cast(&mut self, _from: Vec3, _to: Vec3) -> Option<ParticleHit> {
        None
    }
}

impl ParticlePool {
    /// Integrate once on frame time with a point resolver.
    pub fn step(
        &mut self,
        registry: &EntityRegistry,
        delta: f32,
        mut resolve_acceleration: impl FnMut(Vec3) -> (f32, Vec3),
    ) {
        self.step_batched(registry, delta, |positions, accelerations| {
            for (&position, acceleration) in positions.iter().zip(accelerations) {
                *acceleration = resolve_acceleration(position);
            }
        });
    }

    /// [`Self::step_in`] a world with nothing to hit.
    pub fn step_batched(
        &mut self,
        registry: &EntityRegistry,
        delta: f32,
        resolve_accelerations: impl FnMut(&[Vec3], &mut [(f32, Vec3)]),
    ) {
        self.step_in(registry, delta, &mut OpenWorld(resolve_accelerations));
    }

    /// Throw what earlier throws still owe this frame, then advance every
    /// particle to its end. The world resolves each chunk's advanced positions
    /// into the equally sized output and must fill all of it; chunks imply no
    /// spatial coherence. Gravity is scaled per particle, while push is not.
    pub fn step_in(
        &mut self,
        registry: &EntityRegistry,
        delta: f32,
        world: &mut impl ParticleWorld,
    ) {
        self.run_thrown(delta);
        self.turn_with_emitters(registry, delta);
        // Colliding particles take no part in a chunk: they move by stretches.
        let mut free = [(0, 0.0); ACCELERATION_BATCH_SIZE];
        let mut filled = 0;
        for index in 0..self.len() {
            // Rounding may leave one born as the frame ends a hair unborn.
            let age = (self.ages[index] + delta).max(0.0);
            self.ages[index] = age;
            let step = match self.flights[index] {
                Flight::Free => delta,
                Flight::New => {
                    self.flights[index] = Flight::Free;
                    age
                }
                Flight::Flying => {
                    self.fly(index, world);
                    continue;
                }
                Flight::Resting => continue,
            };
            free[filled] = (index, step);
            filled += 1;
            if filled == ACCELERATION_BATCH_SIZE {
                self.drift(&free, world);
                filled = 0;
            }
        }
        if filled > 0 {
            self.drift(&free[..filled], world);
        }
        // Defer compaction until every chunk has stepped. Removing backwards
        // only moves an already-stepped survivor, never an unqueried particle.
        for index in (0..self.len()).rev() {
            if self.ages[index] >= self.motions[index].lifetime {
                self.remove(index);
            }
        }
    }

    /// Move one chunk of free particles, each by its own step.
    fn drift(&mut self, free: &[(usize, f32)], world: &mut impl ParticleWorld) {
        let mut positions = [Vec3::ZERO; ACCELERATION_BATCH_SIZE];
        let mut accelerations = [(0.0, Vec3::ZERO); ACCELERATION_BATCH_SIZE];
        let positions = &mut positions[..free.len()];
        let accelerations = &mut accelerations[..free.len()];
        for (&(index, step), position) in free.iter().zip(positions.iter_mut()) {
            self.positions[index] += self.velocities[index] * step;
            *position = self.positions[index];
        }
        world.accelerations(positions, accelerations);
        for (&(index, step), &mut (gravity, push)) in free.iter().zip(accelerations) {
            self.velocities[index] = accelerate(
                self.velocities[index],
                self.motions[index],
                gravity,
                push,
                step,
            );
        }
    }
}
