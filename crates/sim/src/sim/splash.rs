// Caller-agnostic radial damage query and impact-composed splash emission.
// See: context/lib/entity_model.md §7

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry, LiveFriendlyFire};
use postretro_foundation::SplashDescriptor;
use postretro_render_data::cone_frustum::Aabb;

use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::scripting_systems::health::splash_damage_eligible;
use crate::scripting_systems::hit_zones::{HitZoneStore, damageable_volume};
use crate::scripting_systems::hittable_lookup::for_each_hittable_near;
use crate::sim::allegiance::{AllegianceStamp, allegiance_gate};
use crate::sim::weapon_stage::apply_authorized_splash_impact_damage;
use crate::weapon::{ActivationOutcome, DamagePayload, WeaponImpact};

/// A live damageable entity whose broad-phase volume intersects a sphere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SphereEntity {
    pub(crate) entity: EntityId,
    /// Nearest point on the candidate's damageable volume, used as the
    /// occlusion segment endpoint.
    pub(crate) nearest_point: Vec3,
    pub(crate) distance: f32,
}

// Keep this aligned with `line_of_sight_combined`'s zero-length guard. A
// blast center inside (or effectively on) a damageable volume has no segment
// to test, and the sight query deliberately reports such a segment as false.
// Splash treats it as clear so direct and point-blank targets cannot
// self-occlude.
const ZERO_LENGTH_OCCLUSION_EPSILON: f32 = 1.0e-5;

/// Return every live, non-excluded damageable entity whose broad-phase volume
/// intersects the sphere at `center`. `occlusion_origin` affects only the
/// sightline; it never changes the overlap sphere, falloff center,
/// or returned nearest-point distance.
///
/// When `occlude` is present, surfaces that stop shots, static or on a mover
/// at its pose, remove candidates hidden from the blast center. Entities never
/// occlude.
pub(crate) fn entities_in_sphere(
    registry: &EntityRegistry,
    hit_zone_store: &HitZoneStore,
    center: Vec3,
    radius: f32,
    exclude: impl Fn(EntityId) -> bool,
    occlude: Option<&CombinedCollisionWorld<'_>>,
    occlusion_origin: Vec3,
) -> Vec<SphereEntity> {
    if !center.is_finite() || !radius.is_finite() || radius <= 0.0 || !occlusion_origin.is_finite()
    {
        return Vec::new();
    }

    let mut entities = Vec::new();
    let (min, max) = (center - radius, center + radius);
    for_each_hittable_near(registry, hit_zone_store, min, max, |entity, volume| {
        if exclude(entity) || !splash_damage_eligible(registry, entity) {
            return;
        }
        let nearest_point = closest_point_on_aabb(center, volume);
        let distance = center.distance(nearest_point);
        if distance <= radius {
            let occluded = occlude.is_some_and(|world| {
                distance > ZERO_LENGTH_OCCLUSION_EPSILON
                    && !line_of_sight_combined(
                        occlusion_origin,
                        nearest_point,
                        world,
                        StopRule::Shots,
                    )
            });
            if occluded {
                return;
            }
            entities.push(SphereEntity {
                entity,
                nearest_point,
                distance,
            });
        }
    });
    // The lookup has no order of its own; damage lands in slot order.
    entities.sort_unstable_by_key(|hit| hit.entity.slot_index());
    entities
}

/// Closest point on a world-aligned AABB to `point`.
pub(crate) fn closest_point_on_aabb(point: Vec3, aabb: Aabb) -> Vec3 {
    point.clamp(aabb.min, aabb.max)
}

/// Linear radial-damage interpolation from full center damage to the authored
/// edge floor. Inputs are descriptor-validated at load; invalid inputs yield
/// no dispatch defensively for directly-constructed runtime components.
pub(crate) fn splash_damage_amount(
    damage: f32,
    radius: f32,
    min_fraction: f32,
    distance: f32,
) -> f32 {
    if !damage.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || !min_fraction.is_finite()
        || !(0.0..=1.0).contains(&min_fraction)
        || !distance.is_finite()
    {
        return 0.0;
    }
    let progress = (distance / radius).clamp(0.0, 1.0);
    damage * (1.0 + (min_fraction - 1.0) * progress)
}

