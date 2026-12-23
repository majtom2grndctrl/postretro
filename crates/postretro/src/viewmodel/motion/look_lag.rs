// How far the weapon trails the player's look, swung about the camera.
// See: context/lib/movement.md §1

use glam::Quat;
use postretro_foundation::{ViewmodelLookLag, ViewmodelMotionGroup};

use crate::life_state_eye::LookTurn;

/// A trail this small, radians, is the end of a settle that never quite gets
/// there: well under a thousandth of a pixel.
const SETTLED: f32 = 1.0e-7;

/// Render-side integrator for look lag. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct LookLag {
    /// Where the weapon trails, radians in camera axes, opposite the turn.
    trail: LookTurn,
    /// 1/sec, of the last weapon that lagged: its trail settles at its own rate
    /// under a weapon that has none.
    settle_rate: f32,
}

impl LookLag {
    /// Advance by one frame in which the player's look turned the camera by
    /// `turn`.
    pub(crate) fn advance(
        &mut self,
        turn: LookTurn,
        group: ViewmodelMotionGroup<ViewmodelLookLag>,
        frame_dt: f32,
    ) {
        let (turn, caps) = match group {
            ViewmodelMotionGroup::On(lag) => {
                self.settle_rate = lag.settle_rate;
                (turn, [lag.yaw.to_radians(), lag.pitch.to_radians()])
            }
            ViewmodelMotionGroup::Off => (LookTurn::default(), [0.0; 2]),
        };
        let settles = self.settle_rate * frame_dt.max(0.0);
        self.trail = LookTurn {
            yaw: trail(self.trail.yaw, turn.yaw, caps[0], settles),
            pitch: trail(self.trail.pitch, turn.pitch, caps[1], settles),
        };
    }

    /// The swing about the camera at `scale` of full strength.
    pub(crate) fn swing(&self, scale: f32) -> Quat {
        Quat::from_rotation_y(self.trail.yaw * scale)
            * Quat::from_rotation_x(self.trail.pitch * scale)
    }
}

/// One axis: the turn pushes the trail back while it settles, exactly as if the
/// turn were spread evenly over the frame, so a steady turn trails alike at any
/// frame rate. A frame with no length still takes its turn. `settles` is the
/// settle rate × the frame's length.
///
/// The cap holds the trail itself, so it starts back the moment the turn stops.
/// A trail already past it, from a weapon that trails further, only settles.
fn trail(from: f32, turn: f32, cap: f32, settles: f32) -> f32 {
    let left = from * (-settles).exp();
    let pushed = if settles > 0.0 {
        turn * -(-settles).exp_m1() / settles
    } else {
        turn
    };
    let limit = cap.max(left.abs());
    let trail = (left - pushed).clamp(-limit, limit);
    if turn == 0.0 && trail.abs() < SETTLED {
        0.0
    } else {
        trail
    }
}

#[cfg(test)]
#[path = "look_lag_tests.rs"]
mod tests;
