//! What a slope leaves of an agent's steering: less uphill past its climb angle,
//! a slip where it has lost its grip, and none into a face it cannot stand on.
//! See: context/lib/movement.md §2 (Slopes), §6

use glam::Vec3;

use super::{AgentCapsule, CombinedCollisionWorld};
use crate::movement::grade::{Grade, uphill_of};
use crate::movement::mover_carry::apply_mover_carry;
use crate::movement::surface_follow::{self, Face};
use postretro_foundation::{GroundRef, SlopeParams, slope_deg};

/// How an agent climbs. Read against the face under it in each part of a step,
/// so a step over several ticks slows where it meets the slope.
#[derive(Debug, Clone, Copy)]
pub struct AgentClimb<'a> {
    pub slopes: &'a SlopeParams,
    /// The speed a slip is a share of. Never an activity's: slipping is lost
    /// grip, not driven motion.
    pub walk_speed: f32,
}

/// Steering once the slope has taken its share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldSteering {
    pub steering: Vec3,
    /// The body stands on a face routes refuse it: it gains nothing up it.
    pub on_unclimbable: bool,
    /// The slope that took the share.
    pub(super) grade: Option<Grade>,
}

impl HeldSteering {
    /// Steering no slope touches.
    pub(super) fn free(steering: Vec3) -> Self {
        Self {
            steering,
            on_unclimbable: false,
            grade: None,
        }
    }
}

impl AgentClimb<'_> {
    pub(super) fn hold(
        &self,
        collision: &CombinedCollisionWorld<'_>,
        face: Face,
        step_height: f32,
        steering: Vec3,
    ) -> HeldSteering {
        Grade::of(collision, face, self.slopes, step_height).map_or(
            HeldSteering::free(steering),
            |grade| HeldSteering {
                steering: grade.holdable(steering, self.walk_speed),
                on_unclimbable: self
                    .slopes
                    .climbing_scale(slope_deg(face.normal.y))
                    .is_none(),
                grade: Some(grade),
            },
        )
    }
}

/// What the slope under an agent leaves of `steering`, for a caller that must
/// know the step's velocity before it is swept. The sweep takes the unscaled
/// steering and reads the slope again.
pub fn steering_held_on_slope(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    climb: AgentClimb<'_>,
    position: Vec3,
    ground: GroundRef,
    steering: Vec3,
) -> HeldSteering {
    if !ground.is_grounded() {
        return HeldSteering::free(steering);
    }
    surface_follow::carrying_slope(
        collision,
        capsule.collision_shape(),
        apply_mover_carry(position, ground, collision),
        capsule.cos_footing,
    )
    .map_or(HeldSteering::free(steering), |face| {
        climb.hold(collision, face, capsule.step_height, steering)
    })
}

/// `steering` after it meets a face too steep to stand on, which it meets as a
/// wall. Steering is rebuilt every step, so turned up the face instead it would
/// add to the rise each time and climb what gravity should slide it down.
pub(super) fn off_steep_face(steering: Vec3, normal: Vec3) -> Vec3 {
    let uphill = uphill_of(normal);
    steering - uphill * steering.dot(uphill).max(0.0)
}

/// Take from `knockback` the climb gravity took from the body, `thrown` being
/// what is left of its velocity without steering. Knockback's travel is added
/// anew each step, so left whole it would drive the body up a steep face for as
/// long as it lasts.
pub(super) fn shed_lost_climb(knockback: &mut Vec3, thrown: Vec3, normal: Vec3) {
    let uphill = uphill_of(normal);
    let lost = (*knockback - thrown).dot(uphill);
    let climb = knockback.dot(uphill).max(0.0);
    *knockback -= uphill * lost.clamp(0.0, climb);
}
