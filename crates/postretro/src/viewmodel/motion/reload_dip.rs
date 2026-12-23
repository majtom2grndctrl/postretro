// The pose the weapon in hand dips to through each cycle of a reload.
// See: context/lib/movement.md §1

use postretro_foundation::{ViewmodelMotionGroup, ViewmodelMotionPose, ViewmodelReloadDip};

use super::signals::ReloadCycle;
use crate::view_feel::presented_weight::{Cycle, CycleWeight, EaseShares, WeightFrame};

/// Render-side integrator for the reload dip. Not tick state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct ReloadDip {
    weight: CycleWeight,
    /// Delta presented last frame, at full strength.
    pose: ViewmodelMotionPose,
    /// The delta a release started from. The weapon now in hand may dip
    /// elsewhere, or not at all, and the release still carries this one back.
    release_pose: ViewmodelMotionPose,
}

impl ReloadDip {
    /// Advance by one frame and return the delta this reload asks for.
    ///
    /// The weight follows the cycle's own progress. Every way out releases what
    /// was presented: a shell or a magazine that finishes, a shot or a switch
    /// that cancels, and a profile that turns the dip off.
    pub(crate) fn advance(
        &mut self,
        reload: Option<ReloadCycle>,
        group: ViewmodelMotionGroup<ViewmodelReloadDip>,
        frame_dt: f32,
    ) -> ViewmodelMotionPose {
        if reload.is_some_and(|reload| reload.begins) {
            // Another shell, or another weapon's reload, is another cycle
            // whatever progress it is first seen at.
            self.advance_weight(None, 0.0);
        }
        let live = match (reload, group) {
            (Some(reload), ViewmodelMotionGroup::On(dip)) => Some((reload, dip)),
            _ => None,
        };
        let cycle = live.map(|(reload, dip)| Cycle {
            progress: reload.progress,
            length_s: reload.length_s,
            shares: EaseShares {
                ease_in: dip.ease_in,
                ease_out: dip.ease_out,
            },
        });
        let weights = self.advance_weight(cycle, frame_dt);
        if !weights.hold {
            self.pose = match live {
                Some((_, dip)) => mix(weights, self.release_pose, dip.pose),
                None => self.release_pose,
            };
        }
        self.pose.scaled(weights.presented)
    }

    fn advance_weight(&mut self, cycle: Option<Cycle>, frame_dt: f32) -> WeightFrame {
        let frame = self.weight.advance(cycle, frame_dt);
        if frame.released {
            self.release_pose = self.pose;
        }
        frame.weight
    }
}

/// The two deltas mixed by their weights, so a release and the cycle that
/// overtakes it never step from one to the other.
fn mix(
    weights: WeightFrame,
    release: ViewmodelMotionPose,
    live: ViewmodelMotionPose,
) -> ViewmodelMotionPose {
    if weights.release <= 0.0 {
        return live;
    }
    let share = weights.live / (weights.live + weights.release);
    release.scaled(1.0 - share) + live.scaled(share)
}

#[cfg(test)]
#[path = "reload_dip_tests.rs"]
mod tests;
