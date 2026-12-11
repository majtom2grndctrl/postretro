// Reflection-probe capture points: where in front of its faces a probe captures, and the tests that drop it.
// See: context/lib/resource_management.md §5.1, §5.4

use std::collections::HashSet;
use std::fmt;

use glam::{DVec2, DVec3, Vec3};
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentVolumesSection};

use crate::partition::{BspTree, find_leaf_for_point};

use super::facing::Facing;
use super::placement::{CAPTURE_LIFT_M, ReflectorFace};

/// A centroid moved onto its faces lands this far inside the face it lands
/// on, toward that face's own centroid (at most halfway): a point exactly on
/// the edge would sit on the wall plane of the solid that cut the face
/// there, where the BSP's side is a tie and capture rays start in the wall.
/// Twice [`CAPTURE_CLEARANCE_M`], so a move straight off a wall clears it; a
/// move at a slant to the wall lands closer, and
/// [`PointClassifier::settle`] nudges it clear.
pub(crate) const NEAREST_POINT_INSET_M: f64 = 0.02;
/// A capture point needs this much room from solid in its faces' plane
/// (horizontal, for water). Capture rays ignore hits closer than the
/// tracer's 1 mm ray epsilon, so a point on or within a millimetre of a wall
/// would capture through it. A point is crowded on a side when a step this
/// long along either in-plane axis ([`Facing::in_plane_axes`]: ±X or ±Z when
/// up) lands in solid or outside the hull; [`PointClassifier::settle`] moves
/// a crowded point this far off the crowding side, and
/// [`PointClassifier::fault`] counts a point still crowded as
/// [`PointFault::Crowded`].
pub(crate) const CAPTURE_CLEARANCE_M: f64 = 0.01;
/// A centroid within this in-plane distance of a face counts as over it, so
/// one lying on the shared edge of two pieces stays put.
const OVER_FACE_EPSILON_M: f64 = 1.0e-6;

/// In-plane area centroid of `faces`, [`CAPTURE_LIFT_M`] off `plane` along
/// their facing's normal (above it, for water). A centroid not over any of
/// them moves to the nearest point on them, inset by
/// [`NEAREST_POINT_INSET_M`]. `faces` is non-empty and of one facing.
pub(crate) fn capture_point_over(faces: &[&ReflectorFace], plane: f64) -> DVec3 {
    // Content order, not face order: the sums and the nearest-face tie read
    // the same faces in the same order however a re-save numbers them.
    let mut faces = faces.to_vec();
    faces.sort_by(|a, b| a.geometry.content_cmp(&b.geometry));
    let faces = faces.as_slice();
    let facing = faces[0].facing;
    let mut area = 0.0;
    let mut weighted = DVec2::ZERO;
    for face in faces {
        let g = &face.geometry;
        area += g.area;
        weighted += facing.project(g.centroid) * g.area;
    }
    let centroid = weighted / area;
    let mut nearest: Option<(f64, DVec2, &ReflectorFace)> = None;
    for face in faces {
        let (point, distance) = nearest_point_on_polygon(centroid, &face.outline);
        // Strict: ties go to the earlier face in content order, so the
        // point is order-stable however the faces are numbered.
        if nearest.is_none_or(|(best, ..)| distance < best) {
            nearest = Some((distance, point, face));
        }
    }
    let (distance, on_face, face) = nearest.expect("a capture point needs at least one face");
    let in_plane = if distance <= OVER_FACE_EPSILON_M {
        centroid
    } else {
        let toward = facing.project(face.geometry.centroid) - on_face;
        let length = toward.length();
        if length > 0.0 {
            on_face + toward * (NEAREST_POINT_INSET_M / length).min(0.5)
        } else {
            on_face
        }
    };
    facing.lift(in_plane, plane + CAPTURE_LIFT_M)
}

