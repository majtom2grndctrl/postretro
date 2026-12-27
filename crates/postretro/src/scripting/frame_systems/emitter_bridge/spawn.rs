// Spawning one particle from an emitter: its direction and the pool call.
// See: context/lib/scripting.md

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::registry::EntityId;
use postretro_sim::particle_pool::{ParticleParameters, ParticlePool};

use super::state::EmitterBridgeState;
use crate::weapon::spread::sample_cone_direction as sample_shared_cone_direction;

/// Spawn one anonymous particle for `parent`. Direction is randomized
/// inside the emitter's `spread` cone around `velocity`; magnitude is
/// preserved.
pub(super) fn spawn_one(
    pool: &mut ParticlePool,
    parameters: &ParticleParameters,
    component: &BillboardEmitterComponent,
    origin: Vec3,
    parent: EntityId,
    state: &mut EmitterBridgeState,
) -> bool {
    let velocity = Vec3::from(component.velocity);
    let speed = velocity.length();
    let dir = if speed > 0.0 {
        let base = velocity / speed;
        sample_cone_direction(base, component.spread, state)
    } else {
        // No bias direction: sample a uniform direction on the unit sphere.
        // `spread` is meaningless without a bias, so we treat the whole sphere
        // as the cone (equivalent to spread = π).
        sample_cone_direction(Vec3::Y, std::f32::consts::PI, state)
    };

    pool.spawn_emitter(parent, parameters, origin, dir * speed, component.spin_rate)
}

/// Preserve the emitter's no-draw degenerate paths, then delegate its
/// pre-drawn uniforms to the shared solid-angle cone sampler.
pub(super) fn sample_cone_direction(
    axis: Vec3,
    spread: f32,
    state: &mut EmitterBridgeState,
) -> Vec3 {
    let normalized_axis = axis.normalize_or_zero();
    if normalized_axis == Vec3::ZERO {
        return Vec3::Y;
    }
    let spread = spread.max(0.0);
    if spread <= f32::EPSILON {
        return normalized_axis;
    }

    sample_shared_cone_direction(axis, spread, state.next_f32(), state.next_f32())
}
