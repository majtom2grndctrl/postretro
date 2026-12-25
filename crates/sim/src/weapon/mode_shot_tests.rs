// Attack modes through the shot path: the started mode's damage type,
// projectile, splash and reach reach every hit, and reach scales once.
// See: context/lib/entity_model.md §Components (Attack modes)

use std::sync::Arc;

use super::ActivationOutcome;
use super::activation_prediction::advance_predicted_weapon_tick;
use super::attack_mode_tests::{action, modal_weapon, next, start};
use super::execution::*;
use super::{FireButtonState, WeaponFireCommand, WeaponFireEvents, freeze_weapon_shot};
use crate::collision::CollisionWorld;
use crate::scripting_systems::hit_zones::HitZoneStore;
use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::registry::Transform;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActivationLane;
use postretro_foundation::defense::{DamageTypeDeclaration, DefenseVocabulary, PoolMultiplier};
use serde_json::{Value, json};

/// Declares `heavy` (index 0) and `shock` (index 1).
fn typed_registry() -> EntityRegistry {
    let mut registry = EntityRegistry::new();
    let declare = |name: &str| DamageTypeDeclaration {
        name: name.to_string(),
        matrix: std::collections::BTreeMap::from([(
            "health".to_string(),
            PoolMultiplier::Scale(1.0),
        )]),
    };
    registry.set_defense_vocabulary(Arc::new(DefenseVocabulary {
        layers: Vec::new(),
        damage_types: vec![declare("heavy"), declare("shock")],
        default_damage_type: None,
        statuses: Vec::new(),
    }));
    registry
}

/// [`typed_registry`] with one damageable target `distance` down the aim.
fn registry_with_target(distance: f32) -> (EntityRegistry, EntityId) {
    let mut registry = typed_registry();
    let target = registry.spawn(Transform {
        position: Vec3::new(0.0, 0.0, -distance),
        ..Transform::default()
    });
    registry
        .set_component(
            target,
            HealthComponent::from_descriptor(&postretro_foundation::HealthDescriptor {
                max: 100.0,
                hitbox: Some(postretro_foundation::HitboxDescriptor {
                    half_extents: [1.0, 1.0, 1.0],
                    offset: None,
                }),
                ..Default::default()
            }),
        )
        .unwrap();
    (registry, target)
}

fn projectile(speed: f32) -> Value {
    json!({
        "speed": speed, "radius": 0.1, "lifetimeMs": 1000.0,
        "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png", "size": 0.2}},
    })
}

fn damage_type(name: &str) -> Value {
    json!({"kind": "damageType", "name": name})
}

/// Freeze `shot` off the live weapon and resolve it the way the weapon stage
/// does: against a snapshot of the instance.
fn resolve(
    registry: &EntityRegistry,
    weapon: &mut WeaponComponent,
    shot: ResolvedActivationShot,
) -> WeaponFireEvents {
    let world = CollisionWorld::new();
    let frozen = freeze_weapon_shot(weapon, shot);
    super::resolve_activation_shot(
        registry,
        None,
        weapon,
        "mode-shot-test",
        0,
        &WeaponFireCommand {
            button: FireButtonState {
                pressed: false,
                active: false,
            },
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
            can_fire: true,
        },
        &Default::default(),
        &crate::collision::moving::CombinedCollisionWorld::static_only(
            &world,
            crate::collision::MovingBody::Nobody,
        ),
        postretro_collision::EnvironmentView::level_only(0.0),
        &HitZoneStore::new(),
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        frozen,
    )
}

/// Start one primary execution in `mode`, resolve its first shot, and run the
/// execution out so the next start is free. Each mode starts on its own tick,
/// so a weapon fires each of its modes once, in index order.
fn fire_in(registry: &EntityRegistry, weapon: &mut WeaponComponent, mode: u8) -> WeaponFireEvents {
    weapon.apply_attack_mode(mode);
    assert_eq!(weapon.applied_mode, Some(mode));
    let tick = u32::from(mode) * 100;
    let shot = advance_weapon_activation(
        weapon,
        start(tick, ActivationLane::Primary),
        16.0,
        false,
        true,
    )
    .shot
    .expect("the start fires");
    let events = resolve(registry, weapon, shot);
    let mut tick = tick + 1;
    while weapon.state.activation_cursor().is_some() {
        advance_weapon_activation(weapon, next(tick), 16.0, false, true);
        tick += 1;
    }
    weapon.cooldown_remaining_ms = 0.0;
    events
}

