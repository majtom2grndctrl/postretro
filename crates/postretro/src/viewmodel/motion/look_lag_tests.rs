// Tests: look lag, from the player's applied look to where the weapon swings.

use glam::{Quat, Vec3};
use postretro_foundation::GroundRef;

use super::super::motion_test_fixtures::*;
use super::*;
use crate::camera::Camera;
use crate::life_state_eye::apply_look;
use crate::viewmodel::motion::offset::ViewmodelOffset;

const FRAME_RATES_HZ: [u32; 4] = [30, 60, 144, 240];

fn lag(yaw: f32, pitch: f32, settle_rate: f32) -> ViewmodelMotionGroup<ViewmodelLookLag> {
    ViewmodelMotionGroup::On(ViewmodelLookLag {
        yaw,
        pitch,
        settle_rate,
    })
}

fn turn(yaw: f32, pitch: f32) -> LookTurn {
    LookTurn { yaw, pitch }
}

/// Where the offset puts a weapon held at the legacy placement.
fn weapon_origin(offset: ViewmodelOffset) -> Vec3 {
    offset
        .apply(glam::Mat4::from_translation(Vec3::new(0.32, -0.28, -0.62)))
        .w_axis
        .truncate()
}

#[test]
fn look_lag_swings_the_weapon_behind_the_turn() {
    let rest = weapon_origin(ViewmodelOffset::REST);
    let after = |look| {
        let mut rig = Rig::new(&[weapon(150, 200).with(look_lag(6.0, 6.0, 14.0))]);
        rig.look = look;
        rig.play(None, &[0.5]);
        weapon_origin(rig.motion.offset()) - rest
    };
    let (left, up) = (after(turn(0.1, 0.0)), after(turn(0.0, 0.1)));
    assert!(left.x > 0.02, "turn left, it trails right: {left}");
    assert!(up.y < -0.02, "look up, it trails down: {up}");
    assert!(after(turn(-0.1, 0.0)).x < -0.02);
    assert!(after(turn(0.0, -0.1)).y > 0.02);
}

#[test]
fn look_lag_is_the_same_at_every_frame_rate() {
    let (rate, settle_rate) = (0.6_f32, 9.0_f32);
    for at_s in [1.0_f32 / 6.0, 0.5, 1.5] {
        // The trail behind a steady turn, solved whole.
        let expected = -rate / settle_rate * (1.0 - (-settle_rate * at_s).exp());
        for hz in FRAME_RATES_HZ {
            let dt = 1.0 / hz as f32;
            let mut state = LookLag::default();
            let frames = (at_s * hz as f32).round() as u32;
            for _ in 0..frames {
                state.advance(turn(rate * dt, -rate * dt), lag(20.0, 20.0, 9.0), dt);
            }
            assert!(
                (state.trail.yaw - expected).abs() < 1.0e-5,
                "{hz} Hz after {at_s} s: {} for {expected}",
                state.trail.yaw
            );
            assert!((state.trail.pitch + expected).abs() < 1.0e-5);
            for _ in 0..frames {
                state.advance(LookTurn::default(), lag(20.0, 20.0, 9.0), dt);
            }
            let settled = expected * (-settle_rate * at_s).exp();
            assert!((state.trail.yaw - settled).abs() < 1.0e-5, "{hz} Hz");
        }
    }
}

#[test]
fn look_lag_holds_at_its_cap_and_starts_back_as_the_turn_stops() {
    let dt = 1.0 / 60.0;
    let group = lag(2.0, 1.5, 14.0);
    let mut state = LookLag::default();
    // A long flick, far past what the caps allow.
    for _ in 0..30 {
        state.advance(turn(0.3, -0.3), group, dt);
        assert!(state.trail.yaw >= -2.0_f32.to_radians());
        assert!(state.trail.pitch <= 1.5_f32.to_radians());
    }
    assert_eq!(state.trail.yaw, -2.0_f32.to_radians());
    assert_eq!(state.trail.pitch, 1.5_f32.to_radians());

    let mut last = state.trail.yaw;
    for _ in 0..240 {
        state.advance(LookTurn::default(), group, dt);
        assert!(state.trail.yaw > last || last == 0.0, "at once, and always");
        last = state.trail.yaw;
    }
    assert_eq!(state.trail, LookTurn::default(), "all the way to rest");
    assert_eq!(state.swing(1.0), Quat::IDENTITY);
}

#[test]
fn look_lag_keeps_a_turn_made_on_a_frame_with_no_length() {
    let group = lag(10.0, 10.0, 14.0);
    let mut state = LookLag::default();
    state.advance(turn(0.05, 0.0), group, 0.0);
    assert_eq!(state.trail.yaw, -0.05);
    state.advance(LookTurn::default(), group, 0.0);
    assert_eq!(state.trail.yaw, -0.05, "and holds it on another");
}

#[test]
fn look_lag_settles_without_a_step_under_a_weapon_that_trails_less() {
    let dt = 1.0 / 240.0;
    for next in [ViewmodelMotionGroup::Off, lag(0.5, 0.5, 14.0)] {
        let mut state = LookLag::default();
        for _ in 0..60 {
            state.advance(turn(0.1, 0.1), lag(8.0, 8.0, 14.0), dt);
        }
        let mut last = state.trail.yaw;
        assert_eq!(last, -8.0_f32.to_radians());
        for frame in 0..240 {
            // Still turning the same way throughout.
            state.advance(turn(0.01, 0.01), next, dt);
            let settling = last.abs() * (14.0 * dt) + 1.0e-6;
            let moved = state.trail.yaw - last;
            assert!(
                (0.0..=settling).contains(&moved),
                "{next:?}, frame {frame}: {last} to {}",
                state.trail.yaw
            );
            last = state.trail.yaw;
        }
        let ends_at = match next {
            ViewmodelMotionGroup::On(_) => -0.5_f32.to_radians(),
            ViewmodelMotionGroup::Off => 0.0,
        };
        assert!((last - ends_at).abs() < 1.0e-3, "{next:?}: {last}");
    }
}

