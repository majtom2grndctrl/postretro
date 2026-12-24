// Clearance for paths the vertex repair (`clearance`) gives up on: corners whose
// portals crowd closer than the disks round their endpoints, as erosion cuts
// every corner of a baked floor and as a ramp's cell-wide regions line its side.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;

use super::{FunnelEndpoint, FunnelGate, NavPath, funnel, segment_point_distance_xz};
use crate::nav::{NavGraph, distance_xz};

/// Slack on the same side of every clearance test.
const EPS: f32 = 1.0e-5;

/// Inserted points stand this much outside the clearance radius, so a chord
/// between two of them round one endpoint still clears it.
const STANDOFF: f32 = 1.05;

/// Pushes one point may take to leave every disk. Two disks on one side take a
/// few; two on opposite sides never let go, and there is no way through.
const MAX_PUSHES: usize = 32;

/// The route from `start` to `goal` through `portals`, `clearance` from every
/// portal endpoint at the navmesh's edge, or `None` where the corridor is
/// narrower than that. A portal endpoint with walkable ground all round it is
/// only a seam between regions, and the path may run over it.
///
/// Each point the path cuts closest to an endpoint moves straight away from it,
/// which carries the path along a row of overlapping disks instead of round
/// each. Every turn is mandatory.
pub(super) fn round_corners(
    graph: &NavGraph,
    start: Vec3,
    goal: Vec3,
    portals: &[(Vec3, Vec3)],
    clearance: f32,
) -> Option<NavPath> {
    let corners = Corners {
        walls: portals
            .iter()
            .flat_map(|&(left, right)| [(left, right), (right, left)])
            .filter(|&(end, _)| is_at_edge(graph, end))
            .map(|(end, other)| (end, flat_direction(end, other)))
            .collect(),
        ends: portals.iter().flat_map(|&(l, r)| [l, r]).collect(),
        clearance,
    };
    let gates: Vec<FunnelGate> = portals.iter().map(|&portal| corners.gate(portal)).collect();
    let path = funnel(start, goal, &gates);
    let last = path.len().checked_sub(1).filter(|&last| last > 0)?;
    let mut points = Vec::with_capacity(path.len());
    let mut moved_ends = [false; 2];
    for (i, waypoint) in path.iter().enumerate() {
        let point = waypoint.point;
        // An end may lie in the eroded band beyond the corridor, so it moves
        // toward the way it is walked, not on into the wall.
        let toward = match i {
            0 => Some(path[1].point),
            _ if i == last => Some(path[last - 1].point),
            _ => None,
        };
        let clear = corners.pushed_clear(point, toward)?;
        if toward.is_some() {
            moved_ends[usize::from(i != 0)] = clear != point;
        }
        points.push(clear);
    }

    let mut inserts_left = 8 * corners.walls.len().max(1);
    let mut segment = 0;
    while segment + 1 < points.len() {
        let (start, end) = (points[segment], points[segment + 1]);
        let Some(closest) = corners.deepest_cut(start, end) else {
            segment += 1;
            continue;
        };
        inserts_left = inserts_left.checked_sub(1)?;
        let turn = corners.pushed_clear(closest, None)?;
        // A turn that lands on an end of its own chord bends nothing.
        if distance_xz(turn, start) < EPS || distance_xz(turn, end) < EPS {
            return None;
        }
        points.insert(segment + 1, turn);
    }
    corners.drop_needless_turns(&mut points);

    let mut mandatory = vec![true; points.len()];
    mandatory[0] = moved_ends[0];
    mandatory[points.len() - 1] = moved_ends[1];
    Some(NavPath {
        points,
        mandatory_waypoints: mandatory,
        crossings: Vec::new(),
        steepest_deg: 0.0,
        ride: None,
    })
}

/// Whether the navmesh ends at `point`: the four cells that meet there do not
/// all hold ground a portal joins to the next.
fn is_at_edge(graph: &NavGraph, point: Vec3) -> bool {
    let reach = 0.25 * graph.cell_size();
    let around = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| {
        let offset = Vec3::new(x, 0.0, z) * reach;
        (offset, graph.region_at(point + offset))
    });
    (0..around.len()).any(|i| {
        let (offset, region) = around[i];
        let (next_offset, next) = around[(i + 1) % around.len()];
        let (Some(region), Some(next)) = (region, next) else {
            return true;
        };
        let between = point + (offset + next_offset) * 0.5;
        region != next && !graph.joined_at(region, next, between)
    })
}