fn hit_types(events: &WeaponFireEvents) -> Vec<Option<u16>> {
    events
        .impacts
        .iter()
        .map(|impact| match impact.outcome {
            ActivationOutcome::Hit(payload) => payload.damage_type,
            _ => panic!("a struck target is a hit"),
        })
        .collect()
}

#[test]
fn mode_damage_type_types_every_hit_kind() {
    let mut weapon = modal_weapon(json!({
        "damageType": damage_type("heavy"),
        "modes": [
            {"name": "plain"},
            {"name": "charged", "damageType": damage_type("shock")},
            {"name": "rocket", "damageType": damage_type("shock"),
             "projectile": projectile(40.0), "splash": {"radius": 2.0}},
        ],
    }));
    let (mut registry, _) = registry_with_target(5.0);
    assert_eq!(hit_types(&fire_in(&registry, &mut weapon, 0)), [Some(0)]);
    assert_eq!(hit_types(&fire_in(&registry, &mut weapon, 1)), [Some(1)]);

    let events = fire_in(&registry, &mut weapon, 2);
    assert!(
        events.impacts.is_empty(),
        "the rocket mode fires no hitscan"
    );
    let launch = events.projectile_launches.into_iter().next().unwrap();
    assert_eq!(launch.damage_type, Some(1));
    assert_eq!(
        launch.splash.as_ref().map(|splash| splash.radius),
        Some(2.0)
    );
    // The projectile's contact and splash read the type and blast it froze.
    let pawn = registry.spawn(Transform::default());
    let weapon_id = registry.spawn(Transform::default());
    let projectile = crate::sim::spawn_projectile(
        &mut registry,
        pawn,
        weapon_id,
        launch,
        None,
        Default::default(),
    )
    .unwrap();
    let component = registry
        .get_component::<ProjectileComponent>(projectile)
        .unwrap();
    assert_eq!(component.damage_type, Some(1));
    assert_eq!(
        component.splash.as_ref().map(|splash| splash.radius),
        Some(2.0)
    );
}

#[test]
fn projectile_mode_fires_its_projectile_from_a_hitscan_weapon() {
    let (registry, _) = registry_with_target(5.0);
    let mut hitscan = modal_weapon(json!({
        "modes": [{"name": "semi"}, {"name": "bolt", "projectile": projectile(40.0)}],
    }));
    let semi = fire_in(&registry, &mut hitscan, 0);
    assert_eq!((semi.impacts.len(), semi.projectile_launches.len()), (1, 0));
    let bolt = fire_in(&registry, &mut hitscan, 1);
    assert_eq!((bolt.impacts.len(), bolt.projectile_launches.len()), (0, 1));
    assert_eq!(bolt.projectile_launches[0].speed, 40.0);

    // On a projectile weapon a mode's projectile replaces the weapon's, and
    // with it the weapon's splash.
    let mut launcher = modal_weapon(json!({
        "resolution": "projectile",
        "projectile": projectile(20.0),
        "splash": {"radius": 3.0},
        "modes": [{"name": "lob"}, {"name": "dart", "projectile": projectile(60.0)}],
    }));
    let lob = fire_in(&registry, &mut launcher, 0);
    let lob = &lob.projectile_launches[0];
    assert_eq!((lob.speed, lob.splash.is_some()), (20.0, true));
    let dart = fire_in(&registry, &mut launcher, 1);
    let dart = &dart.projectile_launches[0];
    assert_eq!((dart.speed, dart.splash.is_some()), (60.0, false));
}

