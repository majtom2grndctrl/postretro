// Weapon impact effect, routed through one spawn chokepoint.
// See: context/lib/entity_model.md §5

use std::sync::Arc;

use glam::Vec3;
use postretro_entities::FalloffKind;
use postretro_entities::components::light::{LightAnimation, LightComponent, LightKind};
use postretro_entities::reactions::emitter::{ContactHit, ImpactContact};
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::{
    ImpactParticleRequest, ImpactShot, ImpactTarget, ProjectileImpactLight,
};
use postretro_physics::collision::moving::CombinedCollisionWorld;
use postretro_physics::collision::struck_mover::struck_mover;

use crate::impact_effects;

mod level_surfaces;
mod pick;
#[cfg(test)]
mod test_content;
mod throw;

pub use level_surfaces::LevelSurfaces;
pub use throw::{ImpactEffects, drain_impact_effects};

/// What the shot behind a burst says of it. A producer leaves out what it does
/// not know.
#[derive(Clone, Copy, Default)]
pub struct BurstSource<'a> {
    /// The firing weapon's canonical name.
    pub weapon: Option<&'a str>,
    /// The type the shot deals, the mod's default included.
    pub damage_type: Option<&'a Arc<str>>,
    /// The world the contact was found in, each mover where it stood then.
    pub world: Option<&'a CombinedCollisionWorld<'a>>,
    /// Seconds this contact is older than one found on this machine now.
    pub late_secs: f32,
}

/// Spawn one contact's impact burst: the one route from a hit to the particles
/// it throws. The contact's names and direction are already frozen on it.
pub fn spawn_impact_effect_at(
    registry: &mut EntityRegistry,
    contact: &ImpactContact,
    source: &BurstSource<'_>,
) {
    let target = match (contact.hit, &contact.body) {
        (ContactHit::World, _) => ImpactTarget::World,
        (_, Some(name)) => ImpactTarget::Body(Arc::clone(name)),
        (_, None) => ImpactTarget::UnknownBody,
    };
    let mover = source
        .world
        .filter(|_| target == ImpactTarget::World)
        .and_then(|world| struck_mover(world, contact.point, contact.radius, contact.normal));
    let shot = ImpactShot {
        weapon: source.weapon.map(|name| registry.intern_name(name)),
        damage_type: source.damage_type.cloned(),
    };
    let (tick, order) = registry.next_throw_stamp();
    registry.push_impact_particle_request(ImpactParticleRequest {
        point: contact.point,
        normal: contact.normal,
        direction: contact.direction,
        radius: contact.radius,
        target,
        mover,
        shot,
        tick,
        order,
        age_secs: registry.hit_age_secs() + source.late_secs,
    });
}

/// Spawn one impact burst per contact of a shot, each along that contact's own
/// normal.
pub fn spawn_impact_effects_for_contacts(
    registry: &mut EntityRegistry,
    contacts: &[ImpactContact],
    source: &BurstSource<'_>,
) {
    for contact in contacts {
        spawn_impact_effect_at(registry, contact, source);
    }
}

/// Materialize the descriptor-owned transient flash beside the ordinary impact
/// particles. The bridge reads non-following light positions from `origin`, so
/// keep it equal to the hit-point Transform instead of relying on the entity pose.
pub fn spawn_projectile_impact_light(
    registry: &mut EntityRegistry,
    point: Vec3,
    config: &ProjectileImpactLight,
) {
    let Some(id) = registry.try_spawn(
        Transform {
            position: point,
            ..Transform::default()
        },
        &[],
    ) else {
        log::warn!("[WeaponImpact] entity registry exhausted; dropping impact flash");
        return;
    };

    let _ = registry.set_component(
        id,
        LightComponent {
            origin: point.to_array(),
            light_type: LightKind::Point,
            intensity: config.intensity,
            color: config.color,
            falloff_model: FalloffKind::Linear,
            falloff_range: config.radius,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            is_dynamic: true,
            animated_slot: None,
            follow_transform: false,
            carrier: None,
            animation: Some(LightAnimation {
                period_ms: config.fade_ms,
                phase: None,
                play_count: Some(1),
                start_active: None,
                brightness: Some(vec![1.0, 0.0]),
                color: None,
                direction: None,
                radius: config
                    .peak_radius
                    .map(|peak_radius| vec![config.radius, peak_radius]),
            }),
            follow_glow: false,
        },
    );
    impact_effects::despawn(registry, id, Some(config.fade_ms));
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::components::light::LightComponent;
    use postretro_entities::registry::ComponentKind;
    use postretro_foundation::ProjectileImpactLight;

    const EPSILON: f32 = 1.0e-5;

    // One shot's facts, and a contact on each kind of target. The producer's
    // age and how late the contact is add up.
    #[test]
    fn a_burst_carries_its_target_its_shot_and_its_moment() {
        let mut registry = EntityRegistry::new();
        let tick = registry.advance_host_tick();
        registry.set_hit_age_secs(-0.02);
        let id = registry.spawn(Transform::default());
        let shock: Arc<str> = "shock".into();
        let named = ImpactContact {
            body: Some("grunt".into()),
            direction: Vec3::NEG_Z,
            ..ImpactContact::new(Vec3::X, Vec3::Z, Some(id))
        };
        let contacts = [
            ImpactContact::new(Vec3::ZERO, Vec3::Y, None),
            named,
            ImpactContact::new(Vec3::Y, Vec3::Z, Some(id)),
            ImpactContact {
                hit: ContactHit::AbsentBody(9),
                ..ImpactContact::new(Vec3::Y, Vec3::Z, None)
            },
        ];
        let source = BurstSource {
            weapon: Some("rifle"),
            damage_type: Some(&shock),
            late_secs: 0.05,
            ..BurstSource::default()
        };
        spawn_impact_effects_for_contacts(&mut registry, &contacts, &source);
        let mut requests = Vec::new();
        registry.drain_impact_particle_requests_into(&mut requests);

        let targets: Vec<_> = requests.iter().map(|request| &request.target).collect();
        assert_eq!(
            targets,
            [
                &ImpactTarget::World,
                &ImpactTarget::Body("grunt".into()),
                &ImpactTarget::UnknownBody,
                &ImpactTarget::UnknownBody,
            ]
        );
        assert_eq!(requests[1].direction, Vec3::NEG_Z);
        for (order, request) in requests.iter().enumerate() {
            assert_eq!((request.tick, request.order), (tick, order as u32));
            assert_eq!(request.shot.weapon.as_deref(), Some("rifle"));
            assert_eq!(request.shot.damage_type.as_deref(), Some("shock"));
            assert!((request.age_secs - 0.03).abs() < EPSILON);
        }
    }

    #[test]
    fn impact_flash_without_peak_keeps_its_authored_radius_static() {
        let mut registry = EntityRegistry::new();
        let config = ProjectileImpactLight {
            color: [0.6, 0.9, 1.0],
            intensity: 3.0,
            radius: 4.5,
            peak_radius: None,
            fade_ms: 150.0,
        };

        spawn_projectile_impact_light(&mut registry, Vec3::new(2.0, 3.0, 4.0), &config);

        let flashes = registry
            .iter_with_kind(ComponentKind::Light)
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        let [flash] = flashes.as_slice() else {
            panic!("impact flash creates exactly one point light");
        };
        let light = registry
            .get_component::<LightComponent>(*flash)
            .expect("flash light attaches");
        assert_eq!(light.origin, [2.0, 3.0, 4.0]);
        assert!((light.falloff_range - config.radius).abs() <= f32::EPSILON);
        assert_eq!(light.animation.as_ref().unwrap().radius, None);
    }
}
