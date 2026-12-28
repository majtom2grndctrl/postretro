//! What a hit struck and where flying debris lands, for presentation alone.
//!
//! Every query here asks [`StopRule::Shots`]: a fence that lets a shot through
//! is never what the shot hit, and debris passes it as the shot did.
// See: context/lib/entity_model.md §8

use glam::Vec3;
use parry3d::math::Pose;
use parry3d::query::Ray;
use postretro_foundation::MoverContact;

use super::moving::{CombinedCollisionWorld, MoverCollider, cast_ray_movers_with};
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
    /// The texture hit, as [`CollisionWorld::texture_name`] takes it, static
    /// or on a mover. `None` on the sky.
    pub texture: Option<u16>,
    /// The mover hit; `None` on static geometry.
    pub mover: Option<u32>,
    /// Whether a particle can stay here. Nothing rests on the sky, nor on a
    /// mover, which may leave it hanging.
    pub holds: bool,
}

/// The first surface between `from` and `to`, both ends included, static or on
/// a mover at its pose. Where the two lie flush, the static one.
pub fn cast_particle(
    world: &CombinedCollisionWorld<'_>,
    from: Vec3,
    to: Vec3,
) -> Option<ParticleHit> {
    let path = to - from;
    let length = path.length();
    if !length.is_finite() || length <= f32::EPSILON {
        return None;
    }
    let direction = path / length;
    let surfaces = &world.static_world.surfaces;
    let fixed =
        cast_ray_parry(world.static_world, from, direction, length, StopRule::Shots).map(|hit| {
            ParticleHit {
                distance: hit.time_of_impact,
                normal: hit.normal,
                texture: surfaces.texture_of(hit.subshape),
                mover: None,
                holds: !surfaces.is_sky(hit.subshape),
            }
        });
    // A mover past what is already hit cannot be met.
    let reach = fixed.map_or(length, |hit| hit.distance);
    let moving = cast_ray_movers_with::<true>(
        world.movers,
        world.poses,
        from,
        direction,
        reach,
        StopRule::Shots,
    )
    .filter(|hit| fixed.is_none() || hit.time_of_impact < reach)
    .map(|hit| ParticleHit {
        distance: hit.time_of_impact,
        normal: hit.normal,
        texture: hit
            .mover_id
            .and_then(|id| mover_named(world.movers, id))
            .zip(hit.mover_triangle)
            .and_then(|(mover, triangle)| mover.texture_of(triangle)),
        mover: hit.mover_id,
        holds: false,
    });
    moving.or(fixed)
}

fn mover_named(movers: &[MoverCollider], mover_id: u32) -> Option<&MoverCollider> {
    movers.iter().find(|mover| mover.mover_id == mover_id)
}

/// A line down onto the surface a contact lies on.
pub(super) struct ContactLine {
    pub(super) origin: Vec3,
    pub(super) direction: Vec3,
    pub(super) reach: f32,
}

impl ContactLine {
    /// `radius` is the shot's own: a projectile's contact is its centre, one
    /// radius off the surface. `None` where the contact has no normal.
    pub(super) fn onto(point: Vec3, radius: f32, normal: Vec3) -> Option<Self> {
        let normal = normal.try_normalize()?;
        Some(Self {
            origin: point + normal * CONTACT_PROBE,
            direction: -normal,
            reach: CONTACT_PROBE + radius.max(0.0) + CONTACT_REACH,
        })
    }
}

/// The texture under a contact at `point` on a static surface facing `normal`,
/// as [`CollisionWorld::texture_name`] takes it. `radius` is the shot's own.
/// `None` where nothing is there, it wears no texture, it is the sky, or the
/// contact has no normal.
pub fn contact_texture(
    world: &CollisionWorld,
    point: Vec3,
    radius: f32,
    normal: Vec3,
) -> Option<u16> {
    let line = ContactLine::onto(point, radius, normal)?;
    let hit = cast_ray_parry(
        world,
        line.origin,
        line.direction,
        line.reach,
        StopRule::Shots,
    )?;
    world.surfaces.texture_of(hit.subshape)
}

/// [`contact_texture`] on a mover's face. The contact is in the mover's own
/// space, where the mover stands still, so no pose is needed. `None` for a
/// mover that is not one of `movers` too.
pub fn mover_contact_texture(
    movers: &[MoverCollider],
    contact: &MoverContact,
    radius: f32,
) -> Option<u16> {
    let mover = mover_named(movers, contact.mover_id)?;
    let line = ContactLine::onto(contact.point, radius, contact.normal)?;
    let ray = Ray::new(line.origin, line.direction);
    let hit = mover.cast_ray(&Pose::IDENTITY, &ray, line.reach, StopRule::Shots)?;
    mover.texture_of(hit.subshape)
}

#[cfg(test)]
#[path = "particle_queries_tests.rs"]
mod tests;