#[test]
fn projectile_mode_shots_leave_hitscan_bloom_untouched() {
    let bloomed = || {
        modal_weapon(json!({
            "bloomPerShotDegrees": 1.0, "bloomMaxDegrees": 10.0,
            "modes": [{"name": "semi"}, {"name": "bolt", "projectile": projectile(40.0)}],
            "defaultMode": "bolt",
        }))
    };
    // Host.
    let mut host = bloomed();
    advance_weapon_activation(
        &mut host,
        start(0, ActivationLane::Primary),
        16.0,
        false,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(host.bloom_accumulator_degrees, 0.0);
    host.cooldown_remaining_ms = 0.0;
    host.apply_attack_mode(0);
    advance_weapon_activation(
        &mut host,
        start(10, ActivationLane::Primary),
        16.0,
        false,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(host.bloom_accumulator_degrees, 1.0);
    // Owner prediction.
    let mut owner = bloomed();
    advance_predicted_weapon_tick(
        &mut owner,
        start(0, ActivationLane::Primary),
        false,
        16.0,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(owner.bloom_accumulator_degrees, 0.0);
    owner.cooldown_remaining_ms = 0.0;
    owner.apply_attack_mode(0);
    advance_predicted_weapon_tick(
        &mut owner,
        start(10, ActivationLane::Primary),
        false,
        16.0,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(owner.bloom_accumulator_degrees, 1.0);
}

#[test]
fn mode_reach_scale_applies_once() {
    let weapon = || {
        modal_weapon(json!({
            "modes": [
                {"name": "near"},
                {"name": "far", "rangeScale": 2.0},
                {"name": "far_bolt", "rangeScale": 2.0, "projectile": projectile(40.0)},
            ],
        }))
    };
    // Base reach 100, the far mode 200: never 400.
    for (distance, mode, hits) in [(150.0, 0, 0), (150.0, 1, 1), (250.0, 1, 0)] {
        let (registry, _) = registry_with_target(distance);
        let events = fire_in(&registry, &mut weapon(), mode);
        assert_eq!(
            events.impacts.len(),
            hits,
            "target at {distance} in mode {mode}"
        );
    }
    let (registry, _) = registry_with_target(5.0);
    let events = fire_in(&registry, &mut weapon(), 2);
    assert_eq!(events.projectile_launches[0].range, 200.0);
}

#[test]
fn due_shot_keeps_the_started_modes_contribution() {
    let mut weapon = modal_weapon(json!({
        "damageType": damage_type("heavy"),
        "modes": [
            // Semi has its own reach and type, so resolving it again over a
            // frozen burst shot would shorten and retype the shot.
            {"name": "semi", "rangeScale": 0.5, "damageType": damage_type("heavy")},
            {"name": "burst", "rangeScale": 2.0, "damageType": damage_type("shock"),
             "primary": action("press", 400.0, 3)},
        ],
        "defaultMode": "burst",
    }));
    // Beyond the base reach of 100, inside the burst's 200.
    let (registry, target) = registry_with_target(150.0);
    let first = advance_weapon_activation(
        &mut weapon,
        start(0, ActivationLane::Primary),
        16.0,
        false,
        true,
    )
    .shot
    .unwrap();
    assert_eq!(
        hit_types(&resolve(&registry, &mut weapon, first)),
        [Some(1)]
    );
    // Selecting semi mid-burst leaves the due shots on the burst's facts.
    assert!(weapon.apply_attack_mode(0));
    let mut due = Vec::new();
    for tick in 1..40 {
        if let Some(shot) =
            advance_weapon_activation(&mut weapon, next(tick), 16.0, false, true).shot
        {
            assert_eq!(shot.mode, Some(1));
            let events = resolve(&registry, &mut weapon, shot);
            assert!(
                events
                    .impacts
                    .iter()
                    .all(|impact| impact.target == Some(target))
            );
            due.extend(hit_types(&events));
        }
    }
    assert_eq!(due, [Some(1), Some(1)]);
}

// A2: one mode listed by two weapons scales each weapon's own bases, never a
// value one weapon fixed for the other.
#[test]
fn shared_mode_scales_each_weapons_own_bases() {
    let burst = json!({
        "name": "burst", "rangeScale": 2.0,
        "primary": {"trigger": "press", "recoveryMs": 100.0,
                    "steps": [{"kind": "shot", "scale": {"damage": 0.5}}]},
    });
    for (damage, range) in [(10.0f32, 100.0f32), (40.0, 30.0)] {
        let mut weapon = modal_weapon(json!({
            "damage": damage, "range": range,
            "modes": [{"name": "semi"}, burst.clone()],
        }));
        weapon.apply_attack_mode(1);
        let shot = advance_weapon_activation(
            &mut weapon,
            start(0, ActivationLane::Primary),
            16.0,
            false,
            true,
        )
        .shot
        .expect("the burst mode fires");
        assert_eq!(
            (shot.values.damage, shot.values.range),
            (damage * 0.5, range * 2.0),
            "the weapon with damage {damage}, range {range}"
        );
    }
}

// A2: a step's range scale composes with the mode's reach: 100 m × 2 × 0.25.
#[test]
fn step_range_scale_composes_with_mode_reach() {
    let weapon = || {
        modal_weapon(json!({
            "modes": [{
                "name": "far", "rangeScale": 2.0,
                "primary": {"trigger": "press", "recoveryMs": 100.0,
                            "steps": [{"kind": "shot", "scale": {"range": 0.25}}]},
            }],
        }))
    };
    for (distance, hits) in [(45.0, 1), (55.0, 0)] {
        let (registry, _) = registry_with_target(distance);
        let events = fire_in(&registry, &mut weapon(), 0);
        assert_eq!(events.impacts.len(), hits, "target at {distance}");
    }
}
