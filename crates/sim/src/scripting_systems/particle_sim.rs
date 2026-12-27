// Frame-time presentation particle integration.
// See: context/lib/entity_model.md §8.

use crate::particle_pool::{CollisionBudget, ParticlePool, ParticleWorld};

/// Step newly emitted and surviving particles before this frame's collection, in
/// a world they can hit: those that collide fly only where its
/// casts, as many as the budget allows, let them.
pub fn tick_in(
    pool: &mut ParticlePool,
    delta: f32,
    budget: &CollisionBudget,
    world: &mut impl ParticleWorld,
) {
    pool.step_in(delta, budget, world);
}
