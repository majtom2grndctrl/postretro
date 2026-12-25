// Shots, blasts and foot probes pass a blocking volume that a drawn box stops.
// See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/testing_guide.md
use std::cell::RefCell;
use std::rc::Rc;

use glam::{Mat4, Vec3};
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::projectile::ProjectileComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, LiveFriendlyFire, Transform};
use postretro_foundation::pose::FootProbe;
use postretro_foundation::{ActivationLane, ShotId, SplashDescriptor};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;

use super::pose_inputs::{FOOT_PENETRATION_ALLOWANCE, FOOT_PLANTING_REACH, probe_foot};
use super::projectile_stage::{PredictedProjectileResolution, advance_predicted};
use super::tests::{sim_command_at, trigger_movement, weapon_component};
use super::{PostMovementCommand, simulate_tick};
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::test_drawn::{BoxSpan, drawn_boxes};
use crate::collision::test_volumes::volume_worlds;
use crate::collision::{CollisionWorld, MovingBody};
use crate::kinematic_mover::MoverTickStateTable;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::tests::{assert_vec3_approx, projectile_weapon_component, spawn_hitbox_entity};

const DT: f32 = 1.0 / 60.0;
/// `trigger_movement`'s eye over a pawn at the origin; every shot flies +X.
const EYE: Vec3 = Vec3::new(0.0, 0.5, 0.0);
/// Across the line of fire, ahead of [`TARGET`].
const ACROSS: BoxSpan = (Vec3::new(2.0, -1.0, -2.0), Vec3::new(2.5, 3.0, 2.0));
const TARGET: Vec3 = Vec3::new(5.0, 0.5, 0.0);
/// Longer than the slowest projectile here takes to reach its target.
const FLIGHT_TICKS: u32 = 40;

/// The local pawn fires `weapon` once on the first of [`FLIGHT_TICKS`] host
/// ticks. The health each of `targets` lost, and where hitscan pellets landed.
fn fire_through_the_tick(
    world: &CollisionWorld,
    weapon: WeaponComponent,
    targets: &[Vec3],
) -> (Vec<f32>, Vec<Vec3>) {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (weapon, targets) = {
        let mut registry = registry.borrow_mut();
        let pawn = registry.spawn(Transform::default());
        let held = registry.spawn(Transform::default());
        registry.set_component(held, weapon).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(held);
        registry.set_component(pawn, inventory).unwrap();
        registry.set_component(pawn, trigger_movement()).unwrap();
        registry.mark_local_player_pawn(pawn).unwrap();
        let targets: Vec<EntityId> = targets
            .iter()
            .map(|&at| spawn_hitbox_entity(&mut registry, at, Vec3::splat(0.5), Vec3::ZERO))
            .collect();
        (held, targets)
    };
    let mut movers = MoverTickStateTable::default();
    let mut pellets = Vec::new();
    for tick in 1..=FLIGHT_TICKS {
        let events = simulate_tick(
            registry.clone(),
            world,
            &HitZoneStore::new(),
            None,
            postretro_collision::EnvironmentView::level_only(0.0),
            Some(weapon),
            0.0,
            &mut ProgressTracker::new(),
            |_, _, _, _| crate::ai_host::AiTickResult {
                events: Vec::new(),
                projectile_spawns: Vec::new(),
            },
            &[],
            &mut movers,
            &[],
            &sim_command_at(tick, tick == 1, false),
            |_| PostMovementCommand {
                aim_origin: EYE,
                aim_direction: Vec3::X,
            },
            DT,
            None,
            |_| {},
        );
        pellets.extend(events.weapon_impact_points);
    }
    let registry = registry.borrow();
    assert_eq!(
        registry.iter_with_kind(ComponentKind::Projectile).count(),
        0,
        "every projectile finished its flight"
    );
    let lost = targets
        .iter()
        .map(|&target| {
            100.0
                - registry
                    .get_component::<HealthComponent>(target)
                    .unwrap()
                    .current
        })
        .collect();
    (lost, pellets)
}

#[test]
fn hitscan_reaches_its_target_through_every_kind_of_volume_and_stops_at_a_drawn_box() {
    let fire = |world: &CollisionWorld| {
        fire_through_the_tick(world, weapon_component("weapon.test.volume"), &[TARGET])
    };
    for (blocks, world) in volume_worlds(ACROSS, &[]) {
        assert_eq!(fire(&world).0, [10.0_f32], "{blocks:?}");
    }
    let (lost, pellets) = fire(&drawn_boxes(&[ACROSS]));
    assert_eq!(lost, [0.0_f32]);
    let [pellet] = pellets.as_slice() else {
        panic!("one pellet: {pellets:?}");
    };
    assert_vec3_approx(*pellet, Vec3::new(ACROSS.0.x, EYE.y, 0.0));
}

#[test]
fn every_spread_pellet_reaches_its_target_through_every_kind_of_volume() {
    let fire = |world: &CollisionWorld| {
        let mut shotgun = weapon_component("weapon.test.volume");
        shotgun.pellet_count = 6;
        // 0.17 m wide at the target, inside its half metre.
        shotgun.spread_degrees = 2.0;
        fire_through_the_tick(world, shotgun, &[TARGET])
    };
    for (blocks, world) in volume_worlds(ACROSS, &[]) {
        assert_eq!(fire(&world).0, [60.0_f32], "{blocks:?}");
    }
    let (lost, pellets) = fire(&drawn_boxes(&[ACROSS]));
    assert_eq!(lost, [0.0_f32]);
    assert_eq!(pellets.len(), 6, "all six met the box: {pellets:?}");
}

