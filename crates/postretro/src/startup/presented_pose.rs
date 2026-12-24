//! The presented pose: the one position and orientation a level entry's held
//! frames stream toward, its install places, and its first Running frame
//! presents.
//! See: context/lib/boot_sequence.md §3

use glam::Vec3;
use postretro_scripting_core::runtime::MenuCamera;

use crate::App;
use crate::app::world_less_frame::HeldLevelView;
use crate::camera::RenderCamera;
use crate::frame_timing::InterpolableState;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PresentedPose {
    pub(crate) position: Vec3,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
}

impl PresentedPose {
    fn from_menu(menu: &MenuCamera) -> Self {
        Self {
            position: Vec3::from_array(menu.position),
            yaw: menu.yaw,
            pitch: menu.pitch,
        }
    }

    /// The view a held level streams toward from this pose: the first
    /// Running frame's eye and matrix with no view-feel offset, which a
    /// player at rest on that frame does not have.
    pub(crate) fn held_view(self, aspect: f32) -> HeldLevelView {
        let camera = RenderCamera::new(
            self.position,
            aspect,
            self.yaw,
            self.pitch,
            0.0,
            Vec3::ZERO,
            0.0,
        );
        HeldLevelView { camera }
    }

    /// Whether this pose, a commit's, presents anything but `settled`, the last
    /// one resolved before that commit: exact on position, yaw and pitch, since
    /// a settled view covers that pose alone.
    pub(crate) fn differs_from(self, settled: Self) -> bool {
        self != settled
    }
}

impl std::fmt::Display for PresentedPose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?} yaw {:.1}° pitch {:.1}°",
            self.position,
            self.yaw.to_degrees(),
            self.pitch.to_degrees(),
        )
    }
}

/// The menu pose whenever the frontend menu is present, otherwise the spawn
/// pose install placed. A backdrop install and a co-op client following a
/// relevel with the menu pushed both take the menu pose; install cannot tell
/// them apart, and the menu is what the first frame shows in either case.
pub(crate) fn resolve_presented_pose(
    menu: Option<&MenuCamera>,
    spawn: PresentedPose,
) -> PresentedPose {
    menu.map_or(spawn, PresentedPose::from_menu)
}

impl App {
    /// The chokepoint every reader of the presented pose goes through.
    /// Before install's camera step the spawn half is the previous camera.
    /// On a connected client the spawn half is its host's spawn-pose hint
    /// when one names the install: install's camera step, and a hint arriving
    /// before the pawn arms, put it on the camera (`spawn_pose_stand_in`).
    pub(crate) fn presented_pose(&self) -> PresentedPose {
        resolve_presented_pose(
            self.frontend_menu_camera().as_ref(),
            PresentedPose {
                position: self.camera.position,
                yaw: self.camera.yaw,
                pitch: self.camera.pitch,
            },
        )
    }

    /// The frontend menu's camera while the menu is present.
    pub(super) fn frontend_menu_camera(&self) -> Option<MenuCamera> {
        if !self.frontend_menu_is_present() {
            return None;
        }
        let frontend = self.session.as_ref()?.frontend.as_ref()?;
        Some(frontend.camera.clone())
    }

    /// Moves the camera to `pose` and holds both interpolation endpoints there,
    /// so a frame before the first tick renders from it.
    pub(crate) fn hold_camera_at(&mut self, pose: PresentedPose) {
        self.camera.position = pose.position;
        self.camera.yaw = pose.yaw;
        self.camera.pitch = pose.pitch;
        self.frame_timing
            .hold_state(InterpolableState::new(pose.position));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn() -> PresentedPose {
        PresentedPose {
            position: Vec3::new(1.0, 2.0, 3.0),
            yaw: 0.25,
            pitch: -0.1,
        }
    }

    #[test]
    fn presented_pose_resolves_menu_then_spawn() {
        let menu = MenuCamera {
            position: [10.0, 20.0, 30.0],
            yaw: 1.5,
            pitch: 0.3,
        };
        assert_eq!(
            resolve_presented_pose(Some(&menu), spawn()),
            PresentedPose {
                position: Vec3::new(10.0, 20.0, 30.0),
                yaw: 1.5,
                pitch: 0.3,
            },
            "the menu pose wins whenever the menu is present, orientation included"
        );
        assert_eq!(resolve_presented_pose(None, spawn()), spawn());
    }
}
