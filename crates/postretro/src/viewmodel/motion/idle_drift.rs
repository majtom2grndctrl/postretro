// The slow drift of a weapon nothing is happening to.
// See: context/lib/movement.md §1

use std::f32::consts::TAU;

use postretro_foundation::{
    ViewmodelIdleDrift, ViewmodelMotionGroup, ViewmodelMotionOffset, ViewmodelMotionPose,
    ViewmodelMotionRotation,
};

use crate::view_feel::presented_weight::smoothstep;

/// Time the drift takes to leave a weapon that gets busy, seconds, and to come
/// back to one that goes idle. It makes way fast and returns unnoticed.
const FADE_OUT_S: f32 = 0.15;
const FADE_IN_S: f32 = 0.5;

/// Time one weapon's delta takes to become the next one's, seconds, where a
/// switch leaves the drift no time to fade out.
const HANDOVER_S: f32 = 0.15;

/// Render-side integrator for the idle drift. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct IdleDrift {
    /// Share of a cycle, 0..1. It is accumulated, so a new frequency changes
    /// its pace and never its position, and it runs on while the weapon is
    /// busy.
    phase: f32,
    /// Cycles/sec, of the last weapon that drifted.
    frequency: f32,
    /// How far the drift has faded in, 0..=1, before easing.
    fade: f32,
    /// The delta being drifted through, and the one it is taking over from.
    pose: ViewmodelMotionPose,
    from: ViewmodelMotionPose,
    /// How far that handover has come, 0..=1, before easing.
    handover: f32,
}

impl IdleDrift {
    /// Advance by one frame and return the drift to present.
    pub(crate) fn advance(
        &mut self,
        idle: bool,
        group: ViewmodelMotionGroup<ViewmodelIdleDrift>,
        frame_dt: f32,
    ) -> ViewmodelMotionPose {
        let frame_dt = frame_dt.max(0.0);
        if let ViewmodelMotionGroup::On(drift) = group {
            self.frequency = drift.frequency;
            if drift.pose != self.pose {
                self.from = self.held_pose();
                self.pose = drift.pose;
                // Faded out, there is nothing to hand over.
                self.handover = if self.fade > 0.0 { 0.0 } else { 1.0 };
            }
        }
        self.phase = (self.phase + self.frequency * frame_dt).fract();
        self.handover = (self.handover + frame_dt / HANDOVER_S).min(1.0);
        let drifts = idle && matches!(group, ViewmodelMotionGroup::On(_));
        self.fade = if drifts {
            (self.fade + frame_dt / FADE_IN_S).min(1.0)
        } else {
            (self.fade - frame_dt / FADE_OUT_S).max(0.0)
        };
        around(self.held_pose(), self.phase).scaled(smoothstep(self.fade))
    }

    /// The delta at full strength, part-way through a handover included.
    fn held_pose(&self) -> ViewmodelMotionPose {
        let share = smoothstep(self.handover);
        self.from.scaled(1.0 - share) + self.pose.scaled(share)
    }
}

/// Where `phase` has a drift through `pose`. Side to side runs a quarter cycle
/// ahead of up and down, so the weapon rounds a loop rather than rocking along
/// a line. No axis leaves its authored delta.
fn around(pose: ViewmodelMotionPose, phase: f32) -> ViewmodelMotionPose {
    let (up_down, side) = (phase * TAU).sin_cos();
    let ViewmodelMotionOffset { right, up, forward } = pose.position_from_center;
    let ViewmodelMotionRotation { yaw, pitch, roll } = pose.rotation;
    ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            right: right * side,
            up: up * up_down,
            forward: forward * up_down,
        },
        rotation: ViewmodelMotionRotation {
            yaw: yaw * side,
            pitch: pitch * up_down,
            roll: roll * side,
        },
    }
}

#[cfg(test)]
#[path = "idle_drift_tests.rs"]
mod tests;