/// Apply one complete blast through the ordinary weapon-impact damage
/// chokepoint. Candidate collection happens before any damage so one target's
/// health change cannot alter the membership or falloff of another target in
/// the same blast. `occlusion_origin` may differ from `center` solely to start
/// the sightline clear of a contacted surface, or out of an enclosing mover.
/// `credit_owner` false (a trap's shot) leaves every hit attackerless while
/// `owner_pawn` still governs self-damage; a credited owner's faction is read
/// now. Returns whether at least one target received a damage or knockback
/// dispatch. A receiver its friendly-fire row pushes but does not damage
/// counts; one the row leaves nothing to land on, at this distance, does not.
#[allow(clippy::too_many_arguments)]
pub fn emit_splash_damage(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    hit_zone_store: &HitZoneStore,
    collision_world: &CombinedCollisionWorld<'_>,
    center: Vec3,
    occlusion_origin: Vec3,
    splash: &SplashDescriptor,
    damage: f32,
    owner_weapon: EntityId,
    owner_pawn: EntityId,
    credit_owner: bool,
    credit_source: String,
    damage_type: Option<u16>,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) -> bool {
    let stamp = credit_owner
        .then(|| AllegianceStamp::current(registry, owner_pawn))
        .flatten();
    emit_shot_splash_damage(
        registry,
        friendly_fire,
        hit_zone_store,
        collision_world,
        center,
        occlusion_origin,
        splash,
        damage,
        owner_weapon,
        owner_pawn,
        None,
        credit_owner,
        stamp,
        credit_source,
        damage_type,
        on_impact,
        &mut |_, _| {},
    )
}

