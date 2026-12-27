// Chunked frame-time particle integration and expiry.
// See: context/lib/entity_model.md §8.

use postretro_physics::collision::particle_queries::ParticleHit;

use super::flight::accelerate;
use super::*;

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

    /// Advance every particle by one frame's time. The world resolves each
    /// chunk's advanced positions into the equally sized output and must fill
    /// all of it; chunks imply no spatial coherence. Gravity is scaled per
    /// particle, while push is not.
    pub fn step_in(
        &mut self,
        registry: &EntityRegistry,
        delta: f32,
        world: &mut impl ParticleWorld,
    ) {
        // One generational lookup per emitter. Orphans retain the last sample.
        for &index in &self.active_spins {
            let slot = self.spins[index].as_mut().expect("active spin slot");
            if let Ok(emitter) = registry.get_component::<BillboardEmitterComponent>(slot.emitter) {
                slot.rate = emitter.spin_rate;
            }
        }
        // Colliding particles take no part in a chunk: they move by stretches.
        let mut free = [0; ACCELERATION_BATCH_SIZE];
        let mut filled = 0;
        for index in 0..self.len() {
            self.age(index, delta);
            match self.flights[index] {
                Flight::Free => {
                    free[filled] = index;
                    filled += 1;
                    if filled == ACCELERATION_BATCH_SIZE {
                        self.drift(&free, delta, world);
                        filled = 0;
                    }
                }
                Flight::Flying(_) => self.fly(index, world),
                Flight::Resting => {}
            }
        }
        if filled > 0 {
            self.drift(&free[..filled], delta, world);
        }
        // Defer compaction until every chunk has stepped. Removing backwards
        // only moves an already-stepped survivor, never an unqueried particle.
        for index in (0..self.len()).rev() {
            if self.ages[index] >= self.draws[index].lifetime {
                self.remove(index);
            }
        }
    }

    /// Everything about a particle that follows its age alone.
    fn age(&mut self, index: usize, delta: f32) {
        self.ages[index] += delta;
        let draws = self.draws[index];
        let block = self.blocks[self.block_indices[index] as usize]
            .as_ref()
            .expect("live block");
        let normalized_age =
            (self.ages[index] / draws.lifetime.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
        self.sizes[index] = draws.size * eval_curve(&block.size_curve, normalized_age);
        self.opacities[index] = eval_curve(&block.opacity_curve, normalized_age);
        if let Some(slot) = block.spin_slot {
            self.rotations[index] +=
                self.spins[slot].as_ref().expect("live spin slot").rate * delta;
        }
    }

    /// Move one chunk of free particles by the frame's own step.
    fn drift(&mut self, free: &[usize], delta: f32, world: &mut impl ParticleWorld) {
        let mut positions = [Vec3::ZERO; ACCELERATION_BATCH_SIZE];
        let mut accelerations = [(0.0, Vec3::ZERO); ACCELERATION_BATCH_SIZE];
        let positions = &mut positions[..free.len()];
        let accelerations = &mut accelerations[..free.len()];
        for (&index, position) in free.iter().zip(positions.iter_mut()) {
            self.positions[index] += self.velocities[index] * delta;
            *position = self.positions[index];
        }
        world.accelerations(positions, accelerations);
        for (&index, &mut (gravity, push)) in free.iter().zip(accelerations) {
            self.velocities[index] = accelerate(
                self.velocities[index],
                self.draws[index],
                gravity,
                push,
                delta,
            );
        }
    }
}
