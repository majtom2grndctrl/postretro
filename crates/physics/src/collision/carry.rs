// Whether a body can carry something from where it stands to a spot beside it.
// See: context/lib/entity_model.md §7

use glam::Vec3;
use parry3d::shape::Capsule as ParryCapsule;

use super::moving::{CombinedCollisionWorld, ContactClassification};
use super::{CollisionCapsule, SKIN_DISTANCE, STEP_UP_LIFT_MARGIN};

/// Horizontal distance swept between looks at the ground, as a share of the gap
/// kept above it. The steepest walkable slope then closes under a third of the
/// gap per stride, which leaves room for a stair riser on the way.
const STRIDE_SHARE: f32 = 0.25;

/// A body's capsule without the step's height at its feet, on its way to a spot.
struct Carried<'a> {
    world: &'a CombinedCollisionWorld<'a>,
    shape: ParryCapsule,
    at: Vec3,
    /// Gap kept between the ground and the bottom of `shape`.
    clearance: f32,
}

impl CombinedCollisionWorld<'_> {
    /// Whether this world's body, standing at `carrier`, can carry its own
    /// capsule a step above its feet until it is over `floor`, then set it down
    /// there without meeting an invisible volume. Walls, movers and volumes that
    /// stop the body stop the carry; ground it could walk up or down does not.
    /// Drawn surfaces and movers do not stop the setting down, because the
    /// caller chose `floor` among them. `floor_normal` must be walkable.
    ///
    /// A body pressed against a wall can still carry along it or away from it.
    pub fn body_carries_to(
        &self,
        carrier: Vec3,
        capsule: CollisionCapsule,
        step_height: f32,
        floor: Vec3,
        floor_normal: Vec3,
    ) -> bool {
        let clearance = step_height.max(0.0) + STEP_UP_LIFT_MARGIN;
        // Cut the step off the body's feet and leave its crown where it is: that
        // space the body already fills, so no low ceiling is in the way. A body
        // too short for the cut is lifted by the rest, as far as it has headroom.
        let half_height = (capsule.half_height - clearance * 0.5).max(0.0);
        let cut = capsule.half_height - half_height;
        let mut carried = Carried {
            world: self,
            shape: CollisionCapsule::new(capsule.radius, half_height).parry(),
            at: carrier + Vec3::Y * cut,
            clearance: 2.0 * cut,
        };
        let lifted = carried.rise(clearance - carried.clearance);
        carried.clearance += lifted;

        let span = (floor - carrier).with_y(0.0);
        let distance = span.length();
        if !distance.is_finite() {
            return false;
        }
        let strides = (distance / (clearance * STRIDE_SHARE)).ceil();
        let forward = span.normalize_or_zero();
        for _ in 0..strides as u32 {
            if !carried.stride(forward, distance / strides) {
                return false;
            }
        }

        // Ground over the spot and higher than the carrier's centre hid the floor
        // below it from a caller that looked down from that height.
        let bottom = carried.at.y - half_height - capsule.radius;
        if bottom > carrier.y && carried.ground_below(bottom - carrier.y).is_some() {
            return false;
        }

        let resting = floor.y + (capsule.radius + SKIN_DISTANCE) / floor_normal.y + half_height;
        let fall = carried.at.y - resting;
        fall <= 0.0
            || !self
                .walls()
                .volume_stops_capsule(carried.at, &carried.shape, Vec3::NEG_Y, fall)
    }
}

impl Carried<'_> {
    /// Move `length` along `forward`, then keep clear of rising ground.
    fn stride(&mut self, forward: Vec3, length: f32) -> bool {
        if self.is_stopped(forward, length) {
            // A ceiling that falls with the ground, as over a stairway down,
            // leaves room only for a body that has walked down with it.
            let Some(descent) = self
                .ground_below(self.clearance * 2.0)
                .map(|distance| distance - self.clearance)
                .filter(|&descent| descent > 0.0)
            else {
                return false;
            };
            self.at.y -= descent;
            if self.is_stopped(forward, length) {
                return false;
            }
        }
        self.at += forward * length;
        if let Some(distance) = self.ground_below(self.clearance) {
            self.rise(self.clearance - distance);
        }
        true
    }

    fn is_stopped(&self, forward: Vec3, length: f32) -> bool {
        self.world
            .cast_capsule(self.at, &self.shape, forward, length)
            .is_some()
    }

    /// Distance down to walkable ground, when that is the first thing below.
    fn ground_below(&self, reach: f32) -> Option<f32> {
        self.world
            .cast_capsule(self.at, &self.shape, Vec3::NEG_Y, reach)
            .filter(|hit| hit.classification == ContactClassification::Floor)
            .map(|hit| hit.time_of_impact)
    }

    /// Lift by up to `height`, less under a ceiling. Returns the lift.
    fn rise(&mut self, height: f32) -> f32 {
        if height <= 0.0 {
            return 0.0;
        }
        let lift = self
            .world
            .cast_capsule(self.at, &self.shape, Vec3::Y, height)
            .map_or(height, |hit| hit.time_of_impact.clamp(0.0, height));
        self.at.y += lift;
        lift
    }
}
