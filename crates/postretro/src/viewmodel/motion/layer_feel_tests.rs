// Tests: every channel together, and what the view-feel scale does to the ones
// it governs.

use glam::{Mat4, Quat, Vec3};
use postretro_foundation::{ReloadStyle, WeaponPlacementDescriptor};

use super::super::test_rig::*;
use super::tests::{busy_tick, busy_weapon, moving, presented_scale};
use super::*;
use crate::camera::{HFOV, RenderCamera};
use crate::frame_eye::FrameEye;
use crate::life_state_eye::LookTurn;
use crate::viewmodel::transform::viewmodel_world_transform;

/// An eye that bobs, sways and rolls, and a weapon held askew.
fn swaying_eye() -> (FrameEye, WeaponPlacementDescriptor) {
    let eye_offset = Vec3::new(0.03, -0.05, 0.02);
    let position = Vec3::new(6.0, 2.0, 4.0);
    let eye = FrameEye {
        camera: RenderCamera::with_base_hfov(
            position,
            16.0 / 9.0,
            0.4,
            -0.2,
            0.1,
            eye_offset,
            0.0,
            HFOV,
        ),
        camera_right: crate::camera_right_for_yaw(0.4),
        eye_offset,
        roll: 0.1,
        yaw_offset: 0.2,
        pitch_offset: -0.3,
    };
    let mut placement = WeaponPlacementDescriptor::default();
    placement.offset.right = 0.3;
    placement.offset.up = -0.2;
    placement.offset.forward = 0.6;
    placement.rotation.yaw = 40.0;
    placement.rotation.roll = 30.0;
    (eye, placement)
}

#[test]
fn offset_with_every_channel_active_reproduces_the_drawn_transform() {
    let (eye, placement) = swaying_eye();
    let view = eye.camera.view_matrix;
    let without = view * viewmodel_world_transform(&eye, &placement, ViewmodelOffset::REST);
    let mut rig = Rig::new(&[busy_weapon(); 2]);
    let mut checked = 0;
    for tick in 0..60 {
        busy_tick(&mut rig, tick);
        rig.frame(0.5);
        if moving(&rig.motion) != [true; 6] {
            continue;
        }
        checked += 1;
        let offset = rig.motion.offset();
        let drawn = view * viewmodel_world_transform(&eye, &placement, offset);
        let applied = offset.apply(without);
        for point in [Vec3::ZERO, Vec3::new(0.1, 0.2, -0.3)] {
            let apart = drawn
                .transform_point3(point)
                .distance(applied.transform_point3(point));
            assert!(apart < 1.0e-5, "tick {tick}: {apart}");
        }
        assert!(((drawn * without.inverse()).determinant() - 1.0).abs() < 1.0e-4);
        assert!((drawn.w_axis - without.w_axis).length() > 0.02);
    }
    assert!(checked > 0, "every channel at once");
}

#[test]
fn layer_settles_to_a_bit_equal_rest_after_every_channel_moved() {
    let (eye, placement) = swaying_eye();
    // The weapon it ends up holding does not drift.
    let mut still = every_channel();
    still.idle_drift = Some(ViewmodelMotionGroup::Off);
    let mut rig = Rig::new(&[busy_weapon(), weapon(150, 200).with(still)]);
    let mut moved = [false; 6];
    for tick in 0..60 {
        busy_tick(&mut rig, tick);
        rig.frame(0.5);
        for (moved, moves) in moved.iter_mut().zip(moving(&rig.motion)) {
            *moved |= moves;
        }
    }
    assert_eq!(moved, [true; 6]);
    rig.look = LookTurn::default();
    for _ in 0..240 {
        rig.play_host(Press::Nothing, &[0.5]);
    }
    assert_eq!(moving(&rig.motion), [false; 6]);
    let bits = |offset| {
        viewmodel_world_transform(&eye, &placement, offset)
            .to_cols_array()
            .map(f32::to_bits)
    };
    assert_eq!(bits(rig.motion.offset()), bits(ViewmodelOffset::REST));
}

