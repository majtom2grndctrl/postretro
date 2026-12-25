// Shots through a protected body on the host: a hitscan as the host resolves
// it and a projectile in flight pass a body their row passes and stop on one
// it stops, by the shot's damage type.
// See: context/lib/entity_model.md §Components (Allegiance)

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glam::Vec3;
use postretro_collision::EnvironmentView;
use postretro_entities::{
    EntityId, FactionRegistry, FriendlyFireDispatch, FriendlyFireRowDescriptor, FriendlyFireShots,
    LiveFriendlyFire, Transform,
};
use postretro_foundation::{
    ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual, WeaponPlacementDescriptor,
};

use super::allegiance_tests::{
    RIVAL_FACTION, drone_table, spawn_body, spawn_drone, spawn_squad_member, typed_registry,
};
use super::projectile_stage::finish_spawn_tick;
use super::tests::weapon_component;
use super::weapon_stage::{ProjectileSource, spawn_projectile};
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::{
    self, FireButtonState, ProjectileLaunch, WeaponFireAuthorization, WeaponFireCommand,
};

/// The body each of a squad member's shots stopped on.
struct Lane {
    drone: EntityId,
    raider: EntityId,
    hitscan: Option<EntityId>,
    projectile: Option<EntityId>,
}

/// A squad member's hitscan and rocket dealing `damage_type`, fired down -Z
/// from the origin through a drone at z = -5 onto a raider at z = -8.
fn fire_through_drone(factions: &FactionRegistry, damage_type: &str) -> Lane {
    let registry = Rc::new(RefCell::new(typed_registry()));
    let (shooter, drone, raider) = {
        let mut registry = registry.borrow_mut();
        let shooter = spawn_squad_member(&mut registry);
        let drone = spawn_drone(&mut registry, Vec3::new(0.0, 0.0, -5.0));
        let raider = spawn_body(
            &mut registry,
            Vec3::new(0.0, 0.0, -8.0),
            Some(RIVAL_FACTION),
        );
        (shooter, drone, raider)
    };
    let friendly_fire = LiveFriendlyFire::with_empty_overlay(factions);
    let world = CollisionWorld::new();
    let world = CombinedCollisionWorld::static_only(&world, MovingBody::Nobody);
    let hit_zones = HitZoneStore::new();

    let hitscan = {
        let registry = registry.borrow();
        let mut weapon = weapon_component("weapon.test.lane");
        weapon.damage_type = Some(Arc::from(damage_type));
        weapon::tick_resolved_component(
            &registry,
            Some(shooter),
            &mut weapon,
            "weapon.test.lane",
            0,
            &WeaponFireCommand {
                button: FireButtonState {
                    pressed: true,
                    active: true,
                },
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
                can_fire: true,
            },
            &WeaponPlacementDescriptor::default(),
            &world,
            EnvironmentView::level_only(0.0),
            &hit_zones,
            friendly_fire,
            0.0,
            WeaponFireAuthorization::Accepted,
        )
        .impacts
        .first()
        .and_then(|impact| impact.target)
    };

    {
        let mut registry = registry.borrow_mut();
        let mut launch = ProjectileLaunch::for_test(
            Vec3::ZERO,
            Vec3::NEG_Z,
            180.0,
            0.0,
            30.0,
            10.0,
            10.0,
            Vec3::ZERO,
            "weapon.test.lane".to_string(),
            ProjectileDescriptor {
                ghost: false,
                speed: 180.0,
                radius: 0.0,
                lifetime_ms: 10_000.0,
                visual: ProjectileVisual {
                    body: ProjectileBodyVisual::Sprite {
                        sprite: "sprites/projectiles/test.png".to_string(),
                        size: 0.2,
                        opacity: 1.0,
                        rotation: 0.0,
                        tint: [1.0, 1.0, 1.0],
                        emissive: 0.0,
                        frame_duration_ms: None,
                    },
                    trail: None,
                    light: None,
                    impact_light: None,
                },
            },
            None,
        );
        launch.damage_type = registry.damage_type_index(Some(damage_type));
        let weapon = registry.spawn(Transform::default());
        let rocket = spawn_projectile(
            &mut registry,
            shooter,
            weapon,
            launch,
            None,
            ProjectileSource::default(),
        )
        .expect("the rocket spawns");
        finish_spawn_tick(&mut registry, [rocket]);
    }
    let projectile = (0..5).find_map(|_| {
        crate::sim::advance(
            &registry,
            friendly_fire,
            &world,
            &hit_zones,
            0.0,
            1.0 / 60.0,
            &mut |_| {},
        )
        .pop()
        .map(|contact| contact.target)
    });

    Lane {
        drone,
        raider,
        hitscan,
        projectile: projectile.flatten(),
    }
}

fn row(
    knockback: Option<f32>,
    dispatch: Option<FriendlyFireDispatch>,
    shots: Option<FriendlyFireShots>,
) -> FriendlyFireRowDescriptor {
    FriendlyFireRowDescriptor {
        damage: 0.0,
        knockback,
        dispatch,
        shots,
    }
}

// Host half: under `{ damage: 0 }` the host's hitscan and rocket pass the
// drone and stop on the raider behind it.
#[test]
fn protected_drone_passes_host_shots() {
    let lane = fire_through_drone(&drone_table(row(None, None, None)), "bullet");
    assert_eq!(lane.hitscan, Some(lane.raider));
    assert_eq!(lane.projectile, Some(lane.raider));
}

// `shots: "stop"`, and a row that lets a push or a registration through,
// each stop both shots on the drone.
#[test]
fn stopping_rows_block_both_shot_kinds() {
    for (label, row) in [
        ("shots stop", row(None, None, Some(FriendlyFireShots::Stop))),
        ("knockback", row(Some(1.0), None, None)),
        ("dispatch", row(None, Some(FriendlyFireDispatch::All), None)),
    ] {
        let lane = fire_through_drone(&drone_table(row), "bullet");
        assert_eq!(lane.hitscan, Some(lane.drone), "{label}: hitscan");
        assert_eq!(lane.projectile, Some(lane.drone), "{label}: projectile");
    }
}

// Under `dispatch: [mend]` a bullet reduces to nothing and passes the
// drone, while a mend hit registers and stops on it.
#[test]
fn type_list_row_passes_per_damage_type() {
    let factions = drone_table(row(
        None,
        Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
        None,
    ));
    let bullet = fire_through_drone(&factions, "bullet");
    assert_eq!(bullet.hitscan, Some(bullet.raider));
    assert_eq!(bullet.projectile, Some(bullet.raider));
    let mend = fire_through_drone(&factions, "mend");
    assert_eq!(mend.hitscan, Some(mend.drone));
    assert_eq!(mend.projectile, Some(mend.drone));
}
