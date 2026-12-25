// Mover correction metrics: how far a snapshot apply moved a predicted mover,
// in position and rotation, and both in ticks of the mover's own motion.
// See: context/lib/networking.md §Snapshot apply ordering

use postretro_entities::Transform;

use crate::collision::moving::MoverPose;

/// Below this speed (m/s or rad/s) a mover has no motion to count ticks of.
const STILL_SPEED: f32 = 1.0e-4;

/// One correction's error between the mover's pre-correction pose and the
/// pose the apply wrote.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CorrectionError {
    /// Origin displacement, metres.
    pub(super) position: f32,
    /// Rotation between the two poses, radians in `[0, π]`.
    pub(super) angle: f32,
    /// `position` over one tick of the corrected pose's linear motion.
    pub(super) position_ticks: Option<f32>,
    /// `angle` over one tick of the corrected pose's spin.
    pub(super) angle_ticks: Option<f32>,
}

impl CorrectionError {
    pub(super) fn measure(before: Transform, corrected: Transform, pose: &MoverPose) -> Self {
        let position = (before.position - corrected.position).length();
        let angle = rotation_angle(before, corrected);
        Self {
            position,
            angle,
            position_ticks: in_ticks(position, pose.linear_velocity.length(), pose.tick_dt),
            angle_ticks: in_ticks(angle, pose.angular_velocity.length(), pose.tick_dt),
        }
    }
}

/// The angle of the rotation taking `before` to `corrected`. Read from the
/// relative quaternion's vector part, which keeps precision for the small
/// angles a correction usually is (`acos` of a dot near 1 does not).
fn rotation_angle(before: Transform, corrected: Transform) -> f32 {
    let relative = before.rotation.normalize().inverse() * corrected.rotation.normalize();
    let sin_half = relative.xyz().length();
    let angle = 2.0 * sin_half.atan2(relative.w.abs());
    if angle.is_finite() { angle } else { 0.0 }
}

fn in_ticks(error: f32, speed: f32, tick_dt: f32) -> Option<f32> {
    let per_tick = speed * tick_dt;
    (speed.is_finite() && speed > STILL_SPEED && tick_dt.is_finite() && tick_dt > 0.0)
        .then_some(error / per_tick)
}
