use crate::sim::allegiance::{AllegianceStamp, allegiance_gate};
use crate::weapon;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::health::{
    DamageContext, DamageProducer, HealthComponent, HitFacing, apply_damage_with_context,
};
#[cfg(test)]
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::components::weapon::UNKNOWN_WEAPON_CREDIT_SOURCE;
#[cfg(test)]
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry, FriendlyFireVerdict, LiveFriendlyFire};

#[cfg(test)]
pub(crate) fn apply_weapon_impact_damage(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    attacker: Option<EntityId>,
    impact: &weapon::WeaponImpact,
) {
    let (Some(_), weapon::ActivationOutcome::Hit(payload)) = (impact.target, impact.outcome) else {
        return;
    };
    let Some(weapon_id) = attacker
        .and_then(|pawn| registry.get_component::<Inventory>(pawn).ok())
        .and_then(Inventory::active_wieldable)
    else {
        log::warn!("[Weapon] hitscan impact had no active wieldable; dropping damage");
        return;
    };
    let Ok(component) = registry.get_component::<WeaponComponent>(weapon_id) else {
        log::warn!("[Weapon] active wieldable {weapon_id} has no WeaponComponent; dropping damage");
        return;
    };

    let credit_source = component.effective().credit_source.to_string();
    apply_authorized_weapon_impact_damage(
        registry,
        friendly_fire,
        weapon_id,
        attacker,
        impact,
        credit_source,
        payload.amount,
    );
}

/// Direct (non-splash) impact damage landing on its fire tick, a hitscan
/// hit: the attacker's faction is read now. The dispatch carries
/// `impact.point`, the exact ray or contact point, for presentation anchoring.
/// Returns whether the health chokepoint took the hit as damage, as every
/// variant below does. `friendly_fire` is the table the attacker's row is read
/// from.
pub fn apply_authorized_weapon_impact_damage(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    weapon_id: EntityId,
    attacker: Option<EntityId>,
    impact: &weapon::WeaponImpact,
    credit_source: String,
    damage_amount: f32,
) -> bool {
    let stamp = attacker.and_then(|attacker| AllegianceStamp::current(registry, attacker));
    apply_authorized_shot_impact_damage(
        registry,
        friendly_fire,
        weapon_id,
        attacker,
        None,
        stamp,
        impact,
        credit_source,
        damage_amount,
    )
}

/// Land what one weapon struck this tick, in order: each impact deals its damage
/// and settles its impact policies before the next lands. The caller has thrown
/// their bursts already ([`weapon::WeaponFireEvents::present_contacts`]).
/// `on_damaged` takes each target the health chokepoint took as damaged.
#[allow(clippy::too_many_arguments)] // each hit fact the chokepoint context carries.
pub(in crate::sim) fn land_weapon_impacts(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    weapon_id: EntityId,
    attacker: Option<EntityId>,
    credit_source: &str,
    impacts: &[weapon::WeaponImpact],
    on_impact: &mut impl FnMut(&mut EntityRegistry),
    mut on_damaged: impl FnMut(&EntityRegistry, EntityId),
) {
    for impact in impacts {
        if let Some(target) = impact.target {
            // Match the host's per-record target check. A policy run for an
            // earlier impact may have removed the attacker or committed the
            // target to removal; the cast keeps its FX but does no later damage
            // or policy work.
            if !attacker.is_some_and(|attacker| registry.exists(attacker)) {
                continue;
            }
            if !crate::scripting_systems::health::shot_damage_eligible(registry, target, false) {
                continue;
            }
        }
        if let weapon::ActivationOutcome::Hit(payload) = impact.outcome
            && apply_authorized_weapon_impact_damage(
                registry,
                friendly_fire,
                weapon_id,
                attacker,
                impact,
                credit_source.to_string(),
                payload.amount,
            )
            && let Some(target) = impact.target
        {
            on_damaged(registry, target);
        }
        on_impact(registry);
    }
}

