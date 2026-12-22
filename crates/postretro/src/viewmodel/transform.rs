// Where the first-person model sits, in camera space and in the world.
// See: context/lib/movement.md §1

use glam::{Quat, Vec3};
use postretro_foundation::WeaponPlacementDescriptor;

use super::motion::offset::ViewmodelOffset;
use crate::frame_eye::FrameEye;

/// Camera-space placement of the first-person model. World camera yaw/pitch
/// intentionally do not appear here: [`viewmodel_world_transform`] applies the
/// render camera afterward. Render-rate bob, sway, and tilt are composed at this
/// game-side assembly seam before the instance crosses into the renderer.
fn viewmodel_camera_space_transform(
    camera_right: Vec3,
    view_feel_eye_offset: Vec3,
    view_feel_roll: f32,
    view_feel_yaw: f32,
    view_feel_pitch: f32,
    placement: &WeaponPlacementDescriptor,
) -> glam::Mat4 {
    let bob_offset = Vec3::new(
        view_feel_eye_offset.dot(camera_right),
        view_feel_eye_offset.y,
        0.0,
    );
    let sway_rotation = Quat::from_rotation_y(view_feel_yaw)
        * Quat::from_rotation_x(view_feel_pitch)
        * Quat::from_rotation_z(view_feel_roll);
    let (placement_offset, placement_rotation) = placement.camera_space();
    glam::Mat4::from_scale_rotation_translation(
        Vec3::ONE,
        sway_rotation * placement_rotation,
        placement_offset + bob_offset,
    )
}

/// Convert camera-relative weapon placement to a world transform, with the
/// motion layer's `motion` on top. The dedicated viewmodel camera later applies
/// the same view matrix with its tight projection, preserving camera-space clip
/// placement while shared mesh shading receives a genuine world position.
pub(crate) fn viewmodel_world_transform(
    eye: &FrameEye,
    placement: &WeaponPlacementDescriptor,
    motion: ViewmodelOffset,
) -> glam::Mat4 {
    eye.camera.view_matrix.inverse()
        * motion.apply(viewmodel_camera_space_transform(
            eye.camera_right,
            eye.eye_offset,
            eye.roll,
            eye.yaw_offset,
            eye.pitch_offset,
            placement,
        ))
}

#[cfg(test)]
mod tests {
    use postretro_foundation::{
        ENGINE_LOWERED_POSE, LEGACY_WEAPON_PLACEMENT, ViewmodelMotionOffset, ViewmodelMotionPose,
        ViewmodelMotionRotation, resolve_weapon_placement,
    };

    use super::*;

    #[test]
    fn viewmodel_transform_applies_view_feel_offsets_without_world_camera_rotation() {
        let placement = resolve_weapon_placement(None, None, None, None);
        let transform = viewmodel_camera_space_transform(
            Vec3::X,
            Vec3::new(0.1, 0.2, 0.3),
            0.1,
            0.2,
            -0.3,
            &placement,
        );
        let translation = transform.w_axis.truncate();

        assert_eq!(translation, Vec3::new(0.42, -0.08, -0.62));
        assert_ne!(
            transform.x_axis.truncate(),
            Vec3::X,
            "view-feel tilt must rotate the camera-space model"
        );
    }

