// Convex leaves (plane sets with bounds) and the contents mask that filters queries over them.
// See: context/lib/entity_model.md §7 (Environment Volumes)

use std::ops::{BitOr, BitOrAssign};

use glam::Vec3;

use crate::bvh::line_overlaps_box;
use crate::polytope;

/// Leaf bounds are widened by this relative margin so rounding in a supplied
/// AABB can never reject a point or line the planes contain.
const BOUNDS_RELATIVE_PAD: f32 = 1.0e-5;

/// Which regional fields a volume carries. A query names the fields it wants and
/// never sees a volume whose contents miss all of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ContentsMask(u32);

impl ContentsMask {
    pub const EMPTY: Self = Self(0);
    pub const FLUID: Self = Self(1 << 0);
    pub const GRAVITY: Self = Self(1 << 1);
    pub const PUSH: Self = Self(1 << 2);

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Every bit of `other` is set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// At least one bit is shared.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for ContentsMask {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl BitOrAssign for ContentsMask {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.union(rhs);
    }
}

/// One bounding plane of a convex leaf, in engine space. The leaf's interior is
/// the side where `dot(p, normal) - distance <= 0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeafPlane {
    pub normal: Vec3,
    pub distance: f32,
}

impl LeafPlane {
    /// Signed distance of `point` from the plane (scaled by the normal's length);
    /// positive is outside.
    pub fn side(&self, point: Vec3) -> f32 {
        self.normal.dot(point) - self.distance
    }
}

/// A convex solid: the intersection of its planes' inner half-spaces. The AABB
/// encloses the solid and is used only to prefilter queries; containment is
/// decided by the planes.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvexLeaf {
    pub planes: Vec<LeafPlane>,
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
}

impl ConvexLeaf {
    /// A point lies inside when it is on the inner side of every plane. A point
    /// exactly on a face counts as inside.
    pub fn contains_point(&self, point: Vec3) -> bool {
        self.planes.iter().all(|plane| plane.side(point) <= 0.0)
    }

    /// Exact volume of the convex solid, in cubic metres: the AABB box clipped by
    /// every plane, then split into tetrahedra about an interior point. A plane
    /// set that encloses nothing has zero volume.
    pub fn volume(&self) -> f32 {
        polytope::clipped_box_volume(&self.planes, self.aabb_min, self.aabb_max)
    }

    /// The solid's faces as convex polygons, wound outward: the AABB box clipped
    /// by every plane, so the bounds must enclose the solid. A face thinner than
    /// a tenth of a millimetre is rounding residue and is left out; a plane set
    /// that encloses nothing has no faces.
    pub fn faces(&self) -> Vec<Vec<Vec3>> {
        polytope::clipped_box_faces(&self.planes, self.aabb_min, self.aabb_max)
    }

    /// The smallest normalized inward plane distance at `point`: positive
    /// inside, zero on the boundary, negative outside. Conservative both ways:
    /// its magnitude never exceeds the true distance to the solid's boundary.
    /// A plane with a zero or non-finite normal bounds nothing and is skipped.
    pub(crate) fn plane_depth(&self, point: Vec3) -> f32 {
        self.planes
            .iter()
            .filter_map(|plane| {
                let length = plane.normal.length();
                (length > 0.0 && length.is_finite()).then(|| -plane.side(point) / length)
            })
            .fold(f32::INFINITY, f32::min)
    }

    /// The leaf's bounds widened by [`BOUNDS_RELATIVE_PAD`] of their largest
    /// coordinate (at least 1 m's worth): the bounds the query tree indexes.
    pub(crate) fn padded_bounds(&self) -> (Vec3, Vec3) {
        let pad = BOUNDS_RELATIVE_PAD
            * self
                .aabb_min
                .abs()
                .max(self.aabb_max.abs())
                .max_element()
                .max(1.0);
        (
            self.aabb_min - Vec3::splat(pad),
            self.aabb_max + Vec3::splat(pad),
        )
    }

    /// Whether the segment `origin + t * dir`, `t` in `[t_min, t_max]`, meets
    /// this leaf's padded bounds: the tree's own leaf test, so a scan of one
    /// volume's brushes clips exactly the brushes a tree walk would hand it.
    /// A brush failing it has no interval along the segment.
    pub(crate) fn line_may_meet(&self, origin: Vec3, dir: Vec3, t_min: f32, t_max: f32) -> bool {
        let (min, max) = self.padded_bounds();
        line_overlaps_box(origin, dir, t_min, t_max, min, max)
    }

