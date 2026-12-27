use std::collections::HashMap;

use glam::Vec3;
use postretro_entities::components::mesh::{LocomotionDirection, MeshAnimation};
use postretro_entities::{KinematicMoverConfig, KinematicMoverMode};

use super::super::two_ticks_test_fixtures::{at, two_ticks};
use super::*;

const HALF_WAY: f32 = 0.5;

/// `id`'s `T` half way from `kept` to `live`.
fn eased<T: Component + Clone>(kept: &EntityRegistry, live: &EntityRegistry, id: EntityId) -> T {
    let mut moment = kept.clone();
    ease(&mut moment, live, id, HALF_WAY);
    moment.get_component::<T>(id).unwrap().clone()
}

#[test]
fn crouching_player_lowers_the_eye_evenly() {
    let mut before = EntityRegistry::new();
    let pawn = before.spawn(at(0.0));
    let mut movement =
        PlayerMovementComponent::from_descriptor(&crate::mod_digest::tests::movement_descriptor());
    movement.capsule.eye_height = 0.8;
    before.set_component(pawn, movement.clone()).unwrap();
    let (kept, mut live) = two_ticks(&before);
    movement.capsule.eye_height = 0.6;
    live.set_component(pawn, movement).unwrap();

    let shown: PlayerMovementComponent = eased(&kept, &live, pawn);
    assert!((shown.capsule.eye_height - 0.7).abs() < 1e-6);
}

// 170° to −170° is 20° through the back, never 340° through the front.
#[test]
fn body_turns_the_short_way_and_a_foot_gains_ground_only_on_its_tick() {
    let mut before = EntityRegistry::new();
    let walker = before.spawn(at(0.0));
    let ground = |height| FootProbe {
        contact_height: height,
        normal: Vec3::Y,
        hit: true,
    };
    let body = |yaw_deg: f32, height, second| {
        let mut inputs = PoseInputs {
            aim_yaw: yaw_deg.to_radians(),
            heading_yaw: yaw_deg.to_radians(),
            foot_count: 2,
            ..PoseInputs::default()
        };
        inputs.feet[0] = ground(height);
        inputs.feet[1] = second;
        let mut mesh = MeshComponent::stateless("walker".into());
        mesh.pose_inputs = Some(inputs);
        mesh
    };
    let first = body(170.0, 0.0, FootProbe::default());
    before.set_component(walker, first).unwrap();
    let (kept, mut live) = two_ticks(&before);
    let second = body(-170.0, 0.2, ground(0.4));
    live.set_component(walker, second).unwrap();

    let shown: MeshComponent = eased(&kept, &live, walker);
    let inputs = shown.pose_inputs.unwrap();
    for yaw in [inputs.aim_yaw, inputs.heading_yaw] {
        assert!((yaw.to_degrees().rem_euclid(360.0) - 180.0).abs() < 1e-3);
    }
    assert!((inputs.feet[0].contact_height - 0.1).abs() < 1e-6);
    assert!(!inputs.feet[1].hit);
}

// The legs turn half round in one tick when a strafing body starts to back away.
#[test]
fn body_that_starts_to_back_away_flips_its_legs_on_the_tick() {
    let mut before = EntityRegistry::new();
    let strafer = before.spawn(at(0.0));
    let body = |direction, heading_deg: f32| {
        let mut animation = MeshAnimation::new(HashMap::new(), "strafe".into());
        animation.locomotion_direction = direction;
        let mut mesh = MeshComponent::animated("strafer".into(), animation);
        mesh.pose_inputs = Some(PoseInputs {
            heading_yaw: heading_deg.to_radians(),
            ..PoseInputs::default()
        });
        mesh
    };
    before
        .set_component(strafer, body(LocomotionDirection::Forward, 100.0))
        .unwrap();
    let (kept, mut live) = two_ticks(&before);
    for (direction, heading_deg, shown_deg) in [
        (LocomotionDirection::Forward, 104.0, 102.0),
        (LocomotionDirection::Backward, -74.0, 100.0),
    ] {
        live.set_component(strafer, body(direction, heading_deg))
            .unwrap();
        let shown: MeshComponent = eased(&kept, &live, strafer);
        let heading = shown.pose_inputs.unwrap().heading_yaw.to_degrees();
        assert!((heading - shown_deg).abs() < 1e-3, "{heading}");
    }
}

/// A door that slides 2 m, resting at `t` of the way or moving through it.
fn door(t: f32, moving: bool) -> KinematicMoverComponent {
    let mut door = KinematicMoverComponent::new(
        1,
        KinematicMoverConfig {
            waypoints: vec![Vec3::ZERO, Vec3::Y * 2.0],
            waypoint_names: vec!["shut".into(), "open".into()],
            speed_mps: 1.0,
            wait_ms: 0.0,
            mode: KinematicMoverMode::Once,
            started: true,
            spin_axis: Vec3::ZERO,
            initial_spin_rate_rad_s: 0.0,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    );
    let path = MoverPathArcLengths::from_waypoints(&door.waypoints);
    set_mover_phase_at_path_fraction(&mut door, t, &path).unwrap();
    door.was_active_this_tick = moving;
    door
}

#[test]
fn door_travels_evenly_and_seals_only_between_two_sealed_ticks() {
    for (from, to, travelled, seals) in [
        (door(0.0, false), door(0.0, false), 0.0, true),
        (door(0.0, false), door(0.2, true), 0.1, false),
        // It arrives, and settles a tick later.
        (door(0.2, true), door(0.0, true), 0.1, false),
        (door(0.0, true), door(0.0, false), 0.0, false),
        // It has been told to open and has yet to move.
        (door(0.0, false), door(0.0, true), 0.0, false),
    ] {
        let mut before = EntityRegistry::new();
        let id = before.spawn(at(0.0));
        before.set_component(id, from).unwrap();
        let (kept, mut live) = two_ticks(&before);
        live.set_component(id, to).unwrap();

        let shown: KinematicMoverComponent = eased(&kept, &live, id);
        let path = MoverPathArcLengths::from_waypoints(&shown.waypoints);
        assert!((mover_path_fraction(&shown, &path) - travelled).abs() < 1e-5);
        assert_eq!(mover_is_docked_closed(&shown), seals);
    }
}

#[test]
fn flying_projectile_ages_and_other_entities_do_not_mind() {
    let mut registry = EntityRegistry::new();
    let id = registry.spawn(at(0.0));
    age_projectile(&mut registry, id, 0.01);
    let rocket = super::super::poses::tests::projectile(id, 10.0);
    registry.set_component(id, rocket).unwrap();
    age_projectile(&mut registry, id, 0.01);
    let shown = registry.get_component::<ProjectileComponent>(id).unwrap();
    assert_eq!(shown.elapsed_flight_age, 0.01);
}
