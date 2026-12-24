// Whether a body can carry something from where it stands to a spot beside it.
// See: context/lib/entity_model.md §7

use glam::Vec3;
use parry3d::shape::Capsule as ParryCapsule;

use super::moving::{CombinedCastHit, CombinedCollisionWorld, ContactClassification};
use super::{COS_WALKABLE, CollisionCapsule, SKIN_DISTANCE, STEP_UP_LIFT_MARGIN};
use crate::movement::swept::floor_below;

/// Horizontal distance swept between looks at the ground, as a share of the gap
/// kept above it. The steepest walkable slope then closes under a third of the
/// gap per stride, which leaves room for a stair riser on the way.
const STRIDE_SHARE: f32 = 0.25;

/// How often a blocked stride is halved before the way counts as shut. A
/// ceiling sloping down with the ground closes on a whole stride that a body
/// walking down in smaller ones keeps clear of.
const STRIDE_HALVINGS: u32 = 3;

/// A body's capsule, cut short at the feet by what it is raised, on its way to a
/// spot.
struct Carried<'a> {
    world: &'a CombinedCollisionWorld<'a>,
    shape: ParryCapsule,
    at: Vec3,
    /// Gap kept between the ground and the bottom of `shape`.
    clearance: f32,
    /// How far down to look for ground to come down to: a step under the spot's.
    lowest: f32,
}

impl CombinedCollisionWorld<'_> {
    /// Whether this world's body, at `carrier`, can carry its own capsule a step
    /// above the ground until it is over `floor`, then set it down there without
    /// meeting an invisible volume. In the air it has no step to add: it goes at
    /// the height of its feet, or a step over the ground where that is higher.
    /// Walls, movers and volumes that stop the body stop the carry; ground it
    /// could walk up or down does not. Drawn surfaces and movers do not stop the
    /// setting down, because the caller chose `floor` among them. `floor_normal`
    /// must be walkable.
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
        let above_ground = floor_below(self, capsule, carrier, clearance, COS_WALKABLE)
            .map_or(clearance, |floor| floor.drop.clamp(0.0, clearance));
        let raise = clearance - above_ground;
        // Cut the raise off the body's feet and leave its crown where it is: that
        // space the body already fills, so no low ceiling is in the way. A body
        // too short for the cut is lifted by the rest, as far as it has headroom.
        let half_height = (capsule.half_height - raise * 0.5).max(0.0);
        let cut = capsule.half_height - half_height;
        let mut carried = Carried {
            world: self,
            shape: CollisionCapsule::new(capsule.radius, half_height).parry(),
            at: carrier + Vec3::Y * cut,
            clearance,
            lowest: floor.y - clearance,
        };
        let short = raise - 2.0 * cut;
        carried.clearance -= short - carried.rise(short);

        let span = (floor - carrier).with_y(0.0);
        let distance = span.length();
        if !distance.is_finite() {
            return false;
        }
        let strides = (distance / (clearance * STRIDE_SHARE)).ceil();
        let forward = span.normalize_or_zero();
        for _ in 0..strides as u32 {
            if !carried.stride(forward, distance / strides, STRIDE_HALVINGS) {
                return false;
            }
        }

        // Ground over the spot and higher than the carrier's centre hid the floor
        // below it from a caller that looked down from that height.
        let above = carried.at.y - carrier.y - SKIN_DISTANCE;
        if above > 0.0 && self.cast_ray(carried.at, Vec3::NEG_Y, above).is_some() {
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
    fn stride(&mut self, forward: Vec3, length: f32, halvings: u32) -> bool {
        if self.is_stopped(forward, length) {
            // A ceiling that falls with the ground, as over a stairway down,
            // leaves room only for a body that has walked down with it.
            self.descend();
            if self.is_stopped(forward, length) {
                return halvings > 0
                    && (0..2).all(|_| self.stride(forward, length * 0.5, halvings - 1));
            }
        }
        self.at += forward * length;
        if let Some(hit) = self.look_down(self.clearance)
            && hit.classification == ContactClassification::Floor
            && !self.is_edge_in_the_way(&hit)
        {
            self.rise(self.clearance - hit.time_of_impact);
        }
        true
    }

    /// Come down to the clearance over whatever is below, a stair's edge too.
    fn descend(&mut self) {
        if let Some(hit) = self.look_down(self.at.y - self.lowest) {
            self.at.y -= (hit.time_of_impact - self.clearance).max(0.0);
        }
    }

    /// Whether what `hit` found below is an edge standing higher than the bottom
    /// of the shape, beside its round foot: a wall just too high to step over,
    /// whose top would else pass for ground to rise from.
    fn is_edge_in_the_way(&self, hit: &CombinedCastHit) -> bool {
        (self.shape.radius + SKIN_DISTANCE) * (1.0 - hit.normal.y) > hit.time_of_impact
    }

    fn is_stopped(&self, forward: Vec3, length: f32) -> bool {
        self.world
            .cast_capsule(self.at, &self.shape, forward, length)
            .is_some()
    }

    fn look_down(&self, reach: f32) -> Option<CombinedCastHit> {
        self.world
            .cast_capsule(self.at, &self.shape, Vec3::NEG_Y, reach)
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
