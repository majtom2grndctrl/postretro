//! Whether a line, or the hull of a point set, reaches inside a convex solid.
//! See: context/lib/build_pipeline.md §Custom FGD (`blocking_volume`)

use glam::DVec3;

use crate::geometry_utils::{clip_winding_to_half_spaces, make_base_winding};
use crate::partition::Aabb;

/// How far a thing must reach into a solid to be in it, in metres. Map text is
/// read in `f32`, so two faces drawn flush can stand tens of microns apart far
/// from the origin. Well under the 1 mm a volume's brush must measure, so the
/// thinnest one still has an inside.
pub(crate) const CONTACT_M: f64 = 1.0e-4;

/// Four directions round an upright line. Turned off the grid, and off its
/// diagonals, so a face or a seam through the line leaves two on each side.
pub(crate) const AROUND: [DVec3; 4] = [
    DVec3::new(0.940, 0.0, 0.342),
    DVec3::new(-0.342, 0.0, 0.940),
    DVec3::new(-0.940, 0.0, -0.342),
    DVec3::new(0.342, 0.0, -0.940),
];

/// Slack for keeping a solid's own corners while its planes cut its faces out.
const CORNER_SLACK_M: f64 = 1.0e-9;

/// Hulls this near share a point: rounding, far under [`CONTACT_M`].
const MEETING_M: f64 = 1.0e-6;

/// Bounds [`hulls_meet`] against a stall by rounding. Brushes settle in about
/// ten rounds.
const MAX_ROUNDS: usize = 64;

/// The space behind a set of planes.
pub(crate) struct ConvexSolid {
    /// Unit normals facing out: inside is where every `normal · p - distance`
    /// is negative.
    planes: Vec<(DVec3, f64)>,
    /// Corners of the solid with every face moved in by [`CONTACT_M`]. A hull
    /// that only touches the solid stays at least that far from them all.
    core: Vec<DVec3>,
    core_bounds: Aabb,
}

impl ConvexSolid {
    /// From outward planes, `normal · p = distance`.
    pub(crate) fn new(planes: impl IntoIterator<Item = (DVec3, f64)>) -> Self {
        let planes: Vec<(DVec3, f64)> = planes
            .into_iter()
            .map(|(normal, distance)| {
                let length = normal.length();
                (normal / length, distance / length)
            })
            .collect();
        let mut core = Vec::new();
        for (index, &(normal, distance)) in planes.iter().enumerate() {
            let others: Vec<(DVec3, f64)> = planes
                .iter()
                .enumerate()
                .filter(|&(other, _)| other != index)
                .map(|(_, &(normal, distance))| (-normal, CONTACT_M - distance))
                .collect();
            let face = make_base_winding(normal, distance - CONTACT_M);
            core.extend(
                clip_winding_to_half_spaces(face, &others, CORNER_SLACK_M).unwrap_or_default(),
            );
        }
        let mut core_bounds = Aabb::empty();
        for &corner in &core {
            core_bounds.expand_point(corner);
        }
        Self {
            planes,
            core,
            core_bounds,
        }
    }

    /// Whether more than [`CONTACT_M`] of the line from `from` to `to` is
    /// inside.
    pub(crate) fn holds_line(&self, from: DVec3, to: DVec3) -> bool {
        let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
        for &(normal, distance) in &self.planes {
            let start = normal.dot(from) - distance;
            let end = normal.dot(to) - distance;
            if start > 0.0 && end > 0.0 {
                return false;
            }
            if start > 0.0 {
                enter = enter.max(start / (start - end));
            } else if end > 0.0 {
                leave = leave.min(start / (start - end));
            }
        }
        (leave - enter) * from.distance(to) > CONTACT_M
    }

    /// Cheap first: whether anything within `bounds` could be inside.
    pub(crate) fn may_meet(&self, bounds: &Aabb) -> bool {
        self.core_bounds.intersects(bounds)
    }

    /// Whether the convex hull of `points` reaches inside. One that only
    /// touches a face, an edge or a corner does not.
    pub(crate) fn meets_hull(&self, points: &[DVec3]) -> bool {
        hulls_meet(&self.core, points)
    }
}

/// Whether the convex hulls of two point sets share a point. Gilbert, Johnson
/// and Keerthi's method: the hulls meet where the hull of all differences
/// between their points holds the origin, and each round either steps nearer
/// the origin or finds a plane with the whole hull beyond it. It needs no faces
/// or edges, so a hull may be flat, or have points inside it.
fn hulls_meet(one: &[DVec3], other: &[DVec3]) -> bool {
    let (Some(&a), Some(&b)) = (one.first(), other.first()) else {
        return false;
    };
    let mut simplex = vec![a - b];
    for _ in 0..MAX_ROUNDS {
        let (nearest, part) = nearest_part(&simplex);
        if nearest.length_squared() <= MEETING_M * MEETING_M {
            return true;
        }
        let (Some(a), Some(b)) = (farthest(one, -nearest), farthest(other, nearest)) else {
            return false;
        };
        let corner = a - b;
        if corner.dot(nearest) > 0.0 {
            return false;
        }
        simplex = part;
        simplex.push(corner);
    }
    true
}

fn farthest(points: &[DVec3], direction: DVec3) -> Option<DVec3> {
    points
        .iter()
        .copied()
        .max_by(|a, b| a.dot(direction).total_cmp(&b.dot(direction)))
}

/// The point of a simplex nearest the origin, and the corners it lies between.
/// `simplex` has one to four corners.
fn nearest_part(simplex: &[DVec3]) -> (DVec3, Vec<DVec3>) {
    let mut best = (simplex[0], vec![simplex[0]]);
    for chosen in 1_u32..1 << simplex.len() {
        let part: Vec<DVec3> = simplex
            .iter()
            .enumerate()
            .filter(|&(index, _)| chosen & (1 << index) != 0)
            .map(|(_, &corner)| corner)
            .collect();
        let shares = origin_shares(&part);
        let total: f64 = shares.iter().sum();
        // False for a part with no extent too, whose shares divide to NaN; the
        // smaller parts answer for it.
        let is_over_part = shares.iter().all(|share| share / total >= 0.0);
        if !is_over_part {
            continue;
        }
        let nearest = if part.len() == 4 {
            DVec3::ZERO
        } else {
            part.iter()
                .zip(&shares)
                .map(|(&corner, share)| corner * (share / total))
                .sum::<DVec3>()
        };
        if nearest.length_squared() < best.0.length_squared() {
            best = (nearest, part);
        }
    }
    best
}

/// How much each corner weighs in the point nearest the origin on the line,
/// plane or space through all of them, unscaled. The point lies between the
/// corners when all weights have one sign.
fn origin_shares(corners: &[DVec3]) -> Vec<f64> {
    let volume = |a: DVec3, b: DVec3, c: DVec3| a.dot(b.cross(c));
    match *corners {
        [_] => vec![1.0],
        [a, b] => vec![b.dot(b - a), a.dot(a - b)],
        [a, b, c] => {
            let normal = (b - a).cross(c - a);
            vec![
                volume(normal, b, c),
                volume(normal, c, a),
                volume(normal, a, b),
            ]
        }
        [a, b, c, d] => vec![
            volume(b, c, d),
            -volume(a, c, d),
            volume(a, b, d),
            -volume(a, b, c),
        ],
        _ => unreachable!("a simplex in space has one to four corners"),
    }
}

#[cfg(test)]
#[path = "convex_overlap/tests.rs"]
mod tests;