    #[test]
    fn viewmodel_placement_preserves_legacy_default_and_applies_continuous_authored_offsets() {
        let camera_right = Vec3::X;
        let eye_offset = Vec3::new(0.1, 0.2, 0.3);
        let roll = 0.1;
        let yaw = 0.2;
        let pitch = -0.3;
        let bob_offset = Vec3::new(eye_offset.dot(camera_right), eye_offset.y, 0.0);
        let legacy = glam::Mat4::from_scale_rotation_translation(
            Vec3::ONE,
            Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(roll),
            LEGACY_WEAPON_PLACEMENT.camera_space().0 + bob_offset,
        );
        let absent_placement = resolve_weapon_placement(None, None, None, None);
        let absent = viewmodel_camera_space_transform(
            camera_right,
            eye_offset,
            roll,
            yaw,
            pitch,
            &absent_placement,
        );
        assert_eq!(absent, legacy, "unauthored placement stays byte-identical");

        let base = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                right: 0.32,
                up: -0.28,
                forward: 0.62,
            },
            rotation: postretro_foundation::PlacementRotation {
                yaw: 15.0,
                pitch: -10.0,
                roll: 5.0,
            },
        };
        let higher = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                up: base.offset.up + 0.12,
                ..base.offset.clone()
            },
            rotation: base.rotation.clone(),
        };
        let base_transform =
            viewmodel_camera_space_transform(camera_right, eye_offset, roll, yaw, pitch, &base);
        let higher_transform =
            viewmodel_camera_space_transform(camera_right, eye_offset, roll, yaw, pitch, &higher);

        assert_ne!(
            base_transform, absent,
            "authored placement changes the transform"
        );
        assert_eq!(
            base_transform.w_axis, absent.w_axis,
            "right/up/forward map to +X/+Y/-Z without sway rotating the placement offset"
        );
        assert_eq!(
            base_transform,
            glam::Mat4::from_scale_rotation_translation(
                Vec3::ONE,
                (Quat::from_rotation_y(yaw)
                    * Quat::from_rotation_x(pitch)
                    * Quat::from_rotation_z(roll))
                    * (Quat::from_rotation_y(15_f32.to_radians())
                        * Quat::from_rotation_x((-10_f32).to_radians())
                        * Quat::from_rotation_z(5_f32.to_radians())),
                Vec3::new(0.32, -0.28, -0.62) + bob_offset,
            ),
            "placement rotation is yaw × pitch × roll below render-only sway"
        );
        assert_ne!(base_transform, higher_transform);
        assert!(
            (higher_transform.w_axis.y - base_transform.w_axis.y - 0.12).abs() <= 1.0e-6,
            "vertical placement changes camera-space height continuously",
        );
        assert_ne!(
            base_transform.x_axis.truncate(),
            absent.x_axis.truncate(),
            "authored placement rotation composes under sway"
        );
    }

    fn frame_eye(eye_offset: Vec3, roll: f32, yaw_offset: f32, pitch_offset: f32) -> FrameEye {
        FrameEye {
            camera: crate::camera::RenderCamera::new(
                Vec3::new(6.0, 2.0, 4.0),
                16.0 / 9.0,
                0.4,
                -0.2,
                roll,
                eye_offset,
                0.0,
            ),
            camera_right: crate::camera_right_for_yaw(0.4),
            eye_offset,
            roll,
            yaw_offset,
            pitch_offset,
        }
    }

    #[test]
    fn viewmodel_world_transform_keeps_shared_shader_positions_in_world_space() {
        let eye = frame_eye(Vec3::ZERO, 0.0, 0.0, 0.0);
        let view = eye.camera.view_matrix;
        let placement = resolve_weapon_placement(None, None, None, None);
        let camera_space = viewmodel_camera_space_transform(
            eye.camera_right,
            Vec3::ZERO,
            0.0,
            0.0,
            0.0,
            &placement,
        );
        let world = viewmodel_world_transform(&eye, &placement, ViewmodelOffset::REST);
        let model_point = Vec3::new(0.1, 0.2, -0.3).extend(1.0);

        assert!(
            (view * world * model_point).distance(camera_space * model_point) < 1.0e-5,
            "world-space instance data must map back to authored camera-relative placement",
        );
        assert!(
            (world.w_axis.truncate() - camera_space.w_axis.truncate()).length() > 1.0,
            "shared shader world_position must not receive raw camera-space coordinates",
        );
    }

    /// A tilted placement under bob, sway and roll, and its transform with no
    /// motion layer.
    fn swaying_weapon() -> (FrameEye, WeaponPlacementDescriptor, glam::Mat4) {
        let eye = frame_eye(Vec3::new(0.03, -0.05, 0.02), 0.1, 0.2, -0.3);
        let placement = WeaponPlacementDescriptor {
            offset: postretro_foundation::PlacementOffset {
                right: 0.3,
                up: -0.2,
                forward: 0.6,
            },
            rotation: postretro_foundation::PlacementRotation {
                yaw: 40.0,
                pitch: -25.0,
                roll: 30.0,
            },
        };
        let without = viewmodel_camera_space_transform(
            eye.camera_right,
            eye.eye_offset,
            eye.roll,
            eye.yaw_offset,
            eye.pitch_offset,
            &placement,
        );
        (eye, placement, without)
    }

    #[test]
    fn rest_transform_is_bit_equal() {
        let (eye, placement, without) = swaying_weapon();
        let today = eye.camera.view_matrix.inverse() * without;
        // Off, and a pose at zero weight, whose deltas come out as -0.
        let zero_weight = ViewmodelOffset::from_pose(ENGINE_LOWERED_POSE.scaled(0.0))
            .swung(Quat::from_rotation_y(-0.0) * Quat::from_rotation_x(-0.0));
        for offset in [ViewmodelOffset::REST, zero_weight] {
            let drawn = viewmodel_world_transform(&eye, &placement, offset);
            assert_eq!(
                drawn.to_cols_array().map(f32::to_bits),
                today.to_cols_array().map(f32::to_bits)
            );
        }
    }

    #[test]
    fn offsets_act_in_camera_axes_on_rotated_placement() {
        let (_, _, base) = swaying_weapon();
        let origin = |transform: glam::Mat4| transform.w_axis.truncate();
        let rotation = |transform: glam::Mat4| Quat::from_mat4(&transform);
        let offset = |position, rotation| {
            ViewmodelOffset::from_pose(ViewmodelMotionPose {
                position_from_center: position,
                rotation,
            })
        };

        for (position, axis) in [
            ((0.1, 0.0, 0.0), Vec3::X),
            ((0.0, 0.1, 0.0), Vec3::Y),
            ((0.0, 0.0, 0.1), Vec3::NEG_Z),
        ] {
            let moved = offset(
                ViewmodelMotionOffset {
                    right: position.0,
                    up: position.1,
                    forward: position.2,
                },
                Default::default(),
            )
            .apply(base);
            assert!(
                (origin(moved) - origin(base) - axis * 0.1).length() < 1.0e-6,
                "straight along {axis} on screen, whatever the placement's tilt"
            );
            assert!(rotation(moved).angle_between(rotation(base)) < 1.0e-3);
        }

        let turned = offset(
            Default::default(),
            ViewmodelMotionRotation {
                yaw: 20.0,
                pitch: -35.0,
                roll: 10.0,
            },
        )
        .apply(base);
        assert!((origin(turned) - origin(base)).length() < 1.0e-6);
        let camera_turn = Quat::from_rotation_y(20_f32.to_radians())
            * Quat::from_rotation_x(-35_f32.to_radians())
            * Quat::from_rotation_z(10_f32.to_radians());
        assert!(
            rotation(turned).angle_between(camera_turn * rotation(base)) < 1.0e-3,
            "the turn is about the camera's axes, outside placement and sway"
        );

        // A swing carries the weapon round the camera: turned as far, and as
        // far from the eye, but across the screen.
        let swing = Quat::from_rotation_y(-0.1);
        let swung = ViewmodelOffset::REST.swung(swing).apply(base);
        assert!((origin(swung) - swing * origin(base)).length() < 1.0e-6);
        assert!(origin(swung).x - origin(base).x > 0.05, "to the right");
        assert!((origin(swung).length() - origin(base).length()).abs() < 1.0e-6);
        assert!(rotation(swung).angle_between(swing * rotation(base)) < 1.0e-3);

        // It comes last: what moved along the screen's axes swings with it.
        let raised = offset(
            ViewmodelMotionOffset {
                up: 0.1,
                ..Default::default()
            },
            Default::default(),
        );
        assert!(
            (origin(raised.swung(swing).apply(base)) - swing * origin(raised.apply(base))).length()
                < 1.0e-6
        );
    }

    #[test]
    fn offset_value_reproduces_the_drawn_transform() {
        let (eye, placement, without) = swaying_weapon();
        let offset = ViewmodelOffset::from_pose(ENGINE_LOWERED_POSE.scaled(0.6))
            .swung(Quat::from_rotation_y(0.1) * Quat::from_rotation_x(-0.05));
        let drawn = eye.camera.view_matrix * viewmodel_world_transform(&eye, &placement, offset);

        // The value alone is rigid, and taken whole it carries any point fixed
        // to the weapon where the drawn weapon carries it.
        let rigid = drawn * without.inverse();
        for point in [Vec3::ZERO, Vec3::new(0.1, 0.2, -0.3)] {
            let held = without.transform_point3(point);
            assert!(
                (offset
                    .apply(without)
                    .transform_point3(point)
                    .distance(drawn.transform_point3(point)))
                    < 1.0e-5
            );
            assert!(
                rigid
                    .transform_point3(held)
                    .distance(drawn.transform_point3(point))
                    < 1.0e-4
            );
        }
        assert!((rigid.determinant() - 1.0).abs() < 1.0e-4);
        assert!((drawn.w_axis - without.w_axis).length() > 0.2, "it moved");
    }
}