    /// Whether `point` lies within `reach` of this leaf's bounds on every axis.
    pub(crate) fn bounds_within(&self, point: Vec3, reach: f32) -> bool {
        point.cmpge(self.aabb_min - Vec3::splat(reach)).all()
            && point.cmple(self.aabb_max + Vec3::splat(reach)).all()
    }

    /// Whether `point` is within `epsilon` of this leaf: inside its bounds
    /// widened by `epsilon`, and no plane farther than `epsilon` outside. The
    /// seam test for a gap between two intervals of one union along a line.
    pub(crate) fn is_near(&self, point: Vec3, epsilon: f32) -> bool {
        self.bounds_within(point, epsilon) && self.plane_depth(point) >= -epsilon
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::axis_box;

    fn unit_box_leaf() -> ConvexLeaf {
        axis_box(Vec3::ZERO, Vec3::ONE)
    }

    #[test]
    fn convex_leaf_reports_inside_on_face_and_outside() {
        let leaf = unit_box_leaf();
        assert!(leaf.contains_point(Vec3::splat(0.5)), "strictly inside");
        assert!(
            leaf.contains_point(Vec3::new(1.0, 0.5, 0.5)),
            "exactly on a face counts as inside"
        );
        assert!(
            !leaf.contains_point(Vec3::new(1.0 + 1.0e-4, 0.5, 0.5)),
            "just outside a face is outside"
        );
    }

    #[test]
    fn convex_leaf_volume_matches_box_and_tilted_cut() {
        const EPS: f32 = 1.0e-4;
        let leaf = axis_box(Vec3::new(-1.0, 0.0, 2.0), Vec3::new(3.0, 2.0, 5.0));
        assert!((leaf.volume() - 24.0).abs() < EPS, "4 x 2 x 3 box");

        // A diagonal plane x + y <= 1 halves the unit cube's XY cross-section.
        let mut wedge = unit_box_leaf();
        wedge.planes.push(LeafPlane {
            normal: Vec3::new(1.0, 1.0, 0.0).normalize(),
            distance: 1.0 / 2.0_f32.sqrt(),
        });
        assert!((wedge.volume() - 0.5).abs() < EPS, "half cube wedge");

        // Corner tetrahedron x + y + z <= 1 inside the unit cube: volume 1/6.
        let mut tetra = unit_box_leaf();
        tetra.planes.push(LeafPlane {
            normal: Vec3::ONE.normalize(),
            distance: 1.0 / 3.0_f32.sqrt(),
        });
        assert!(
            (tetra.volume() - 1.0 / 6.0).abs() < EPS,
            "corner tetrahedron"
        );
    }

    #[test]
    fn convex_leaf_with_disjoint_planes_has_zero_volume() {
        let mut empty = unit_box_leaf();
        empty.planes.push(LeafPlane {
            normal: Vec3::X,
            distance: -1.0,
        });
        assert!(empty.volume().abs() < 1.0e-6);
    }

    fn face_normal(face: &[Vec3]) -> Vec3 {
        (face[1] - face[0]).cross(face[2] - face[0]).normalize()
    }

    #[test]
    fn convex_leaf_faces_are_wound_outward_and_lie_on_its_planes() {
        // A box far from the origin, with one bottom edge cut away.
        let min = Vec3::new(120.0, 4.0, -300.0);
        let mut leaf = axis_box(min, min + Vec3::new(3.0, 2.0, 5.0));
        let normal = Vec3::new(-1.0, -1.0, 0.0).normalize();
        leaf.planes.push(LeafPlane {
            normal,
            distance: normal.dot(min + Vec3::X),
        });

        let faces = leaf.faces();
        assert_eq!(faces.len(), 7, "six box faces and the cut");
        for face in &faces {
            let outward = face_normal(face);
            let plane = leaf
                .planes
                .iter()
                .find(|plane| plane.normal.dot(outward) > 0.999)
                .expect("each face belongs to one plane and faces out of it");
            for &vertex in face {
                assert!(plane.side(vertex).abs() < 1.0e-3, "{vertex} off its plane");
            }
        }
    }

    #[test]
    fn convex_leaf_keeps_no_face_of_rounding_residue() {
        // A plane that shaves a hundredth of a millimetre off one edge.
        let mut leaf = unit_box_leaf();
        let normal = Vec3::new(1.0, 1.0, 0.0).normalize();
        leaf.planes.push(LeafPlane {
            normal,
            distance: normal.dot(Vec3::new(1.0, 1.0, 0.0)) - 1.0e-5,
        });
        assert_eq!(leaf.faces().len(), 6);
    }

    // Regression: a plane through a corner left that corner twice, and a fan of
    // the face then held triangles with no normal.
    #[test]
    fn no_face_repeats_a_corner_or_holds_one_on_a_straight_edge() {
        let far = Vec3::new(120.0, 4.0, -300.0);
        let mut shapes = Vec::new();
        for at in [Vec3::ZERO, far] {
            // Cut corner to corner in plan.
            let mut wedge = axis_box(at, at + Vec3::new(3.0, 2.0, 5.0));
            let normal = Vec3::new(5.0, 0.0, 3.0).normalize();
            wedge.planes.push(LeafPlane {
                normal,
                distance: normal.dot(at + Vec3::X * 3.0),
            });
            shapes.push(("wedge", wedge, 5, 6));
            // Upright walls turned off the grid, in bounds that touch them.
            for angle in [0.3_f32, std::f32::consts::FRAC_PI_4, 1.0] {
                let (sin, cos) = angle.sin_cos();
                let (along, aside) = (Vec3::new(cos, 0.0, sin), Vec3::new(-sin, 0.0, cos));
                let (long, thick) = (2.0, 0.1);
                let reach = (along * long).abs() + (aside * thick).abs() + Vec3::Y;
                let mut wall = axis_box(at - reach, at + reach);
                for (normal, half) in [(along, long), (aside, thick)] {
                    for normal in [normal, -normal] {
                        wall.planes.push(LeafPlane {
                            normal,
                            distance: normal.dot(at) + half,
                        });
                    }
                }
                shapes.push(("turned wall", wall, 6, 8));
            }
        }
        for (what, leaf, faces, corners) in shapes {
            let found = leaf.faces();
            assert_eq!(found.len(), faces, "{what}");
            let mut distinct: Vec<Vec3> = Vec::new();
            for face in &found {
                for index in 1..face.len() - 1 {
                    let (a, b, c) = (face[0], face[index], face[index + 1]);
                    let area = (b - a).cross(c - a).length() * 0.5;
                    assert!(area > 1.0e-3, "{what}: {a} {b} {c}");
                }
                for &corner in face {
                    if distinct.iter().all(|kept| kept.distance(corner) > 1.0e-3) {
                        distinct.push(corner);
                    }
                }
            }
            assert_eq!(distinct.len(), corners, "{what}");
        }
    }

    // Regression: an edge whose two ends stood a hair outside a plane, one of
    // them within the tolerance, was cut tens of metres past its end.
    #[test]
    fn no_corner_of_a_ramp_lies_outside_its_bounds() {
        const UNIT: f32 = 0.0254;
        let mut checked = 0;
        for step in 0..4000_i32 {
            // On an 8-unit grid, out to a few thousand units.
            let grid = |salt: i32, span: i32| ((step * salt) % span) as f32 * 8.0 * UNIT;
            let min = Vec3::new(grid(37, 512) - 52.0, grid(11, 40), grid(53, 512) - 52.0);
            let size = Vec3::splat(8.0 * UNIT) + Vec3::new(grid(7, 40), grid(5, 30), grid(13, 40));
            let max = min + size;
            let mut leaf = axis_box(min, max);
            // Its top slopes from one upper edge to the lower edge opposite.
            let normal = Vec3::new(size.y, size.x, 0.0).normalize();
            leaf.planes[2 + (step % 2) as usize] = LeafPlane {
                normal,
                distance: normal.dot(Vec3::new(min.x, max.y, max.z)),
            };
            leaf.planes.rotate_left((step % 6) as usize);
            for corner in leaf.faces().iter().flatten() {
                let outside = (*corner - corner.clamp(min, max)).length();
                assert!(
                    outside < 1.0e-3,
                    "{corner} is {outside} m outside {min}..{max}"
                );
                checked += 1;
            }
        }
        assert!(checked > 4000 * 12);
    }

    #[test]
    fn a_plane_set_enclosing_nothing_has_no_faces() {
        let mut leaf = unit_box_leaf();
        leaf.planes.push(LeafPlane {
            normal: Vec3::X,
            distance: -1.0,
        });
        assert!(leaf.faces().is_empty());
    }

    #[test]
    fn contents_mask_filters_by_shared_bits() {
        let carried = ContentsMask::FLUID | ContentsMask::GRAVITY;
        assert!(carried.contains(ContentsMask::GRAVITY));
        assert!(!carried.contains(ContentsMask::PUSH));
        assert!(carried.intersects(ContentsMask::GRAVITY | ContentsMask::PUSH));
        assert!(!carried.intersects(ContentsMask::PUSH));
        assert!(ContentsMask::EMPTY.is_empty());
    }
}