/// Everything that turns the view and is not the player's look.
#[derive(Debug, Clone, Copy)]
enum Turned {
    Mover,
    HostTeleport,
    Respawn,
    PredictedTeleport,
    HostAdoption,
}

/// Turn the camera the way the frame loop does for `turned`.
fn turn_view(turned: Turned, rig: &mut Rig, app: &mut crate::App) {
    use crate::runtime_teleporters as teleporters;

    let mut sounds = Vec::new();
    let none = postretro_physics::teleporters::Teleporters::default();
    let before = teleporters::local_teleport_identity(&rig.ctx.registry.borrow());
    match turned {
        Turned::Mover => {
            let mut movement = rig.movement(rig.pawn);
            movement.ground = GroundRef::Mover(7);
            rig.set_movement(movement);
            app.kinematic_mover_tick_states.publish(
                7,
                crate::kinematic_mover::MoverTickState {
                    entity: rig.pawn,
                    transform: Default::default(),
                    linear_velocity: Vec3::ZERO,
                    tick_delta: Vec3::ZERO,
                    angular_velocity: Vec3::Y,
                    tick_rotation_delta: Quat::from_rotation_y(0.4),
                    carry_yaw: true,
                    tick_dt: TICK_60,
                },
            );
            app.mover_yaw_carry_ground = crate::local_player_ground(&rig.ctx.registry.borrow());
            crate::apply_mover_yaw_carry(
                &mut app.camera,
                app.mover_yaw_carry_ground,
                &app.kinematic_mover_tick_states,
            );
        }
        Turned::HostTeleport => {
            let mut movement = rig.movement(rig.pawn);
            movement.teleport.generation = movement.teleport.generation.wrapping_add(1);
            movement.teleport.accumulated_yaw += 0.4;
            rig.set_movement(movement);
            teleporters::apply_local_camera_turn(
                &mut app.camera,
                &rig.ctx.registry.borrow(),
                before,
            );
        }
        Turned::Respawn => {
            rig.respawn_at(Vec3::new(-20.0, 0.0, 3.0));
            teleporters::apply_local_camera_turn(
                &mut app.camera,
                &rig.ctx.registry.borrow(),
                before,
            );
        }
        Turned::PredictedTeleport => teleporters::apply_predicted_teleport(
            &mut app.camera,
            &mut app.mover_yaw_carry_ground,
            &mut sounds,
            &none,
            &postretro_physics::movement::TeleportEvent {
                teleporter: 0,
                yaw_delta: 0.4,
                arrival: Vec3::ZERO,
            },
        ),
        Turned::HostAdoption => teleporters::apply_local_adoptions(
            &mut app.camera,
            &mut app.frame_timing,
            &mut app.mover_yaw_carry_ground,
            &mut sounds,
            &none,
            &rig.ctx.registry.borrow(),
            Vec3::ZERO,
            &[postretro_netcode::LocalTeleportAdoption {
                entity_id: rig.pawn,
                yaw_delta: 0.4,
                camera_cut: true,
                identity_changed: true,
                arrival: Vec3::ZERO,
                cue_teleporter: None,
            }],
            None,
        ),
    }
}

#[test]
fn look_lag_ignores_carry_teleport_and_respawn() {
    for turned in [
        Turned::Mover,
        Turned::HostTeleport,
        Turned::Respawn,
        Turned::PredictedTeleport,
        Turned::HostAdoption,
    ] {
        // The player keeps still, then turns through the same thing.
        for look in [0.0, 0.02] {
            let run = |turned: Option<Turned>| {
                let mut rig = Rig::new(&[weapon(150, 200).with(look_lag(8.0, 8.0, 14.0))]);
                let mut app = crate::startup::lifecycle::tests::test_app();
                app.camera = Camera::new(Vec3::ZERO, 0.3, 0.0);
                app.camera.yaw = 0.0;
                let mut offsets = Vec::new();
                let mut presented = Vec::new();
                for tick in 0..12 {
                    // In the frame loop's order: look, then the frame's ticks.
                    rig.look = apply_look(&rig.ctx.registry.borrow(), &mut app.camera, look, look);
                    if let Some(turned) = turned
                        && (tick == 4 || matches!(turned, Turned::Mover))
                    {
                        turn_view(turned, &mut rig, &mut app);
                    }
                    rig.tick(None);
                    for alpha in TICK_FRAMES {
                        rig.frame(alpha);
                        offsets.push(rig.motion.offset());
                        presented.push(app.presented_aim_pose(alpha).yaw);
                    }
                }
                (offsets, presented)
            };
            let (still, own_yaw) = run(None);
            let (shown, yaw) = run(Some(turned));
            let (last_own, last) = (own_yaw.last().unwrap(), yaw.last().unwrap());
            assert!((last - last_own).abs() > 0.3, "{turned:?}: the view turned");
            assert_eq!(shown, still, "{turned:?}, looking by {look}");
            assert_eq!(
                shown.iter().all(|offset| *offset == ViewmodelOffset::REST),
                look == 0.0,
                "{turned:?}: lag with look input and none without it"
            );
        }
    }
}