/// [`emit_splash_damage`] for a shot's blast: `owner_life` is its firer's
/// life counter when it was fired, so a blast from before a respawn touches
/// no NPC's meter or attacker ledger, and `stamp` its allegiance frozen at
/// fire, which holds after its firer left (`None` for a trap's shot).
/// `on_damaged` hears each receiver the health chokepoint took the blast as
/// damage on, before impact policies run.
#[allow(clippy::too_many_arguments)]
pub fn emit_shot_splash_damage(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    hit_zone_store: &HitZoneStore,
    collision_world: &CombinedCollisionWorld<'_>,
    center: Vec3,
    occlusion_origin: Vec3,
    splash: &SplashDescriptor,
    damage: f32,
    owner_weapon: EntityId,
    owner_pawn: EntityId,
    owner_life: Option<u32>,
    credit_owner: bool,
    stamp: Option<AllegianceStamp>,
    credit_source: String,
    damage_type: Option<u16>,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
    on_damaged: &mut impl FnMut(&EntityRegistry, EntityId),
) -> bool {
    let targets = entities_in_sphere(
        registry,
        hit_zone_store,
        center,
        splash.radius,
        |entity| {
            entity == owner_pawn
                && !splash.self_damage
                && splash
                    .knockback
                    .as_ref()
                    .is_none_or(|push| push.self_scale == 0.0)
        },
        Some(collision_world),
        occlusion_origin,
    );
    let attacker = (credit_owner && registry.exists(owner_pawn)).then_some(owner_pawn);
    let mut dispatched = false;

    for target in targets {
        // A protected receiver is skipped before it can count toward the
        // blast's drain, so a blast holding only protected bodies runs none.
        let verdict = allegiance_gate(registry, friendly_fire, stamp, target.entity, damage_type);
        if verdict.is_reduced_to_nothing() {
            continue;
        }
        let amount = if target.entity == owner_pawn && !splash.self_damage {
            0.0
        } else {
            splash_damage_amount(damage, splash.radius, splash.min_fraction, target.distance)
        };
        let impulse = splash.knockback.as_ref().map_or(Vec3::ZERO, |push| {
            let speed = splash_damage_amount(
                push.speed,
                splash.radius,
                push.min_fraction,
                target.distance,
            );
            let scale = if target.entity == owner_pawn {
                push.self_scale
            } else {
                1.0
            };
            // The nearest volume point gives falloff, but its center gives a
            // stable outward direction even when the blast is inside the box.
            let direction = damageable_volume(registry, hit_zone_store, target.entity)
                .map_or(Vec3::Y, |volume| (volume.min + volume.max) * 0.5 - center);
            postretro_foundation::knockback_impulse(speed, push.upward_bias, direction) * scale
        });
        // A receiver counts toward the blast only if its row lets something
        // land: a push, damage, or a dispatch-only hit.
        let lands =
            amount.is_finite() && amount > 0.0 && (verdict.damage_scale > 0.0 || verdict.registers);
        if !lands && impulse * verdict.knockback_scale == Vec3::ZERO {
            continue;
        }
        let impact = WeaponImpact {
            point: center,
            normal: Vec3::Y,
            direction: Vec3::ZERO,
            target: Some(target.entity),
            zone: None,
            outcome: ActivationOutcome::Hit(DamagePayload {
                amount,
                impulse,
                damage_type,
            }),
        };
        if apply_authorized_splash_impact_damage(
            registry,
            verdict,
            stamp,
            owner_weapon,
            attacker,
            owner_life,
            &impact,
            credit_source.clone(),
            amount,
        ) {
            on_damaged(registry, target.entity);
        }
        dispatched = true;
    }

    // Impact-policy evaluation is intentionally a single post-blast drain: a
    // policy observes every health result from this blast before it runs.
    if dispatched {
        on_impact(registry);
    }
    dispatched
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::CollisionWorld;
    use glam::Vec3;
    use postretro_entities::Transform;
    use postretro_entities::components::health::{HealthComponent, Hitbox};

    fn spawn_target(registry: &mut EntityRegistry, position: Vec3, half_extents: Vec3) -> EntityId {
        let target = registry.spawn(Transform {
            position,
            ..Transform::default()
        });
        registry
            .set_component(
                target,
                HealthComponent {
                    max: 100.0,
                    current: 100.0,
                    hitbox: Some(Hitbox {
                        half_extents,
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .expect("target health attaches");
        target
    }

    fn wall_at_x(x: f32) -> CollisionWorld {
        let points = vec![
            Vec3::new(x, -1.0, -1.0),
            Vec3::new(x, 1.0, -1.0),
            Vec3::new(x, 1.0, 1.0),
            Vec3::new(x, -1.0, 1.0),
        ];
        CollisionWorld::from_triangles_for_test(points, vec![[0, 1, 2], [0, 2, 3]])
    }

    #[test]
    fn entities_in_sphere_enumerates_intersecting_live_damageable_volumes() {
        let mut registry = EntityRegistry::new();
        let enclosing = spawn_target(&mut registry, Vec3::ZERO, Vec3::splat(0.25));
        let edge = spawn_target(&mut registry, Vec3::new(5.25, 0.0, 0.0), Vec3::splat(0.25));
        let outside = spawn_target(&mut registry, Vec3::new(5.26, 0.0, 0.0), Vec3::splat(0.25));
        let zones = HitZoneStore::new();

        let hits = entities_in_sphere(
            &registry,
            &zones,
            Vec3::ZERO,
            5.0,
            |_| false,
            None,
            Vec3::ZERO,
        );
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .any(|hit| hit.entity == enclosing && hit.distance <= 1.0e-6)
        );
        assert!(
            hits.iter()
                .any(|hit| hit.entity == edge && (hit.distance - 5.0).abs() <= 1.0e-6)
        );
        assert!(!hits.iter().any(|hit| hit.entity == outside));

        let empty = entities_in_sphere(
            &registry,
            &zones,
            Vec3::new(50.0, 0.0, 0.0),
            1.0,
            |_| false,
            None,
            Vec3::new(50.0, 0.0, 0.0),
        );
        assert!(empty.is_empty());
    }

    #[test]
    fn splash_damage_amount_interpolates_center_midpoint_and_edge() {
        assert!((splash_damage_amount(100.0, 10.0, 0.2, 0.0) - 100.0).abs() <= 1.0e-5);
        assert!((splash_damage_amount(100.0, 10.0, 0.2, 5.0) - 60.0).abs() <= 1.0e-5);
        assert!((splash_damage_amount(100.0, 10.0, 0.2, 10.0) - 20.0).abs() <= 1.0e-5);
    }

    // Regression: directly constructed splash components could produce negative or amplified edge damage.
    #[test]
    fn splash_damage_amount_rejects_out_of_range_min_fraction() {
        assert!(splash_damage_amount(100.0, 10.0, -0.1, 10.0).abs() <= 1.0e-6);
        assert!(splash_damage_amount(100.0, 10.0, 1.1, 10.0).abs() <= 1.0e-6);
    }

    #[test]
    fn splash_emitter_routes_each_nonzero_target_through_credit_and_one_post_blast_drain() {
        let mut registry = EntityRegistry::new();
        let owner = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let center = spawn_target(&mut registry, Vec3::ZERO, Vec3::splat(0.25));
        let midpoint = spawn_target(&mut registry, Vec3::new(2.75, 0.0, 0.0), Vec3::splat(0.25));
        let edge = spawn_target(&mut registry, Vec3::new(5.25, 0.0, 0.0), Vec3::splat(0.25));
        let splash = SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: true,
        };
        let zones = HitZoneStore::new();
        let world = CollisionWorld::default();
        let mut drains = 0;

        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &zones,
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            100.0,
            weapon,
            owner,
            true,
            "weapon.splash-test".to_string(),
            None,
            &mut |_| drains += 1,
        );

        assert_eq!(drains, 1);
        for (target, expected_damage) in [(center, 100.0), (midpoint, 50.0)] {
            let health = registry
                .get_component::<HealthComponent>(target)
                .expect("target remains live");
            assert!((health.current - (100.0 - expected_damage)).abs() <= 1.0e-6);
            let entry = health
                .contributor_ledger
                .entries()
                .first()
                .expect("damage uses the contributor ledger chokepoint");
            assert_eq!(entry.source_id, "weapon.splash-test");
            assert_eq!(entry.last_weapon, Some(weapon));
            assert_eq!(entry.last_attacker, Some(owner));
            assert_eq!(entry.hit_count, 1);
        }
        let edge_health = registry
            .get_component::<HealthComponent>(edge)
            .expect("edge target remains live");
        assert!((edge_health.current - 100.0).abs() <= 1.0e-6);
        assert!(edge_health.contributor_ledger.entries().is_empty());
    }

    #[test]
    fn splash_occlusion_spares_wall_hidden_target_but_hits_clear_target_at_equal_distance() {
        let mut registry = EntityRegistry::new();
        let owner = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let hidden = spawn_target(&mut registry, Vec3::new(4.0, 0.0, 0.0), Vec3::splat(0.25));
        let clear = spawn_target(&mut registry, Vec3::new(0.0, 0.0, 4.0), Vec3::splat(0.25));
        let splash = SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: true,
        };
        let zones = HitZoneStore::new();
        let world = wall_at_x(2.0);
        let mut ignore_impact = |_: &mut EntityRegistry| {};

        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &zones,
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            100.0,
            weapon,
            owner,
            true,
            "weapon.splash-test".to_string(),
            None,
            &mut ignore_impact,
        );

        let hidden_health = registry
            .get_component::<HealthComponent>(hidden)
            .expect("hidden target remains live");
        let clear_health = registry
            .get_component::<HealthComponent>(clear)
            .expect("clear target remains live");
        assert!(
            (hidden_health.current - 100.0).abs() <= 1.0e-6,
            "the wall blocks splash"
        );
        assert!(
            (clear_health.current - 75.0).abs() <= 1.0e-6,
            "the clear target is at the same 3.75m nearest-point distance"
        );
    }

    #[test]
    fn splash_occlusion_keeps_enclosing_zero_length_target_clear() {
        let mut registry = EntityRegistry::new();
        let owner = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let enclosing = spawn_target(&mut registry, Vec3::ZERO, Vec3::splat(0.25));
        let splash = SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: true,
        };
        let zones = HitZoneStore::new();
        let world = wall_at_x(1.0);
        let mut ignore_impact = |_: &mut EntityRegistry| {};

        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &zones,
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            100.0,
            weapon,
            owner,
            true,
            "weapon.splash-test".to_string(),
            None,
            &mut ignore_impact,
        );

        let health = registry
            .get_component::<HealthComponent>(enclosing)
            .expect("enclosing target remains live");
        assert!(
            health.current.abs() <= 1.0e-6,
            "zero-length splash is clear and full damage"
        );
    }

    fn health_after_owner_splash(self_damage: bool) -> (f32, f32) {
        let mut registry = EntityRegistry::new();
        let owner = spawn_target(&mut registry, Vec3::new(2.75, 0.0, 0.0), Vec3::splat(0.25));
        let weapon = registry.spawn(Transform::default());
        let other = spawn_target(&mut registry, Vec3::new(0.0, 0.0, 2.75), Vec3::splat(0.25));
        let splash = SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.0,
            self_damage,
        };
        let zones = HitZoneStore::new();
        let world = CollisionWorld::default();
        let mut ignore_impact = |_: &mut EntityRegistry| {};

        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &zones,
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &world,
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            100.0,
            weapon,
            owner,
            true,
            "weapon.splash-test".to_string(),
            None,
            &mut ignore_impact,
        );

        let owner_health = registry
            .get_component::<HealthComponent>(owner)
            .expect("owner remains live")
            .current;
        let other_health = registry
            .get_component::<HealthComponent>(other)
            .expect("other target remains live")
            .current;
        (owner_health, other_health)
    }

    #[test]
    fn splash_self_damage_policy_includes_owner_only_when_enabled() {
        let (enabled_owner, enabled_other) = health_after_owner_splash(true);
        let (disabled_owner, disabled_other) = health_after_owner_splash(false);

        assert!((enabled_owner - 50.0).abs() <= 1.0e-6);
        assert!((enabled_other - 50.0).abs() <= 1.0e-6);
        assert!(
            (disabled_owner - 100.0).abs() <= 1.0e-6,
            "selfDamage false excludes only the owner"
        );
        assert!((disabled_other - 50.0).abs() <= 1.0e-6);
    }

    fn push_config() -> postretro_foundation::SplashKnockbackDescriptor {
        postretro_foundation::SplashKnockbackDescriptor {
            speed: 16.0,
            upward_bias: 0.0,
            min_fraction: 0.25,
            self_scale: 1.0,
        }
    }

    #[test]
    fn splash_launches_owner_without_self_damage_and_uses_independent_force_falloff() {
        use postretro_foundation::PlayerMovementComponent;
        let mut registry = EntityRegistry::new();
        let owner = spawn_target(&mut registry, Vec3::new(0.0, 2.75, 0.0), Vec3::splat(0.25));
        let edge = spawn_target(&mut registry, Vec3::new(5.25, 0.0, 0.0), Vec3::splat(0.25));
        for target in [owner, edge] {
            registry
                .set_component(target, crate::sim::tests::trigger_movement())
                .unwrap();
        }
        let weapon = registry.spawn(Transform::default());
        let splash = SplashDescriptor {
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: false,
            knockback: Some(push_config()),
        };
        let mut drains = 0;
        assert!(emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &HitZoneStore::new(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &CollisionWorld::default(),
                crate::collision::MovingBody::Nobody
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            100.0,
            weapon,
            owner,
            true,
            "test.rocket".into(),
            None,
            &mut |_| drains += 1,
        ));
        assert_eq!(drains, 1);
        for target in [owner, edge] {
            let health = registry.get_component::<HealthComponent>(target).unwrap();
            assert!((health.current - 100.0).abs() < 1.0e-5);
            assert!(health.contributor_ledger.entries().is_empty());
        }
        let owner_motion = registry
            .get_component::<PlayerMovementComponent>(owner)
            .unwrap();
        assert!((owner_motion.velocity.y - 10.0).abs() < 1.0e-5);
        assert!(!owner_motion.is_grounded());
        let edge_motion = registry
            .get_component::<PlayerMovementComponent>(edge)
            .unwrap();
        assert!((edge_motion.velocity.x - 4.0).abs() < 1.0e-5);
    }

    #[test]
    fn harmless_blast_pushes_clear_enemy_but_not_wall_hidden_enemy() {
        use postretro_entities::components::agent::AgentComponent;
        let mut registry = EntityRegistry::new();
        let owner = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let hidden = spawn_target(&mut registry, Vec3::new(4.0, 0.0, 0.0), Vec3::splat(0.25));
        let clear = spawn_target(&mut registry, Vec3::new(0.0, 0.0, 4.0), Vec3::splat(0.25));
        for target in [hidden, clear] {
            registry
                .set_component(target, AgentComponent::new(0.25, 1.0, 0.2, 3.0))
                .unwrap();
        }
        let splash = SplashDescriptor {
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: false,
            knockback: Some(push_config()),
        };
        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &HitZoneStore::new(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &wall_at_x(2.0),
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            0.0,
            weapon,
            owner,
            true,
            "test.concussion".into(),
            None,
            &mut |_| {},
        );
        assert!(
            registry
                .get_component::<AgentComponent>(hidden)
                .unwrap()
                .velocity
                .length()
                < 1.0e-5
        );
        assert!(
            registry
                .get_component::<AgentComponent>(clear)
                .unwrap()
                .velocity
                .z
                > 1.0
        );
        assert!(
            (registry
                .get_component::<HealthComponent>(clear)
                .unwrap()
                .current
                - 100.0)
                .abs()
                < 1.0e-5
        );
    }

    #[test]
    fn splash_self_scale_zero_keeps_self_damage_but_disables_self_push() {
        use postretro_foundation::PlayerMovementComponent;
        let mut registry = EntityRegistry::new();
        let owner = spawn_target(&mut registry, Vec3::ZERO, Vec3::splat(0.25));
        registry
            .set_component(owner, crate::sim::tests::trigger_movement())
            .unwrap();
        let weapon = registry.spawn(Transform::default());
        let splash = SplashDescriptor {
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: true,
            knockback: Some(postretro_foundation::SplashKnockbackDescriptor {
                self_scale: 0.0,
                ..push_config()
            }),
        };
        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &HitZoneStore::new(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &CollisionWorld::default(),
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            10.0,
            weapon,
            owner,
            true,
            "test.self".into(),
            None,
            &mut |_| {},
        );
        assert!(
            (registry
                .get_component::<HealthComponent>(owner)
                .unwrap()
                .current
                - 90.0)
                .abs()
                < 1.0e-5
        );
        assert!(
            registry
                .get_component::<PlayerMovementComponent>(owner)
                .unwrap()
                .velocity
                .length()
                < 1.0e-5
        );
    }

    #[test]
    fn splash_deals_its_shots_damage_type() {
        let mut registry = EntityRegistry::new();
        registry.set_defense_vocabulary(std::sync::Arc::new(
            postretro_foundation::defense::DefenseVocabulary {
                layers: Vec::new(),
                damage_types: vec![postretro_foundation::defense::DamageTypeDeclaration {
                    name: "heavy".to_string(),
                    matrix: std::collections::BTreeMap::from([(
                        "health".to_string(),
                        postretro_foundation::defense::PoolMultiplier::Scale(2.0),
                    )]),
                }],
                default_damage_type: None,
                statuses: Vec::new(),
            },
        ));
        let owner = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let center = spawn_target(&mut registry, Vec3::ZERO, Vec3::splat(0.25));
        let splash = SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: true,
        };
        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &HitZoneStore::new(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &CollisionWorld::default(),
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            10.0,
            weapon,
            owner,
            true,
            "weapon.typed-splash".to_string(),
            Some(0),
            &mut |_| {},
        );
        let health = registry.get_component::<HealthComponent>(center).unwrap();
        assert!(
            (health.current - 80.0).abs() <= 1.0e-6,
            "heavy splash is ×2"
        );
        assert_eq!(registry.take_impact_dispatches()[0].damage_type, Some(0));
    }

    // A typed splash drains a shield by its type's matrix entry for that
    // layer, before health.
    #[test]
    fn splash_drains_a_shield_by_its_shots_damage_type() {
        use postretro_entities::components::defense_layers::{
            DefenseLayer, DefenseLayersComponent,
        };
        use postretro_foundation::defense::{
            DamageTypeDeclaration, DefenseVocabulary, PoolMultiplier,
        };
        let mut registry = EntityRegistry::new();
        registry.set_defense_vocabulary(std::sync::Arc::new(DefenseVocabulary {
            layers: vec!["shield".to_string()],
            damage_types: vec![DamageTypeDeclaration {
                name: "explosive".to_string(),
                matrix: std::collections::BTreeMap::from([
                    ("shield".to_string(), PoolMultiplier::Scale(0.75)),
                    ("health".to_string(), PoolMultiplier::Scale(1.25)),
                ]),
            }],
            default_damage_type: None,
            statuses: Vec::new(),
        }));
        let owner = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let center = spawn_target(&mut registry, Vec3::ZERO, Vec3::splat(0.25));
        registry
            .set_component(
                center,
                DefenseLayersComponent {
                    descriptor: None,
                    layers: vec![DefenseLayer {
                        name: "shield".to_string(),
                        value: 30.0,
                        capacity: 30.0,
                        recharge_delay_ms: 3_000.0,
                        recharge_rate: 0.0,
                        resist: Vec::new(),
                        refill: Default::default(),
                    }],
                    health_resist: Vec::new(),
                    last_hit_tick: None,
                },
            )
            .unwrap();
        let splash = SplashDescriptor {
            knockback: None,
            radius: 5.0,
            min_fraction: 0.0,
            self_damage: true,
        };
        emit_splash_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            &HitZoneStore::new(),
            &crate::collision::moving::CombinedCollisionWorld::static_only(
                &CollisionWorld::default(),
                crate::collision::MovingBody::Nobody,
            ),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            20.0,
            weapon,
            owner,
            true,
            "weapon.typed-splash".to_string(),
            Some(0),
            &mut |_| {},
        );
        let shield = registry
            .get_component::<DefenseLayersComponent>(center)
            .unwrap()
            .layers[0]
            .value;
        assert!(
            (shield - 15.0).abs() <= 1.0e-5,
            "explosive is ×0.75 on the shield: {shield}"
        );
        let health = registry.get_component::<HealthComponent>(center).unwrap();
        assert_eq!(health.current, 100.0, "the shield absorbs the whole blast");
        let dispatch = registry.take_impact_dispatches().remove(0);
        assert_eq!(dispatch.damage_type, Some(0));
        assert!((dispatch.absorbed - 15.0).abs() <= 1.0e-5);
        assert!(!dispatch.broke);
    }
}