/// Two and a half seconds of turning, landing, firing and standing still, with
/// `scale` as each tick presents it. The offsets, and the channels moving.
fn feel_run(scale: impl Fn(u32) -> f32) -> Vec<(ViewmodelOffset, [bool; 6])> {
    let held = Weapon {
        burst_ms: 80,
        ..weapon(150, 200).with(every_channel())
    };
    let mut rig = Rig::new(&[held]);
    let mut frames = Vec::new();
    for tick in 0..150 {
        if tick == 5 {
            rig.lift(rig.pawn, 0.5);
        }
        if (10..60).contains(&tick) {
            rig.look = LookTurn {
                yaw: 0.04,
                pitch: 0.03,
            };
        }
        rig.view_feel_scale = scale(tick);
        let press = if tick % 25 == 20 {
            Press::Fire
        } else {
            Press::Nothing
        };
        for shown in rig.play_host(press, &TICK_FRAMES) {
            frames.push((shown.offset, moving(&rig.motion)));
        }
    }
    frames
}

#[test]
fn view_feel_channels_scale_and_resume() {
    let full = presented_scale(1.0, false);
    assert_eq!(full, 1.0);
    let shown = feel_run(|_| full);
    for channel in 2..6 {
        assert!(shown.iter().any(|(_, moves)| moves[channel]), "{channel}");
    }
    let moved = shown
        .iter()
        .filter(|(offset, _)| *offset != ViewmodelOffset::REST);
    assert!(moved.count() > 400, "in full");

    for (slider, reduce_motion) in [(0.0, false), (1.0, true)] {
        let off = presented_scale(slider, reduce_motion);
        assert_eq!(off, 0.0);
        for (at, (frame, full_frame)) in feel_run(|_| off).iter().zip(&shown).enumerate() {
            assert_eq!(frame.0, ViewmodelOffset::REST, "frame {at}");
            assert_eq!(frame.1, full_frame.1, "frame {at}: it all runs on");
        }
        // Back on mid-turn, mid-burst and mid-settle: each frame is what it
        // would have been.
        for restored in [12, 24, 31, 62, 100] {
            let run = feel_run(|tick| if tick < restored { off } else { full });
            let from = restored as usize * TICK_FRAMES.len();
            assert_eq!(run[from..], shown[from..], "restored at {restored}");
            assert_ne!(run[from].0, ViewmodelOffset::REST);
        }
    }

    // In between, every channel presents its share.
    let half = presented_scale(0.5, false);
    assert_eq!(half, 0.5);
    let parts = |offset: ViewmodelOffset| {
        let transform = offset.apply(Mat4::IDENTITY);
        let angle = Quat::from_mat4(&transform).to_axis_angle().1;
        (transform.w_axis.truncate().length(), angle)
    };
    for ((offset, _), (full_offset, _)) in feel_run(|_| half).iter().zip(&shown) {
        let (shift, angle) = parts(*offset);
        let (full_shift, full_angle) = parts(*full_offset);
        assert!((shift - 0.5 * full_shift).abs() < 1.0e-4);
        assert!((angle - 0.5 * full_angle).abs() < 0.01);
    }
}

#[test]
fn weapon_actions_present_in_full_beside_scaled_view_feel() {
    // The same switch and reload with every channel on: at scale 0 what is left
    // is exactly what a weapon with no view feel shows.
    let actions =
        weapon(150, 200)
            .with(reload_dip(0.2, 0.2))
            .reloading(ReloadStyle::PerShell, 500, 3);
    let run = |held: Weapon, scale: f32| {
        let mut rig = Rig::new(&[held; 2]);
        rig.view_feel_scale = scale;
        (0..60)
            .map(|tick| {
                busy_tick(&mut rig, tick);
                rig.frame(0.5);
                rig.motion.offset()
            })
            .collect::<Vec<_>>()
    };
    let alone = run(actions, 1.0);
    assert!(alone.iter().any(|offset| *offset != ViewmodelOffset::REST));
    assert_eq!(run(busy_weapon(), 0.0), alone);
    assert_ne!(run(busy_weapon(), 1.0), alone);
}