/// The point of polygon `outline` (in-plane coordinates) nearest `p`, and
/// the distance to it; 0 inside.
pub(crate) fn nearest_point_on_polygon(p: DVec2, outline: &[DVec2]) -> (DVec2, f64) {
    if contains(outline, p) {
        return (p, 0.0);
    }
    let mut best = (p, f64::INFINITY);
    for (i, &a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        let edge = b - a;
        let t = if edge.length_squared() > 0.0 {
            ((p - a).dot(edge) / edge.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = a + edge * t;
        let distance = q.distance(p);
        if distance < best.1 {
            best = (q, distance);
        }
    }
    best
}

/// Even-odd containment; boundary points are left to the distance test.
fn contains(outline: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    for (i, &a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if p.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Why a capture point cannot hold a probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointFault {
    InSolid,
    /// In open space within [`CAPTURE_CLEARANCE_M`] of a wall, and no move
    /// that far off it stays in the box and over its faces, or clears walls
    /// along the other axis.
    Crowded,
    /// In open space within [`CAPTURE_CLEARANCE_M`] of walls on both sides
    /// of an axis, or between walls closer than twice that, so a move off
    /// one lands within it of the other.
    Wedged,
    /// Inside a brush of this fluid entity, the probe's own included.
    InFluid(u32),
    OutsideHull,
}

impl fmt::Display for PointFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InSolid => write!(f, "in solid"),
            Self::Crowded => write!(
                f,
                "too close to a wall to move clear of it within its box and in front of its faces"
            ),
            Self::Wedged => write!(f, "too close to walls on both sides to move clear of them"),
            Self::InFluid(entity) => write!(f, "inside fluid entity {entity}"),
            Self::OutsideHull => write!(f, "outside the hull"),
        }
    }
}

/// The drop tests a capture point must pass, against the compiler BSP the
/// SH bake validates its probes with, and the fluid brushes of id 52.
pub(crate) struct PointClassifier<'a> {
    tree: &'a BspTree,
    /// Empty leaves the exterior flood fill reached: outside the hull.
    exterior: &'a HashSet<usize>,
    fluids: Vec<(u32, &'a [EnvironmentBrush])>,
}

impl<'a> PointClassifier<'a> {
    pub(crate) fn new(
        tree: &'a BspTree,
        exterior: &'a HashSet<usize>,
        volumes: &'a EnvironmentVolumesSection,
    ) -> Self {
        Self {
            tree,
            exterior,
            fluids: volumes
                .volumes
                .iter()
                .filter(|volume| !volume.fluid.is_empty())
                .map(|volume| (volume.source_entity, volume.brushes.as_slice()))
                .collect(),
        }
    }

    /// Where a probe whose capture point comes out at `raw` captures: the
    /// point as stored, clamped to its box (`box_min..box_max`), moved clear
    /// of a wall it crowds; or the point and fault that drop it.
    ///
    /// `raw` itself in solid, outside the hull or inside a fluid drops with
    /// that fault, as does the stored point when the clamp moves it into one.
    /// A stored point crowded on one side of an in-plane axis of `faces`'
    /// facing (X and Z for water) moves [`CAPTURE_CLEARANCE_M`] toward the
    /// other, on each axis independently; the step back toward the wall then
    /// lands on the point it moved from, which is clear, so a move leaves it
    /// at least that far off the wall. The move must stay in the box and,
    /// from a point over `faces`, over `faces`: when it cannot, staying over
    /// them wins and the point drops as [`PointFault::Crowded`]; crowded on
    /// both sides of an axis, or moved within the clearance of a wall on the
    /// side it moved toward, it drops as [`PointFault::Wedged`]. Either is in
    /// open space, so neither reads as in solid. The moved point must
    /// otherwise pass [`Self::fault`] as stored. `faces` is non-empty and of
    /// one facing.
    pub(crate) fn settle(
        &self,
        raw: DVec3,
        box_min: Vec3,
        box_max: Vec3,
        faces: &[&ReflectorFace],
    ) -> Result<Vec3, (Vec3, PointFault)> {
        let facing = faces[0].facing;
        let axes = facing.in_plane_axes();
        if let Some(fault) = self.own_fault(raw) {
            return Err((raw.as_vec3(), fault));
        }
        let stored = raw.as_vec3().clamp(box_min, box_max);
        let point = stored.as_dvec3();
        if let Some(fault) = self.own_fault(point) {
            return Err((stored, fault));
        }
        let mut nudge = DVec3::ZERO;
        for axis in axes {
            match (self.crowded(point, axis), self.crowded(point, -axis)) {
                (false, false) => {}
                (true, false) => nudge -= axis * CAPTURE_CLEARANCE_M,
                (false, true) => nudge += axis * CAPTURE_CLEARANCE_M,
                (true, true) => return Err((stored, PointFault::Wedged)),
            }
        }
        if nudge == DVec3::ZERO {
            return Ok(stored);
        }
        let moved = (point + nudge).as_vec3();
        let in_box = moved.cmpge(box_min).all() && moved.cmple(box_max).all();
        let keeps_faces =
            !over_faces(point, faces, &facing) || over_faces(moved.as_dvec3(), faces, &facing);
        if !in_box || !keeps_faces {
            return Err((stored, PointFault::Crowded));
        }
        let landed = moved.as_dvec3();
        // Crowded from the side it moved toward, it lies between walls closer
        // than twice the clearance: no move clears both.
        let wedged = || {
            axes.into_iter().any(|axis| {
                let along = nudge.dot(axis);
                along != 0.0 && self.crowded(landed, axis * along.signum())
            })
        };
        match self.fault(landed, &facing) {
            None => Ok(moved),
            Some(PointFault::Crowded) if wedged() => Err((stored, PointFault::Wedged)),
            Some(fault) => Err((moved, fault)),
        }
    }

    /// The first fault of `point`, solid before hull before crowding before
    /// fluid; `None` when it can hold a probe. A point crowded on any side in
    /// `facing`'s plane (see [`CAPTURE_CLEARANCE_M`]) is
    /// [`PointFault::Crowded`].
    pub(crate) fn fault(&self, point: DVec3, facing: &Facing) -> Option<PointFault> {
        let [u, v] = facing.in_plane_axes();
        match self.leaf_fault(point) {
            Some(fault) => Some(fault),
            None if [u, -u, v, -v]
                .into_iter()
                .any(|step| self.crowded(point, step)) =>
            {
                Some(PointFault::Crowded)
            }
            None => self.fluid_fault(point),
        }
    }

    /// The fault of `point` itself, without the clearance.
    fn own_fault(&self, point: DVec3) -> Option<PointFault> {
        self.leaf_fault(point).or_else(|| self.fluid_fault(point))
    }

    /// In solid, then outside the hull, by the leaf holding `point`.
    fn leaf_fault(&self, point: DVec3) -> Option<PointFault> {
        if self.tree.leaves.is_empty() {
            return None;
        }
        let leaf = find_leaf_for_point(self.tree, point);
        if self.tree.leaves[leaf].is_solid {
            Some(PointFault::InSolid)
        } else if self.exterior.contains(&leaf) {
            Some(PointFault::OutsideHull)
        } else {
            None
        }
    }

    /// Whether a [`CAPTURE_CLEARANCE_M`] step from `point` along unit `step`
    /// lands in solid or outside the hull.
    fn crowded(&self, point: DVec3, step: DVec3) -> bool {
        self.leaf_fault(point + step * CAPTURE_CLEARANCE_M)
            .is_some()
    }

    fn fluid_fault(&self, point: DVec3) -> Option<PointFault> {
        self.fluids
            .iter()
            .find(|(_, brushes)| brushes.iter().any(|brush| brush_contains(brush, point)))
            .map(|&(entity, _)| PointFault::InFluid(entity))
    }
}

/// Whether `point` lies over any of `faces` in `facing`'s plane: in front
/// of one, measured in that plane (horizontally, for water).
fn over_faces(point: DVec3, faces: &[&ReflectorFace], facing: &Facing) -> bool {
    let p = facing.project(point);
    faces
        .iter()
        .any(|face| nearest_point_on_polygon(p, &face.outline).1 <= OVER_FACE_EPSILON_M)
}

/// Inside when `dot(p, n) - d <= 0` for every plane, as id 52 defines it.
fn brush_contains(brush: &EnvironmentBrush, p: DVec3) -> bool {
    let lo = DVec3::from(brush.aabb_min.map(f64::from));
    let hi = DVec3::from(brush.aabb_max.map(f64::from));
    if p.cmplt(lo).any() || p.cmpgt(hi).any() {
        return false;
    }
    brush.planes.iter().all(|plane| {
        DVec3::from(plane.normal.map(f64::from)).dot(p) - f64::from(plane.distance) <= 0.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflection_probes::placement_test_fixtures::{
        PlacementFixture, box_brush, engine, engine_box, fluid, sealed_room,
    };

    fn square(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<DVec2> {
        vec![
            DVec2::new(x0, z0),
            DVec2::new(x0, z1),
            DVec2::new(x1, z1),
            DVec2::new(x1, z0),
        ]
    }

    #[test]
    fn nearest_point_is_the_point_itself_inside_and_the_closest_edge_point_outside() {
        let outline = square(0.0, 0.0, 2.0, 1.0);
        assert_eq!(
            nearest_point_on_polygon(DVec2::new(1.0, 0.5), &outline),
            (DVec2::new(1.0, 0.5), 0.0)
        );
        let (q, d) = nearest_point_on_polygon(DVec2::new(3.0, 0.25), &outline);
        assert!((q - DVec2::new(2.0, 0.25)).length() < 1e-12 && (d - 1.0).abs() < 1e-12);
        let (q, _) = nearest_point_on_polygon(DVec2::new(-1.0, -1.0), &outline);
        assert!((q - DVec2::ZERO).length() < 1e-12, "a corner");
        // On an edge reads as over it.
        let (_, d) = nearest_point_on_polygon(DVec2::new(2.0, 0.5), &outline);
        assert!(d <= OVER_FACE_EPSILON_M);
    }

    // Regression: a point moved off one wall into a gap narrower than twice
    // the clearance landed crowded by the other wall and dropped as Crowded,
    // though its move stayed in its box and over its water.
    #[test]
    fn settle_drops_a_point_between_walls_closer_than_two_clearances_as_wedged() {
        // Two blocks hanging 1.5 mm above a pool, the west one's east face at
        // x = 144, the east one's west face at `east`; the point 2 mm over the
        // water stands level with them, 0.3 units (7.62 mm) east of the west
        // block, so it is crowded by that block alone.
        let settle = |east: f64| {
            let mut world = sealed_room([0.0, 0.0, 0.0], [512.0, 256.0, 192.0]);
            world.push(box_brush([112.0, 112.0, 32.059], [144.0, 144.0, 192.0]));
            world.push(box_brush([east, 112.0, 32.059], [176.0, 144.0, 192.0]));
            let pool = box_brush([64.0, 64.0, 0.0], [192.0, 192.0, 32.0]);
            let fixture = PlacementFixture::compile(&world, &[fluid("water", &[pool])]);
            let classifier =
                PointClassifier::new(&fixture.tree, &fixture.exterior, &fixture.environment);
            let faces = fixture.up_faces();
            let water: Vec<&ReflectorFace> = faces.iter().collect();
            let (box_min, box_max) = engine_box([48.0, 48.0, 0.0], [216.0, 208.0, 96.0]);
            let raw = engine([144.3, 128.0, 32.0]) + DVec3::Y * CAPTURE_LIFT_M;
            assert_eq!(
                classifier.fault(raw, &Facing::Up),
                Some(PointFault::Crowded)
            );
            (
                raw,
                classifier.settle(raw, box_min.as_vec3(), box_max.as_vec3(), &water),
            )
        };

        // A 0.75-unit (19.05 mm) gap: the move east lands 1.43 mm from the
        // east block.
        let (raw, settled) = settle(144.75);
        assert_eq!(settled, Err((raw.as_vec3(), PointFault::Wedged)));

        // A 1.5-unit (38.1 mm) gap: the move east clears both blocks. East is
        // lower engine z.
        let (raw, settled) = settle(145.5);
        let moved = settled.expect("a point in a wide enough gap moves clear");
        let expected = raw - DVec3::Z * CAPTURE_CLEARANCE_M;
        assert!(
            (moved.as_dvec3() - expected).abs().max_element() < 1e-5,
            "{moved}"
        );
    }
}
