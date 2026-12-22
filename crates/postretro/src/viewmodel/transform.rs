// Where the first-person model sits, in camera space and in the world.
// See: context/lib/movement.md §1

use glam::{Quat, Vec3};
use postretro_foundation::WeaponPlacementDescriptor;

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

/// Convert camera-relative weapon placement to a world transform. The dedicated
/// viewmodel camera later applies the same view matrix with its tight projection,
/// preserving camera-space clip placement while shared mesh shading receives a
/// genuine world position.
pub(crate) fn viewmodel_world_transform(
    view_matrix: glam::Mat4,
    camera_right: Vec3,
    view_feel_eye_offset: Vec3,
    view_feel_roll: f32,
    view_feel_yaw: f32,
    view_feel_pitch: f32,
    placement: &WeaponPlacementDescriptor,
) -> glam::Mat4 {
    view_matrix.inverse()
        * viewmodel_camera_space_transform(
            camera_right,
            view_feel_eye_offset,
            view_feel_roll,
            view_feel_yaw,
            view_feel_pitch,
            placement,
        )
}

#[cfg(test)]
mod tests {
    use postretro_foundation::{LEGACY_WEAPON_PLACEMENT, resolve_weapon_placement};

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

    #[test]
    fn viewmodel_world_transform_keeps_shared_shader_positions_in_world_space() {
        let view = glam::camera::rh::view::look_at_mat4(
            Vec3::new(6.0, 2.0, 4.0),
            Vec3::new(5.0, 2.5, 3.0),
            Vec3::Y,
        );
        let placement = resolve_weapon_placement(None, None, None, None);
        let camera_space =
            viewmodel_camera_space_transform(Vec3::X, Vec3::ZERO, 0.0, 0.0, 0.0, &placement);
        let world = viewmodel_world_transform(view, Vec3::X, Vec3::ZERO, 0.0, 0.0, 0.0, &placement);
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
}