/// [`apply_authorized_weapon_impact_damage`] for a shot landing after its fire
/// tick (a projectile, a remote declaration): `attacker_life` is its firer's
/// life counter when it was fired, so a shot from before a respawn touches no
/// NPC's meter or attacker ledger, and `stamp` is its allegiance frozen at
/// fire, which holds after its firer left.
#[allow(clippy::too_many_arguments)] // each hit fact the chokepoint context carries.
pub fn apply_authorized_shot_impact_damage(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    weapon_id: EntityId,
    attacker: Option<EntityId>,
    attacker_life: Option<u32>,
    stamp: Option<AllegianceStamp>,
    impact: &weapon::WeaponImpact,
    credit_source: String,
    damage_amount: f32,
) -> bool {
    let Some(target) = impact.target else {
        return false;
    };
    let damage_type = match impact.outcome {
        weapon::ActivationOutcome::Hit(payload) => payload.damage_type,
        _ => return false,
    };
    let verdict = allegiance_gate(registry, friendly_fire, stamp, target, damage_type);
    apply_gated_weapon_impact(
        registry,
        verdict,
        stamp,
        weapon_id,
        attacker,
        attacker_life,
        impact,
        credit_source,
        damage_amount,
        Some(impact.point),
    )
}

/// Splash receiver damage. `impact.point` is the blast centre, which is not
/// where the receiver was hit, so the dispatch carries no point.
/// `attacker_life` and `stamp` as for [`apply_authorized_shot_impact_damage`].
/// The blast already read the receiver's `verdict`, since it decides whether
/// the receiver counts toward the blast's one policy drain.
#[allow(clippy::too_many_arguments)] // each hit fact the chokepoint context carries.
pub(crate) fn apply_authorized_splash_impact_damage(
    registry: &mut EntityRegistry,
    verdict: FriendlyFireVerdict,
    stamp: Option<AllegianceStamp>,
    weapon_id: EntityId,
    attacker: Option<EntityId>,
    attacker_life: Option<u32>,
    impact: &weapon::WeaponImpact,
    credit_source: String,
    damage_amount: f32,
) -> bool {
    apply_gated_weapon_impact(
        registry,
        verdict,
        stamp,
        weapon_id,
        attacker,
        attacker_life,
        impact,
        credit_source,
        damage_amount,
        None,
    )
}

/// Land one direct weapon hit whose allegiance `verdict` the caller already read.
/// A hit its row reduces to nothing, or on a held target, is a non-event: no
/// push, no chokepoint, no impact dispatch. Any other hit pushes by the row's
/// knockback scale and reaches the chokepoint with the row's damage scale,
/// whether it registers, and `stamp` for the statuses it applies. Returns
/// whether the chokepoint took the hit as damage, which a dispatch-only hit is
/// not. A declared remote hit reads its verdict first, so it refuses a hit
/// reduced to nothing before landing it.
#[allow(clippy::too_many_arguments)] // each hit fact the chokepoint context carries.
pub fn apply_gated_weapon_impact(
    registry: &mut EntityRegistry,
    verdict: FriendlyFireVerdict,
    stamp: Option<AllegianceStamp>,
    weapon_id: EntityId,
    attacker: Option<EntityId>,
    attacker_life: Option<u32>,
    impact: &weapon::WeaponImpact,
    credit_source: String,
    damage_amount: f32,
    point: Option<glam::Vec3>,
) -> bool {
    let (Some(target), weapon::ActivationOutcome::Hit(payload)) = (impact.target, impact.outcome)
    else {
        return false;
    };
    if verdict.is_reduced_to_nothing()
        || registry.is_inventory_owned(target)
        || registry.is_held(target)
    {
        return false;
    }
    // Capture liveness before lethal damage. Push-only effects never enter the
    // health ledger, and hit-zone damage multipliers never amplify movement.
    if crate::scripting_systems::health::is_damage_target_eligible(registry, target) {
        apply_hit_knockback(registry, target, payload.impulse * verdict.knockback_scale);
    }
    let source_id = if credit_source.is_empty() {
        log::warn!(
            "[Weapon] active wieldable {weapon_id} resolved an empty credit source; using {UNKNOWN_WEAPON_CREDIT_SOURCE}"
        );
        UNKNOWN_WEAPON_CREDIT_SOURCE.to_string()
    } else {
        credit_source
    };
    let multiplier = impact
        .zone
        .as_deref()
        .and_then(|tag| {
            registry
                .get_component::<HealthComponent>(target)
                .ok()
                .and_then(|health| health.zone_multipliers.get(tag).copied())
        })
        .unwrap_or(1.0);
    let scaled = weapon::DamagePayload {
        amount: damage_amount * multiplier,
        impulse: glam::Vec3::ZERO,
        damage_type: payload.damage_type,
    };
    if !scaled.amount.is_finite() {
        log::warn!(
            "[Weapon] scaled damage amount {} is non-finite; dropping damage",
            scaled.amount
        );
        return false;
    }
    apply_damage_with_context(
        registry,
        target,
        &scaled,
        DamageContext {
            source_id,
            attacker,
            weapon: Some(weapon_id),
            zone: impact.zone.clone(),
            producer: DamageProducer::InTick,
            point,
            facing: match point {
                Some(_) => HitFacing {
                    normal: impact.normal,
                    direction: impact.direction,
                },
                // A blast's facts are its centre's, not the receiver's.
                None => HitFacing::default(),
            },
            status: None,
            attacker_life,
            damage_scale: verdict.damage_scale,
            registers: verdict.registers,
            stamp,
        },
    ) && verdict.damage_scale > 0.0
}

