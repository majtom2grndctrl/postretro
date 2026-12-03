// Where a player's projectile observed on another seat first draws: beside its
// shooter's drawn avatar, in its drawn aim frame. Netcode's emergence blend
// takes this as its launch point and converges onto the replicated flight.
// See: context/lib/networking.md §Time sync (Remote entities live on the render tick)

use glam::{EulerRot, Vec3};
use postretro_entities::EntityRegistry;
use postretro_entities::components::mesh::MeshComponent;
use postretro_foundation::WeaponPlacementDescriptor;
use postretro_netcode::LaunchShooter;
use postretro_sim::weapon::muzzle_world_origin;

/// The engine-wide held-gun point in the shooter's aim frame, camera space
/// (+X right, +Y up, -Z forward): about 0.5 m forward, 0.25 m right and 0.3 m
/// below the eye. No third-person weapon bake carries a muzzle node yet, so
/// one constant stands in for every weapon; tuned in play.
pub(crate) const HELD_GUN_OFFSET: Vec3 = Vec3::new(0.25, -0.3, -0.5);

/// The steepest aim pitch the launch frame takes, in radians: a milliradian
/// inside vertical, so the frame keeps the presented yaw.
const MAX_AIM_PITCH: f32 = std::f32::consts::FRAC_PI_2 - 1.0e-3;

/// The launch point of `shooter` as drawn this frame: its presented pose
/// raised by its drawn eye height, plus [`HELD_GUN_OFFSET`] in its aim frame.
/// Aim yaw comes from the presented rotation and aim pitch from the drawn
/// avatar pose inputs, never the lower-body travel heading. `None` when the
/// shooter is not drawn or the point is not finite.
pub(crate) fn drawn_launch_point(
    registry: &EntityRegistry,
    shooter: LaunchShooter,
) -> Option<Vec3> {
    let surface = registry.presentation();
    let pose = surface.transform(shooter.entity).ok()?;
    let (aim_yaw, _, _) = pose.rotation.to_euler(EulerRot::YXZ);
    let aim_pitch = surface
        .get_component::<MeshComponent>(shooter.entity)
        .ok()
        .and_then(|mesh| mesh.pose_inputs)
        .map_or(0.0, |inputs| inputs.aim_pitch);
    // Held just short of the poles: at exactly ±90° the aim alone carries no
    // yaw, and `muzzle_world_origin` would put "right" on world +X whichever
    // way the shooter faces.
    let aim_pitch = if aim_pitch.is_finite() {
        aim_pitch.clamp(-MAX_AIM_PITCH, MAX_AIM_PITCH)
    } else {
        0.0
    };
    let eye = pose.position + Vec3::Y * shooter.eye_height;
    let aim = Vec3::new(
        -aim_yaw.sin() * aim_pitch.cos(),
        aim_pitch.sin(),
        -aim_yaw.cos() * aim_pitch.cos(),
    );
    let point = muzzle_world_origin(
        eye,
        aim,
        &WeaponPlacementDescriptor::default(),
        HELD_GUN_OFFSET,
    );
    point.is_finite().then_some(point)
}

#[cfg(test)]
#[path = "projectile_emergence_tests.rs"]
mod tests;
