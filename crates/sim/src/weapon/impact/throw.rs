// The drain: every contact raised since the last frame throws what its target,
// its damage type and its weapon pick, and every policy and reaction throws the
// effect it names.
// See: context/lib/entity_model.md §8

use glam::Vec3;
use postretro_entities::{DataRegistry, EntityRegistry};
use postretro_foundation::{
    ImpactParticleRequest, ImpactTarget, NamedThrowRequest, ParticleEffectRegistry, SurfaceId,
};
use postretro_physics::collision::CollisionWorld;
use postretro_physics::collision::moving::{MoverCollider, MoverPoseSource};
use postretro_physics::collision::particle_queries::{contact_texture, mover_contact_texture};

use super::level_surfaces::LevelSurfaces;
use super::pick::pick_effects;
use crate::particle_pool::{EffectThrow, ParticlePool};

/// How far off the surface a throw starts, so nothing starts inside it.
const SURFACE_OFFSET: f32 = 0.03;

/// Set in the order of a weapon's own throw. The target's throw shares its
/// point and its tick, and one effect thrown by both must not draw alike.
const WEAPON_THROW: u32 = 1 << 31;

/// What this peer's own content and level say a hit throws.
#[derive(Clone, Copy)]
pub struct ImpactEffects<'a> {
    /// The declared surfaces, effects, defaults and descriptors.
    pub data: &'a DataRegistry,
    /// Which surface each of the level's textures belongs to.
    pub surfaces: &'a LevelSurfaces,
    pub level: &'a CollisionWorld,
    pub movers: &'a [MoverCollider],
    /// Where the frame draws them, which is where particles meet them.
    pub poses: &'a dyn MoverPoseSource,
}

impl ImpactEffects<'_> {
    /// The surface a contact on the world lies on. A mover's is looked up in
    /// the mover's own space, so where it has moved to since changes nothing.
    fn surface_at(&self, contact: &ImpactParticleRequest) -> Option<SurfaceId> {
        let texture = match &contact.mover {
            Some(struck) => mover_contact_texture(self.movers, struck, contact.radius),
            None => contact_texture(self.level, contact.point, contact.radius, contact.normal),
        };
        self.surfaces.of_texture(texture?)
    }

    /// The point and normal of a contact as its mover is drawn, which may have
    /// moved on since the hit. A throw from the hit's own would start behind a
    /// face that has come forward.
    fn drawn(&self, contact: &ImpactParticleRequest) -> (Vec3, Vec3) {
        let drawn = contact.mover.and_then(|struck| {
            let pose = self.poses.pose(struck.mover_id)?.transform;
            Some((
                pose.position + pose.rotation * struck.point,
                pose.rotation * struck.normal,
            ))
        });
        drawn.unwrap_or((contact.point, contact.normal))
    }
}

/// Throw every contact raised since the last drain, in raise order, then every
/// throw a script named. The caller retains `requests` so warmed frames of hits
/// allocate no request storage.
/// `collection_of` numbers a sprite's collection as the collector does; a layer
/// whose sprite has none throws nothing.
pub fn drain_impact_effects(
    registry: &mut EntityRegistry,
    pool: &mut ParticlePool,
    requests: &mut Vec<ImpactParticleRequest>,
    effects: ImpactEffects<'_>,
    mut collection_of: impl FnMut(&str) -> Option<usize>,
) {
    registry.drain_impact_particle_requests_into(requests);
    for contact in requests.drain(..) {
        let surface = match contact.target {
            ImpactTarget::World => effects.surface_at(&contact),
            ImpactTarget::Body(_) | ImpactTarget::UnknownBody => None,
        };
        let picked = pick_effects(effects.data, &contact.target, surface, &contact.shot);
        let from = effects.drawn(&contact);
        let orders = [contact.order, contact.order | WEAPON_THROW];
        for (name, order) in [picked.target, picked.weapon].into_iter().zip(orders) {
            let Some(name) = name else { continue };
            let throw = NamedThrow {
                effect: name,
                point: contact.point,
                normal: contact.normal,
                direction: contact.direction,
                tick: contact.tick,
                order,
                age_secs: contact.age_secs,
            };
            throw_effect(
                pool,
                &effects.data.particles,
                &throw,
                from,
                &mut collection_of,
            );
        }
    }
    for named in registry.take_named_throws() {
        let throw = NamedThrow::from(&named);
        let from = (throw.point, throw.normal);
        throw_effect(
            pool,
            &effects.data.particles,
            &throw,
            from,
            &mut collection_of,
        );
    }
}

/// One throw of the effect `effect`, whoever asked for it. The fields are a
/// [`NamedThrowRequest`]'s.
struct NamedThrow<'a> {
    effect: &'a str,
    point: Vec3,
    normal: Vec3,
    direction: Vec3,
    tick: u64,
    order: u32,
    age_secs: f32,
}

impl<'a> From<&'a NamedThrowRequest> for NamedThrow<'a> {
    fn from(request: &'a NamedThrowRequest) -> Self {
        Self {
            effect: &request.effect,
            point: request.point,
            normal: request.normal,
            direction: request.direction,
            tick: request.tick,
            order: request.order,
            age_secs: request.age_secs,
        }
    }
}

/// The one route from a hit, a policy or a reaction to the pool. `from` is the
/// point and normal it leaves by, the throw's own unless what it struck has
/// moved. An effect this peer does not have throws nothing, with one warning.
fn throw_effect(
    pool: &mut ParticlePool,
    particles: &ParticleEffectRegistry,
    throw: &NamedThrow<'_>,
    from: (Vec3, Vec3),
    collection_of: &mut impl FnMut(&str) -> Option<usize>,
) {
    let Some(effect) = particles.resolve(throw.effect) else {
        return;
    };
    let off_surface = |(point, normal): (Vec3, Vec3)| {
        let normal = normal.try_normalize();
        (
            point + normal.unwrap_or(Vec3::Y) * SURFACE_OFFSET,
            normal.unwrap_or(Vec3::ZERO),
        )
    };
    let (point, normal) = off_surface((throw.point, throw.normal));
    let (from, way_out) = off_surface(from);
    pool.throw_from(
        &EffectThrow {
            effect,
            point,
            normal,
            // A throw with no normal names no surface to stay before.
            struck: normal != Vec3::ZERO,
            shot: throw.direction.try_normalize(),
            velocity: Vec3::ZERO,
            tick: throw.tick,
            order: throw.order,
            age: throw.age_secs,
        },
        from,
        way_out,
        collection_of,
    );
}

#[cfg(test)]
#[path = "throw_tests.rs"]
mod tests;
