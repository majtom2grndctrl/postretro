use glam::Vec3;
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

// Regression: slow motion swept the legs round where play turns them in one tick.
#[test]
fn legs_that_snap_round_under_a_steadier_aim_do_so_on_the_tick() {
    let mut before = EntityRegistry::new();
    let runner = before.spawn(at(0.0));
    let body = |[aim_deg, heading_deg]: [f32; 2]| {
        let mut mesh = MeshComponent::stateless("runner".into());
        mesh.pose_inputs = Some(PoseInputs {
            aim_yaw: aim_deg.to_radians(),
            heading_yaw: heading_deg.to_radians(),
            ..PoseInputs::default()
        });
        mesh
    };
    // Each pair is the aim and the heading, in degrees.
    for (what, from, to, shown) in [
        ("strafes on", [0.0, 100.0], [0.0, 104.0], [0.0, 102.0]),
        ("backs away", [0.0, 100.0], [0.0, -74.0], [0.0, 100.0]),
        ("starts to strafe", [0.0, 0.0], [0.0, 90.0], [0.0, 0.0]),
        ("reverses a strafe", [0.0, -90.0], [0.0, 90.0], [0.0, -90.0]),
        (
            "turns where it stands",
            [0.0, 0.0],
            [120.0, 120.0],
            [60.0, 60.0],
        ),
        ("turns as it runs", [0.0, 0.0], [170.0, 180.0], [85.0, 90.0]),
        (
            "turns left as it runs",
            [0.0, 0.0],
            [-170.0, 175.0],
            [-85.0, -92.5],
        ),
    ] {
        before.set_component(runner, body(from)).unwrap();
        let (kept, mut live) = two_ticks(&before);
        live.set_component(runner, body(to)).unwrap();
        let mesh: MeshComponent = eased(&kept, &live, runner);
        let inputs = mesh.pose_inputs.unwrap();
        let yaws = [inputs.aim_yaw, inputs.heading_yaw].map(f32::to_degrees);
        for (yaw, wanted) in yaws.into_iter().zip(shown) {
            let off = (yaw - wanted + 180.0).rem_euclid(360.0) - 180.0;
            assert!(off.abs() < 1e-3, "one that {what}: {yaws:?}");
        }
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
