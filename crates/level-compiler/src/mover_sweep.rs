//! The space a kinematic mover's brushes pass through on their whole course.
//! See: context/lib/build_pipeline.md §Custom FGD (`kinematic_mover`)

use glam::DVec3;

use crate::bake_math;
use crate::convex_overlap::ConvexSolid;
use crate::map_data::BrushVolume;
use crate::partition::Aabb;

/// Turns of 5° in a full spin. Each is covered by the hull of its two ends, so
/// nothing thin falls between them. The hull cuts the arc's edge by a thousandth
/// of its radius.
const SPIN_STEPS: u32 = 72;

/// Every place a mover's brushes can reach: each leg of the path, at every turn
/// for one that spins, since nothing fixes which turn it makes where.
pub(crate) struct MoverSweep {
    /// Where the pivot starts and ends each leg.
    legs: Vec<[DVec3; 2]>,
    /// One per brush, or per brush and turn: never the brushes' joint hull, so
    /// a hollow mover's doorway stays open.
    parts: Vec<SweptPart>,
}

/// Points whose hull is swept along each leg, relative to the pivot.
struct SweptPart {
    points: Vec<DVec3>,
    bounds: Aabb,
}

impl SweptPart {
    fn new(points: Vec<DVec3>) -> Self {
        let mut bounds = Aabb::empty();
        for &point in &points {
            bounds.expand_point(point);
        }
        Self { points, bounds }
    }

    fn crosses(&self, [from, to]: [DVec3; 2], solid: &ConvexSolid) -> bool {
        let bounds = Aabb {
            min: self.bounds.min + from.min(to),
            max: self.bounds.max + from.max(to),
        };
        if !solid.may_meet(&bounds) {
            return false;
        }
        let swept: Vec<DVec3> = self
            .points
            .iter()
            .flat_map(|&point| [point + from, point + to])
            .collect();
        solid.meets_hull(&swept)
    }
}

impl MoverSweep {
    /// `brushes` as authored, at the first of the `path`'s waypoints, which is
    /// also the pivot they spin about. A `spin_axis` other than zero spins, at
    /// any authored speed: script can start it. `None` for a mover that neither
    /// travels nor spins.
    pub(crate) fn new(
        brushes: &[BrushVolume],
        path: &[DVec3],
        spin_axis: [f32; 3],
    ) -> Option<Self> {
        let pivot = *path.first()?;
        let spin_axis = DVec3::from(spin_axis.map(f64::from)).try_normalize();
        let mut legs: Vec<[DVec3; 2]> = path.windows(2).map(|leg| [leg[0], leg[1]]).collect();
        if legs.is_empty() {
            spin_axis?;
            legs.push([pivot; 2]);
        }
        let mut parts = Vec::new();
        for brush in brushes {
            let corners: Vec<DVec3> = brush
                .sides
                .iter()
                .flat_map(|side| &side.vertices)
                .map(|&vertex| vertex - pivot)
                .collect();
            let Some(axis) = spin_axis else {
                parts.push(SweptPart::new(corners));
                continue;
            };
            let turned = |step: u32| {
                let angle = f64::from(step) / f64::from(SPIN_STEPS) * std::f64::consts::TAU;
                let turn = bake_math::dquat_from_axis_angle(axis, angle);
                corners.iter().map(move |&corner| turn * corner)
            };
            parts.extend(
                (0..SPIN_STEPS)
                    .map(|step| SweptPart::new(turned(step).chain(turned(step + 1)).collect())),
            );
        }
        Some(Self { legs, parts })
    }

    /// Whether any brush passes through `solid`. One that ends against it, or
    /// slides along it, does not.
    pub(crate) fn crosses(&self, solid: &ConvexSolid) -> bool {
        self.legs
            .iter()
            .any(|&leg| self.parts.iter().any(|part| part.crosses(leg, solid)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mover_that_neither_travels_nor_spins_sweeps_nothing() {
        let docked = [DVec3::ONE];
        let sweep = |path: &[DVec3], axis| MoverSweep::new(&[], path, axis);
        assert!(sweep(&docked, [0.0; 3]).is_none());
        assert!(sweep(&docked, [0.0, 1.0, 0.0]).is_some(), "it spins");
        assert!(sweep(&[DVec3::ZERO, DVec3::ONE], [0.0; 3]).is_some());
    }
}