fn apply_hit_knockback(registry: &mut EntityRegistry, target: EntityId, impulse: glam::Vec3) {
    if !impulse.is_finite() || impulse == glam::Vec3::ZERO {
        return;
    }
    if let Ok(mut movement) = registry
        .get_component::<PlayerMovementComponent>(target)
        .cloned()
    {
        if movement.add_knockback(impulse) {
            let _ = registry.set_component(target, movement);
        }
    } else if let Ok(mut agent) = registry.get_component::<AgentComponent>(target).cloned()
        && agent.add_knockback(impulse)
    {
        let _ = registry.set_component(target, agent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use postretro_entities::Transform;

    fn target(registry: &mut EntityRegistry) -> EntityId {
        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, crate::sim::tests::trigger_movement())
            .unwrap();
        registry
            .set_component(
                id,
                HealthComponent {
                    max: 100.0,
                    current: 100.0,
                    hitbox: None,
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .unwrap();
        id
    }

    #[test]
    fn direct_knockback_is_independent_of_damage_and_target_resistance() {
        let mut registry = EntityRegistry::new();
        let weapon = registry.spawn(Transform::default());
        let target = target(&mut registry);
        let impact = weapon::WeaponImpact {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            direction: Vec3::ZERO,
            target: Some(target),
            zone: None,
            outcome: weapon::ActivationOutcome::Hit(weapon::DamagePayload {
                amount: 0.0,
                impulse: Vec3::new(8.0, 4.0, 0.0),
                damage_type: None,
            }),
        };
        apply_authorized_weapon_impact_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            weapon,
            None,
            &impact,
            "test.push".into(),
            0.0,
        );
        let health = registry.get_component::<HealthComponent>(target).unwrap();
        assert!((health.current - 100.0).abs() < 1.0e-5);
        assert!(health.contributor_ledger.entries().is_empty());
        let mut movement = registry
            .get_component::<PlayerMovementComponent>(target)
            .unwrap()
            .clone();
        assert!((movement.velocity - Vec3::new(8.0, 4.0, 0.0)).length() < 1.0e-5);
        movement.knockback.scale = 0.0;
        registry.set_component(target, movement).unwrap();
        apply_authorized_weapon_impact_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            weapon,
            None,
            &impact,
            "test.push".into(),
            10.0,
        );
        assert!(
            (registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current
                - 90.0)
                .abs()
                < 1.0e-5
        );
        assert!(
            (registry
                .get_component::<PlayerMovementComponent>(target)
                .unwrap()
                .velocity
                - Vec3::new(8.0, 4.0, 0.0))
            .length()
                < 1.0e-5
        );
    }

    #[test]
    fn lethal_hit_pushes_once_without_hit_zone_amplifying_knockback() {
        let mut registry = EntityRegistry::new();
        let weapon = registry.spawn(Transform::default());
        let target = target(&mut registry);
        let mut health = registry
            .get_component::<HealthComponent>(target)
            .unwrap()
            .clone();
        health.zone_multipliers.insert("head".into(), 2.0);
        registry.set_component(target, health).unwrap();
        let impact = weapon::WeaponImpact {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            direction: Vec3::ZERO,
            target: Some(target),
            zone: Some("head".into()),
            outcome: weapon::ActivationOutcome::Hit(weapon::DamagePayload {
                amount: 50.0,
                impulse: Vec3::X * 8.0,
                damage_type: None,
            }),
        };
        for _ in 0..2 {
            apply_authorized_weapon_impact_damage(
                &mut registry,
                LiveFriendlyFire::engine_defaults(),
                weapon,
                None,
                &impact,
                "test.head".into(),
                50.0,
            );
        }
        assert!(
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current
                .abs()
                < 1.0e-5
        );
        assert!(
            (registry
                .get_component::<PlayerMovementComponent>(target)
                .unwrap()
                .velocity
                .x
                - 8.0)
                .abs()
                < 1.0e-5
        );
    }

    // Production change this catches: a direct hit that pushes or hurts what a
    // level holds still.
    #[test]
    fn a_hit_on_a_held_target_is_a_non_event_until_the_level_is_let_go() {
        let mut registry = EntityRegistry::new();
        registry.hold_level();
        let weapon = registry.spawn(Transform::default());
        let target = target(&mut registry);
        let impact = weapon::WeaponImpact {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            direction: Vec3::ZERO,
            target: Some(target),
            zone: None,
            outcome: weapon::ActivationOutcome::Hit(weapon::DamagePayload {
                amount: 10.0,
                impulse: Vec3::X * 8.0,
                damage_type: None,
            }),
        };
        for held in [true, false] {
            if !held {
                registry.release_level_hold();
            }
            let took = apply_authorized_weapon_impact_damage(
                &mut registry,
                LiveFriendlyFire::engine_defaults(),
                weapon,
                None,
                &impact,
                "test.hold".into(),
                10.0,
            );
            assert_eq!(took, !held);
            assert_eq!(registry.take_impact_dispatches().is_empty(), held);
            let health = registry.get_component::<HealthComponent>(target).unwrap();
            let movement = registry
                .get_component::<PlayerMovementComponent>(target)
                .unwrap();
            let (left, push) = if held { (100.0, 0.0) } else { (90.0, 8.0) };
            assert!((health.current - left).abs() < 1.0e-5);
            assert!((movement.velocity.x - push).abs() < 1.0e-5);
        }
    }

    #[test]
    fn held_world_participation_rechecks_queued_direct_hit_but_allows_held_firing_weapon() {
        let mut registry = EntityRegistry::new();
        let holder = registry.spawn(Transform::default());
        let firing_weapon = registry.spawn(Transform::default());
        let receiver = target(&mut registry);
        let impact = weapon::WeaponImpact {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            direction: Vec3::ZERO,
            target: Some(receiver),
            zone: None,
            outcome: weapon::ActivationOutcome::Hit(weapon::DamagePayload {
                amount: 10.0,
                impulse: Vec3::X * 8.0,
                damage_type: None,
            }),
        };
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(firing_weapon);
        inventory.wieldables[9] = Some(receiver);
        registry.set_component(holder, inventory.clone()).unwrap();
        apply_authorized_weapon_impact_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            firing_weapon,
            Some(holder),
            &impact,
            "test.held".into(),
            10.0,
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(receiver)
                .unwrap()
                .current,
            100.0
        );
        assert_eq!(
            registry
                .get_component::<PlayerMovementComponent>(receiver)
                .unwrap()
                .velocity,
            Vec3::ZERO
        );
        assert!(registry.take_impact_dispatches().is_empty());
        inventory.wieldables[9] = None;
        registry.set_component(holder, inventory).unwrap();
        apply_authorized_weapon_impact_damage(
            &mut registry,
            LiveFriendlyFire::engine_defaults(),
            firing_weapon,
            Some(holder),
            &impact,
            "test.held".into(),
            10.0,
        );
        assert_eq!(
            registry
                .get_component::<HealthComponent>(receiver)
                .unwrap()
                .current,
            90.0
        );
        assert_eq!(
            registry
                .get_component::<PlayerMovementComponent>(receiver)
                .unwrap()
                .velocity,
            Vec3::X * 8.0
        );
        assert_eq!(registry.take_impact_dispatches().len(), 1);
    }
}
