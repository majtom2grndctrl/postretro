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

/// Rise over run of a slope steeper than any an item comes to rest on
/// ([`COS_WALKABLE`]). That limit is the same for every carrier, however steep it
/// climbs: past it the round foot's touch cannot tell a face from a wall's edge.
const STEEPEST: f32 = 1.2;

/// A body's capsule, cut short at the feet by what it is raised, on its way to a
/// spot.
struct Carried<'a> {
    world: &'a CombinedCollisionWorld<'a>,
    shape: ParryCapsule,
    at: Vec3,
    /// Gap kept between the ground and the bottom of `shape`.
    clearance: f32,
    /// Where the bottom of the body would rest on the ground it is over.
    ground: f32,
    /// How far down to look for ground to come down to: a step under the spot's.
    lowest: f32,
}

impl CombinedCollisionWorld<'_> {
    /// Whether this world's body, at `carrier`, can carry its own capsule a step
    /// above the ground until it is over `floor`, then set it down there without
    /// meeting an invisible volume. In the air it has no step to add: it goes at
    /// the height of its feet, or a step over the ground where that is higher.
    /// Over falling ground it comes down only to pass under something. So it can
    /// pass a wall on lower ground, or on a ramp, that the body could not step
    /// over, but never one higher than that over the body's own feet or the
    /// ground at the wall's foot.
    ///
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
            ground: carrier.y - capsule.half_height - capsule.radius - SKIN_DISTANCE - above_ground,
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
        self.follow_ground(length);
        true
    }

    /// Take in the ground under the body after a stride of `length`, and rise to
    /// the clearance over it.
    fn follow_ground(&mut self, length: f32) {
        // Under the centre first: an edge met by the round foot hides it from the
        // shape's own look down.
        let foot = self.shape.radius + SKIN_DISTANCE;
        let reach = self.at.y - self.ground + foot;
        if let Some(hit) = self.world.cast_ray(self.at, Vec3::NEG_Y, reach)
            && hit.normal.y >= COS_WALKABLE
        {
            let rest = self.at.y - hit.time_of_impact + foot * (1.0 / hit.normal.y - 1.0);
            self.ground = self.ground.max(rest);
        }
        if let Some(hit) = self.look_down(self.clearance)
            && hit.classification == ContactClassification::Floor
        {
            // Ground rises like a slope or by a step. What stands higher is the
            // top edge of a wall under the round foot.
            let rest = self.bottom() - hit.time_of_impact;
            let contact = rest + foot * (1.0 - hit.normal.y);
            if contact <= self.ground + self.clearance || rest <= self.ground + length * STEEPEST {
                self.ground = self.ground.max(rest);
            }
        }
        self.rise(self.ground + self.clearance - self.bottom());
    }

    /// Come down to the clearance over whatever is below, a stair's edge too.
    fn descend(&mut self) {
        if let Some(hit) = self.look_down(self.at.y - self.lowest)
            && hit.time_of_impact > self.clearance
        {
            self.at.y -= hit.time_of_impact - self.clearance;
            self.ground = self.bottom() - self.clearance;
        }
    }

    /// Lowest point of the shape, a skin width out.
    fn bottom(&self) -> f32 {
        self.at.y - self.shape.half_height() - self.shape.radius - SKIN_DISTANCE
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
