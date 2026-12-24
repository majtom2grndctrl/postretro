// The eye a capture looks from: the player's own view, or the pose its runspec
// gives. Neither carries view feel.
// See: context/lib/rendering_pipeline.md §7.8 · context/lib/movement.md §1

use glam::Vec3;
use postretro_entities::EntityRegistry;
use thiserror::Error;

use super::section::{CaptureFrame, CapturePose};
use crate::camera::HFOV;
use crate::capture::{capture_camera, capture_camera_at};
use crate::frame_eye::FrameEye;
use crate::local_eye::settled_local_view;

/// The player's own view was asked for and nobody has one.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("the player's own view needs a local pawn, and there is none; give the capture a `camera`")]
pub(super) struct NoLocalPawn;

/// `aim_pitch` is the pitch of the last aim a tick applied, 0 before any. The
/// yaw comes from the pawn, which a teleporter may have turned since that aim.
pub(super) fn capture_eye(
    frame: &CaptureFrame,
    registry: &EntityRegistry,
    aim_pitch: f32,
) -> Result<FrameEye, NoLocalPawn> {
    let (camera, yaw) = match &frame.pose {
        CapturePose::Override(pose) => {
            let [width, height] = frame.resolution;
            (
                capture_camera(pose, width, height),
                pose.yaw_deg.to_radians(),
            )
        }
        CapturePose::PlayerView { .. } => {
            let view = settled_local_view(registry, aim_pitch).ok_or(NoLocalPawn)?;
            let camera =
                capture_camera_at(view.position, view.yaw, view.pitch, HFOV, frame.resolution);
            (camera, view.yaw)
        }
    };
    Ok(FrameEye {
        camera,
        camera_right: crate::camera_right_for_yaw(yaw),
        eye_offset: Vec3::ZERO,
        roll: 0.0,
        yaw_offset: 0.0,
        pitch_offset: 0.0,
    })
}

#[cfg(test)]
#[path = "eye_tests.rs"]
mod tests;
