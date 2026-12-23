// A knock per event, a shot or a landing, that a spring settles back to rest.
// See: context/lib/movement.md §1

use postretro_foundation::{
    ViewmodelKick, ViewmodelMotionGroup, ViewmodelMotionOffset, ViewmodelMotionPose,
    ViewmodelMotionRotation,
};

use crate::view_feel::impulse::advance_channel;

/// How far stacked kicks may carry an axis, as a multiple of one kick's own
/// delta. Automatic fire outruns any spring slow enough to read, and has to
/// stay on screen.
const STACK_LIMIT: f32 = 1.5;

/// An offset this small, metres or degrees, is the end of a settle that never
/// quite gets there.
const SETTLED: f32 = 1.0e-5;

/// One axis of the critically damped spring.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Axis {
    /// Metres or degrees.
    offset: f32,
    /// Offset per settle time, 1 / tension, so a kick with another tension
    /// carries the motion on at its own pace and cannot fling it.
    speed: f32,
}

impl Axis {
    /// Take one kick of `delta` whole. A kick never carries the axis past its
    /// own limit, and never pulls in what a stronger one left beyond it.
    fn take(&mut self, delta: f32) {
        let limit = (STACK_LIMIT * delta.abs()).max(self.offset.abs());
        self.offset = (self.offset + delta).clamp(-limit, limit);
        // Kicked across rest while it was coming back, it would sail on past
        // the limit.
        if self.speed * self.offset > 0.0 {
            self.speed = 0.0;
        }
    }

    fn settled(&self) -> bool {
        self.offset.abs() < SETTLED && self.speed.abs() < SETTLED
    }
}

/// Render-side integrator for one kind of kick. Not tick state.
///
/// It holds an offset, not a weight on the weapon's delta, so a switch leaves
/// it settling from where it is, whatever the next weapon authors.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Kick {
    axes: [Axis; 6],
    /// 1/sec, of the last kick taken.
    tension: f32,
}

impl Kick {
    /// Advance by one frame, then take `events` kicks, so a kick shows whole on
    /// the frame it lands. Returns the offset to present.
    pub(crate) fn advance(
        &mut self,
        events: u32,
        group: ViewmodelMotionGroup<ViewmodelKick>,
        frame_dt: f32,
    ) -> ViewmodelMotionPose {
        let settles = self.tension * frame_dt.max(0.0);
        for axis in &mut self.axes {
            advance_channel(&mut axis.offset, &mut axis.speed, 1.0, settles);
        }
        if self.axes.iter().all(Axis::settled) {
            *self = Self::default();
        }
        if let ViewmodelMotionGroup::On(kick) = group
            && events > 0
        {
            self.tension = kick.tension;
            let deltas = axes(kick.pose);
            for _ in 0..events {
                for (axis, delta) in self.axes.iter_mut().zip(deltas) {
                    axis.take(delta);
                }
            }
        }
        pose(self.axes.map(|axis| axis.offset))
    }
}

fn axes(pose: ViewmodelMotionPose) -> [f32; 6] {
    let ViewmodelMotionOffset { right, up, forward } = pose.position_from_center;
    let ViewmodelMotionRotation { yaw, pitch, roll } = pose.rotation;
    [right, up, forward, yaw, pitch, roll]
}

fn pose([right, up, forward, yaw, pitch, roll]: [f32; 6]) -> ViewmodelMotionPose {
    ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset { right, up, forward },
        rotation: ViewmodelMotionRotation { yaw, pitch, roll },
    }
}

#[cfg(test)]
#[path = "kick_tests.rs"]
mod tests;