#[test]
fn a_flying_projectile_reaches_its_target_through_every_kind_of_volume_and_stops_at_a_drawn_box() {
    let fire = |world: &CollisionWorld| {
        fire_through_the_tick(world, projectile_weapon_component(None), &[TARGET]).0
    };
    for (blocks, world) in volume_worlds(ACROSS, &[]) {
        assert_eq!(fire(&world), [25.0_f32], "{blocks:?}");
    }
    assert_eq!(fire(&drawn_boxes(&[ACROSS])), [0.0_f32]);
}

// The box runs beside the flight, so the rocket always bursts on the first
// target; only the second stands behind it.
#[test]
fn a_blast_damages_through_every_kind_of_volume_and_not_through_a_drawn_box() {
    let beside_the_flight = (Vec3::new(2.5, -1.0, 0.8), Vec3::new(7.0, 3.0, 1.0));
    let behind_the_box = Vec3::new(5.0, 0.5, 2.0);
    let fire = |world: &CollisionWorld| {
        let mut launcher = projectile_weapon_component(None);
        launcher.splash = Some(SplashDescriptor {
            knockback: None,
            radius: 3.0,
            min_fraction: 1.0,
            self_damage: false,
        });
        fire_through_the_tick(world, launcher, &[TARGET, behind_the_box]).0
    };
    for (blocks, world) in volume_worlds(beside_the_flight, &[]) {
        assert_eq!(fire(&world), [25.0_f32, 25.0], "{blocks:?}");
    }
    assert_eq!(fire(&drawn_boxes(&[beside_the_flight])), [25.0_f32, 0.0]);
}

/// What a client's own predicted projectile from [`EYE`] along +X strikes.
fn predicted_strike(world: &CollisionWorld) -> (EntityId, Option<EntityId>, Vec3) {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let target = {
        let mut registry = registry.borrow_mut();
        let target = spawn_hitbox_entity(&mut registry, TARGET, Vec3::splat(0.5), Vec3::ZERO);
        let owner = registry.spawn(Transform::default());
        let projectile = registry.spawn(Transform {
            position: EYE,
            ..Transform::default()
        });
        let shot = ShotId::from_parts(4, 1, ActivationLane::Primary, 0);
        registry
            .set_component(projectile, predicted_projectile(owner, shot))
            .unwrap();
        target
    };
    let mut strikes = Vec::new();
    for _ in 0..FLIGHT_TICKS {
        advance_predicted(
            &registry,
            LiveFriendlyFire::engine_defaults(),
            &CombinedCollisionWorld::static_only(world, MovingBody::Nobody),
            &HitZoneStore::new(),
            0.0,
            DT,
            &mut |resolution| {
                if let PredictedProjectileResolution::Impact { impact, .. } = resolution {
                    strikes.push(impact);
                }
            },
        );
    }
    let [strike] = strikes.as_slice() else {
        panic!("one strike: {strikes:?}");
    };
    (target, strike.target, strike.point)
}

fn predicted_projectile(owner: EntityId, shot: ShotId) -> ProjectileComponent {
    ProjectileComponent {
        source_sounds: None,
        predicted_visible: true,
        source_action: None,
        source_shot: None,
        knockback_impulse: [0.0; 3],
        direction: Vec3::X.to_array(),
        speed: 20.0,
        radius: 0.1,
        remaining_range: 10.0,
        remaining_lifetime: 1.0,
        damage: 25.0,
        credit_source: "weapon.test.volume".to_string(),
        owner_pawn: owner,
        owner_life: 0,
        owner_faction: None,
        owner_weapon: owner,
        attackerless: false,
        spawned: false,
        predicted_shot_id: Some(shot),
        elapsed_flight_age: 0.0,
        flipbook_active: false,
        impact_light: None,
        splash: None,
        source_weapon: None,
        source_mode: None,
        activation: None,
        damage_type: None,
    }
}

#[test]
fn a_clients_predicted_projectile_strikes_its_target_through_every_kind_of_volume() {
    for (blocks, world) in volume_worlds(ACROSS, &[]) {
        let (target, struck, _) = predicted_strike(&world);
        assert_eq!(struck, Some(target), "{blocks:?}");
    }
    let (_, struck, point) = predicted_strike(&drawn_boxes(&[ACROSS]));
    assert_eq!(struck, None, "the drawn box takes it");
    assert!(point.x < ACROSS.0.x + 1.0e-3, "on its near face: {point:?}");
}

// A volume laid over a floor, as one smoothing a stair is, never lifts a foot
// off the ground the player sees.
#[test]
fn a_foot_plants_on_the_drawn_floor_under_every_kind_of_volume() {
    let floor = (Vec3::new(-2.0, -1.0, -3.0), Vec3::new(2.0, 0.0, 2.0));
    let over_the_floor = (Vec3::new(-2.0, 0.0, -3.0), Vec3::new(2.0, 0.2, 2.0));
    let foot_height: f32 = 0.3;
    let probe = |world: &CollisionWorld| -> FootProbe {
        probe_foot(
            0,
            &[Mat4::from_translation(Vec3::Y * foot_height)],
            &Mat4::IDENTITY,
            &Mat4::IDENTITY,
            FOOT_PLANTING_REACH,
            FOOT_PENETRATION_ALLOWANCE,
            world,
            &[],
            &MoverTickStateTable::default(),
        )
    };
    for (blocks, world) in volume_worlds(over_the_floor, &[floor]) {
        let foot = probe(&world);
        assert!(foot.hit, "{blocks:?}");
        assert!(foot.contact_height.abs() < 1.0e-4, "{blocks:?}: {foot:?}");
    }
    let foot = probe(&drawn_boxes(&[floor, over_the_floor]));
    assert!(foot.hit);
    assert!((foot.contact_height - 0.2).abs() < 1.0e-4, "{foot:?}");
}
