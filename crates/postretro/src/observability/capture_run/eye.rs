// The eye a capture looks from: the player's own view, or the pose its runspec
// gives. Neither carries view feel.
// See: context/lib/rendering_pipeline.md §7.8 · context/lib/movement.md §1

use glam::Vec3;
use postretro_entities::EntityRegistry;
use thiserror::Error;

use super::section::{CaptureFrame, CapturePose};
use crate::camera::{HFOV, RenderCamera};
use crate::capture::{CameraPose, capture_camera, capture_camera_at};
use crate::frame_eye::FrameEye;
use crate::local_eye::settled_local_view;

/// The player's own view was asked for and nobody has one.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("the player's own view needs a local pawn, and there is none; give the capture a `camera`")]
pub(super) struct NoLocalPawn;

/// The eye `frame` asks for. `aim_pitch` is as [`player_eye`] takes it.
pub(super) fn capture_eye(
    frame: &CaptureFrame,
    registry: &EntityRegistry,
    aim_pitch: f32,
) -> Result<FrameEye, NoLocalPawn> {
    match &frame.pose {
        CapturePose::Override(pose) => Ok(placed_eye(pose, frame.resolution)),
        CapturePose::PlayerView { .. } => player_eye(registry, aim_pitch, frame.resolution),
    }
}

/// The eye of a camera at `pose`, which nobody holds.
pub(super) fn placed_eye(pose: &CameraPose, [width, height]: [u32; 2]) -> FrameEye {
    let camera = capture_camera(pose, width, height);
    steady_eye(camera, pose.yaw_deg.to_radians())
}

/// The player's own view. `aim_pitch` is the pitch of the last aim a tick
/// applied, 0 before any. The yaw comes from the pawn, which a teleporter may
/// have turned since that aim.
pub(super) fn player_eye(
    registry: &EntityRegistry,
    aim_pitch: f32,
    resolution: [u32; 2],
) -> Result<FrameEye, NoLocalPawn> {
    let view = settled_local_view(registry, aim_pitch).ok_or(NoLocalPawn)?;
    let camera = capture_camera_at(view.position, view.yaw, view.pitch, HFOV, resolution);
    Ok(steady_eye(camera, view.yaw))
}

fn steady_eye(camera: RenderCamera, yaw: f32) -> FrameEye {
    FrameEye {
        camera,
        camera_right: crate::camera_right_for_yaw(yaw),
        eye_offset: Vec3::ZERO,
        roll: 0.0,
        yaw_offset: 0.0,
        pitch_offset: 0.0,
    }
}

#[cfg(test)]
#[path = "eye_tests.rs"]
mod tests;
