//! What a hit struck and where flying debris lands, for presentation alone.
//!
//! Both ask [`StopRule::Shots`]: a fence that lets a shot through is never what
//! the shot hit, and debris passes it as the shot did.
// See: context/lib/entity_model.md §8

use glam::Vec3;

use super::{CollisionWorld, StopRule, cast_ray_parry};

/// How far off a contact the surface query starts, along its normal.
const CONTACT_PROBE: f32 = 1.0e-2;

/// How far past a contact the surface query looks: a contact carries float
/// error from its flight, and one that crossed the network carries more.
const CONTACT_REACH: f32 = 2.0e-2;

/// Where a particle's path meets the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleHit {
    /// Metres along the cast.
    pub distance: f32,
    pub normal: Vec3,
    /// The texture hit, as [`CollisionWorld::texture_name`] takes it.
    pub texture: Option<u16>,
    /// Whether a particle can stay here. Nothing rests on the sky.
    pub holds: bool,
}

/// The first surface between `from` and `to`, both ends included.
pub fn cast_particle(world: &CollisionWorld, from: Vec3, to: Vec3) -> Option<ParticleHit> {
    let path = to - from;
    let length = path.length();
    if !length.is_finite() || length <= f32::EPSILON {
        return None;
    }
    let hit = cast_ray_parry(world, from, path / length, length, StopRule::Shots)?;
    Some(ParticleHit {
        distance: hit.time_of_impact,
        normal: hit.normal,
        texture: world.surfaces.texture_of(hit.subshape),
        holds: !world.surfaces.is_sky(hit.subshape),
    })
}

/// The texture under a contact at `point` on a static surface facing `normal`.
/// `radius` is the shot's own: a projectile's contact is its centre, one radius
/// off the surface. `None` where nothing is there, it wears no texture, or the
/// contact has no normal.
pub fn contact_texture(
    world: &CollisionWorld,
    point: Vec3,
    radius: f32,
    normal: Vec3,
) -> Option<u16> {
    let normal = normal.try_normalize()?;
    let reach = CONTACT_PROBE + radius.max(0.0) + CONTACT_REACH;
    let hit = cast_ray_parry(
        world,
        point + normal * CONTACT_PROBE,
        -normal,
        reach,
        StopRule::Shots,
    )?;
    world.surfaces.texture_of(hit.subshape)
}

#[cfg(test)]
#[path = "particle_queries_tests.rs"]
mod tests;