/// Unit XZ direction from `from` to `to`, zero where they stand on one spot.
fn flat_direction(from: Vec3, to: Vec3) -> Vec3 {
    Vec3::new(to.x - from.x, 0.0, to.z - from.z).normalize_or_zero()
}

/// What a path keeps clear of.
struct Corners {
    /// Each portal endpoint at the navmesh's edge, and the way into its portal.
    walls: Vec<(Vec3, Vec3)>,
    /// Every portal endpoint.
    ends: Vec<Vec3>,
    clearance: f32,
}

impl Corners {
    /// `portal` drawn in from its walls, onto one spot where it is too narrow.
    fn gate(&self, (left, right): (Vec3, Vec3)) -> FunnelGate {
        let width = distance_xz(left, right);
        let inset = |end: Vec3| {
            let walled = self.walls.iter().any(|&(wall, _)| wall == end);
            if walled { self.clearance } else { 0.0 }
        };
        let (from_left, from_right) = (inset(left), width - inset(right));
        let at = |along: f32| {
            let fraction = (along / width.max(f32::EPSILON)).clamp(0.0, 1.0);
            FunnelEndpoint::terminal(left.lerp(right, fraction))
        };
        if from_left <= from_right {
            FunnelGate {
                left: at(from_left),
                right: at(from_right),
            }
        } else {
            let middle = at(0.5 * (from_left.min(width) + from_right.max(0.0)));
            FunnelGate {
                left: middle,
                right: middle,
            }
        }
    }

    /// `point` moved out of every disk, away from the endpoint it is nearest
    /// each time. The first push heads `toward` a point if one is given.
    fn pushed_clear(&self, mut point: Vec3, mut toward: Option<Vec3>) -> Option<Vec3> {
        for _ in 0..MAX_PUSHES {
            let nearest = self
                .walls
                .iter()
                .map(|&(raw, interior)| (distance_xz(point, raw), raw, interior))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, raw, interior)) =
                nearest.filter(|(distance, ..)| distance + EPS < self.clearance)
            else {
                return Some(point);
            };
            let from = toward.take().unwrap_or(point);
            let away = Vec3::new(from.x - raw.x, 0.0, from.z - raw.z)
                .try_normalize()
                .unwrap_or(interior);
            let height = point.y;
            point = raw + away * (self.clearance * STANDOFF);
            point.y = height;
        }
        None
    }

    /// Where the chord cuts deepest into a disk, if it does.
    fn deepest_cut(&self, start: Vec3, end: Vec3) -> Option<Vec3> {
        let (distance, raw) = self
            .walls
            .iter()
            .map(|&(raw, _)| (segment_point_distance_xz(start, end, raw), raw))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        if distance + EPS >= self.clearance {
            return None;
        }
        let chord = Vec3::new(end.x - start.x, 0.0, end.z - start.z);
        let to_raw = Vec3::new(raw.x - start.x, 0.0, raw.z - start.z);
        let t = (to_raw.dot(chord) / chord.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
        Some(start.lerp(end, t))
    }

    /// Straighten turns the pushes left behind: one goes when the chord past it
    /// clears every disk and no endpoint lies between the two ways, so the path
    /// still passes each on the same side.
    fn drop_needless_turns(&self, points: &mut Vec<Vec3>) {
        let mut i = 1;
        while i + 1 < points.len() {
            let (before, turn, after) = (points[i - 1], points[i], points[i + 1]);
            if self.deepest_cut(before, after).is_none()
                && !self
                    .ends
                    .iter()
                    .any(|&end| in_triangle_xz(end, before, turn, after))
            {
                points.remove(i);
                i = i.saturating_sub(1).max(1);
            } else {
                i += 1;
            }
        }
    }
}

fn in_triangle_xz(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let side =
        |from: Vec3, to: Vec3| (to.x - from.x) * (p.z - from.z) - (to.z - from.z) * (p.x - from.x);
    let sides = [side(a, b), side(b, c), side(c, a)];
    sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0)
}
