// What the motion layer adds to the first-person weapon, as one value.
// See: context/lib/movement.md §1

use glam::{Mat4, Quat, Vec3};
use postretro_foundation::ViewmodelMotionPose;

/// The layer's whole contribution to one frame, in camera axes: apart from the
/// transform it applies to, so anything that has to move with the weapon can
/// take it whole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ViewmodelOffset {
    /// Metres along camera +X, +Y and -Z forward.
    shift: Vec3,
    /// Turns the weapon about its own origin.
    turn: Quat,
    /// Swings the shifted and turned weapon about the camera.
    swing: Quat,
}

impl ViewmodelOffset {
    pub(crate) const REST: Self = Self {
        shift: Vec3::ZERO,
        turn: Quat::IDENTITY,
        swing: Quat::IDENTITY,
    };

    pub(crate) fn from_pose(pose: ViewmodelMotionPose) -> Self {
        let (shift, turn) = pose.camera_space();
        Self {
            shift,
            turn,
            swing: Quat::IDENTITY,
        }
    }

    /// The same offset, swung about the camera by `swing`.
    pub(crate) fn swung(self, swing: Quat) -> Self {
        Self { swing, ..self }
    }

    /// The rigid camera-space transform this value is for a weapon whose
    /// origin sits at `weapon_origin`.
    fn transform(self, weapon_origin: Vec3) -> Mat4 {
        Mat4::from_quat(self.swing)
            * Mat4::from_rotation_translation(self.turn, weapon_origin + self.shift)
            * Mat4::from_translation(-weapon_origin)
    }

    /// Apply to a weapon's camera-space transform, outside its placement and
    /// camera-follow rotation. At rest `base` comes back untouched, bit for
    /// bit.
    pub(crate) fn apply(self, base: Mat4) -> Mat4 {
        if self == Self::REST {
            return base;
        }
        self.transform(base.w_axis.truncate()) * base
    }
}

impl Default for ViewmodelOffset {
    fn default() -> Self {
        Self::REST
    }
}
