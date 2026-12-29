// Chunked frame-time particle integration and expiry.
// See: context/lib/entity_model.md §8.

use glam::Vec3;
use postretro_foundation::SurfaceId;
use postretro_physics::collision::particle_queries::ParticleHit;

use super::flight::{Flight, accelerate};
use super::ranking::Asking;
use super::{CollisionBudget, ParticlePool, ParticleWorld};

const ACCELERATION_BATCH_SIZE: usize = 64;

/// Free particles waiting to share one query, each with the time it moves by.
struct Chunk {
    free: [(usize, f32); ACCELERATION_BATCH_SIZE],
    filled: usize,
}

/// A world of accelerations alone: nothing in it stops a particle.
struct OpenWorld<F>(F);

impl<F: FnMut(&[Vec3], &mut [(f32, Vec3)])> ParticleWorld for OpenWorld<F> {
    fn accelerations(&mut self, positions: &[Vec3], accelerations: &mut [(f32, Vec3)]) {
        (self.0)(positions, accelerations);
    }

    fn cast(&mut self, _from: Vec3, _to: Vec3) -> Option<ParticleHit> {
        None
    }

    fn surface_of(&self, _texture: u16) -> Option<SurfaceId> {
        None
    }
}

impl ParticlePool {
    /// Integrate once on frame time with a point resolver.
    pub fn step(&mut self, delta: f32, mut resolve_acceleration: impl FnMut(Vec3) -> (f32, Vec3)) {
        self.step_batched(delta, |positions, accelerations| {
            for (&position, acceleration) in positions.iter().zip(accelerations) {
                *acceleration = resolve_acceleration(position);
            }
        });
    }

    /// [`Self::step_in`] a world with nothing to hit.
    pub fn step_batched(
        &mut self,
        delta: f32,
        resolve_accelerations: impl FnMut(&[Vec3], &mut [(f32, Vec3)]),
    ) {
        self.step_in(
            delta,
            &CollisionBudget::UNLIMITED,
            &mut OpenWorld(resolve_accelerations),
        );
    }

    /// Throw what earlier throws still owe this frame, then advance every
    /// particle to its end. The world resolves each chunk's advanced positions
    /// into the equally sized output and must fill all of it; chunks imply no
    /// spatial coherence. Gravity is scaled per particle, while push is not.
    ///
    /// Colliding particles make at most the budget's casts between them. Past
    /// it, the least noticeable pass through everything from here on.
    pub fn step_in(
        &mut self,
        delta: f32,
        budget: &CollisionBudget,
        world: &mut impl ParticleWorld,
    ) {
        self.run_thrown(delta);
        self.move_in(delta, budget, world);
        // Defer compaction until every chunk has stepped. Removing backwards
        // only moves an already-stepped survivor, never an unqueried particle.
        for index in (0..self.len()).rev() {
            if self.ages[index] >= self.motions[index].lifetime {
                self.remove(index);
            }
        }
    }

    /// [`Self::step_in`] short of its throws and its removals: a particle past its
    /// lifetime stays, at the end of its curves. For part of a step, whose births
    /// and deaths belong to its end.
    pub fn move_in(
        &mut self,
        delta: f32,
        budget: &CollisionBudget,
        world: &mut impl ParticleWorld,
    ) {
        self.landings.clear();
        self.casts = 0;
        // Lent out while the particles in it are traced; its storage comes back.
        let mut asking = std::mem::take(&mut self.asking);
        let mut chunk = Chunk {
            free: [(0, 0.0); ACCELERATION_BATCH_SIZE],
            filled: 0,
        };
        for index in 0..self.len() {
            // Rounding may leave one born as the frame ends a hair unborn.
            let age = (self.ages[index] + delta).max(0.0);
            self.ages[index] = age;
            match self.flights[index] {
                Flight::Free => self.drift(&mut chunk, index, delta, world),
                Flight::New => {
                    self.flights[index] = Flight::Free;
                    self.drift(&mut chunk, index, age, world);
                }
                // Colliding particles take no part in a chunk: they move by
                // stretches.
                Flight::Launched | Flight::Flying => {
                    if self.is_traced(index) {
                        self.place(index, &*world);
                    } else {
                        asking.push(Asking::of(index));
                    }
                }
                Flight::Resting => {}
            }
        }
        let kept = self.trace(&mut asking, budget, world);
        for asked in &asking[..kept] {
            self.place(asked.index, &*world);
        }
        for asked in &asking[kept..] {
            let flown = self.let_go(asked.index, delta);
            self.drift(&mut chunk, asked.index, flown, world);
        }
        self.finish(&mut chunk, world);
        asking.clear();
        self.asking = asking;
    }

    /// Move one free particle by `step` seconds, with the chunk it fills.
    fn drift(
        &mut self,
        chunk: &mut Chunk,
        index: usize,
        step: f32,
        world: &mut impl ParticleWorld,
    ) {
        chunk.free[chunk.filled] = (index, step);
        chunk.filled += 1;
        if chunk.filled == ACCELERATION_BATCH_SIZE {
            self.finish(chunk, world);
        }
    }

    /// Move the free particles of one chunk, each by its own step.
    fn finish(&mut self, chunk: &mut Chunk, world: &mut impl ParticleWorld) {
        let filled = std::mem::take(&mut chunk.filled);
        let free = &chunk.free[..filled];
        if free.is_empty() {
            return;
        }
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
