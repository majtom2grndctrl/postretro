// Clearance for paths the vertex repair (`clearance`) gives up on: corners whose
// portals crowd closer than the disks round their endpoints, as erosion cuts
// every corner of a baked floor and as a ramp's cell-wide regions line its side.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;

use super::{FunnelEndpoint, FunnelGate, NavPath, funnel};
use crate::nav::{NavGraph, distance_xz};

/// Slack on the same side of every clearance test.
const EPS: f32 = 1.0e-5;

/// Inserted points stand this much outside a wall's disk, so a chord between two
/// of them round one endpoint still clears it.
const STANDOFF: f32 = 1.05;

/// Pushes one point may take to leave every disk, and turns a path may take
/// round one of them. A path that needs more is caught between two disks.
const MAX_PUSHES: usize = 16;
const MAX_TURNS: u8 = 8;

/// Shares of the clearance to try in turn. The bake keeps the mesh a body's
/// radius off every wall, so what is kept here is room to spare, and a route the
/// mesh joins is never refused for want of it: the last always succeeds.
const SHARES: [f32; 3] = [1.0, 0.5, 0.0];

/// The route from `start` to `goal` through `portals`, up to `clearance` from
/// every portal endpoint at the navmesh's edge. A portal endpoint with walkable
/// ground all round it is only a seam between regions, and the path may run over
/// it.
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
    let mut corners = Corners::of(graph, portals, clearance);
    SHARES.iter().find_map(|&share| {
        corners.share = share;
        corners.round(start, goal, portals)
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

/// A portal endpoint at the navmesh's edge.
struct Wall {
    at: Vec3,
    /// Unit XZ direction into its portal.
    interior: Vec3,
    /// How far a path keeps from it: half its portal where that is narrow, so a
    /// neck is walked down its middle.
    radius: f32,
}

/// What a path keeps clear of.
struct Corners<'a> {
    graph: &'a NavGraph,
    walls: Vec<Wall>,
    /// Every portal endpoint.
    ends: Vec<Vec3>,
    /// How far over or under a path a wall may be and still stand beside it,
    /// not on the floor above or below.
    level: f32,
    /// The share of each wall's radius to keep.
    share: f32,
}

/// Where a chord cuts deepest into a wall's disk.
struct Cut {
    wall: usize,
    point: Vec3,
    /// What to head for to leave the disk.
    aside: Vec3,
}

impl<'a> Corners<'a> {
    fn of(graph: &'a NavGraph, portals: &[(Vec3, Vec3)], clearance: f32) -> Self {
        let mut walls: Vec<Wall> = Vec::with_capacity(2 * portals.len());
        for &(left, right) in portals {
            let walled = [left, right].map(|end| is_at_edge(graph, end));
            let radius = if walled == [true; 2] {
                clearance.min(0.5 * distance_xz(left, right))
            } else {
                clearance
            };
            for (at, other, _) in [(left, right, walled[0]), (right, left, walled[1])]
                .into_iter()
                .filter(|&(.., walled)| walled)
            {
                // Neighbouring portals share their endpoints.
                let shared = walls.iter().rposition(|wall| wall.at == at);
                match shared {
                    Some(shared) => walls[shared].radius = walls[shared].radius.min(radius),
                    None => walls.push(Wall {
                        at,
                        interior: flat_direction(at, other),
                        radius,
                    }),
                }
            }
        }
        let steepest = graph.agent.max_slope_deg.to_radians().tan();
        Self {
            graph,
            walls,
            ends: portals.iter().flat_map(|&(l, r)| [l, r]).collect(),
            level: graph.agent.step_height + clearance * steepest,
            share: 1.0,
        }
    }

    /// `None` where the path does not settle clear of the walls.
    fn round(&self, start: Vec3, goal: Vec3, portals: &[(Vec3, Vec3)]) -> Option<NavPath> {
        let gates: Vec<FunnelGate> = portals.iter().map(|&portal| self.gate(portal)).collect();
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
            let clear = self.pushed_clear(point, toward)?;
            if toward.is_some() {
                moved_ends[usize::from(i != 0)] = clear != point;
            }
            points.push(clear);
        }

        let mut turns = vec![0; self.walls.len()];
        let mut segment = 0;
        while segment + 1 < points.len() {
            let (start, end) = (points[segment], points[segment + 1]);
            let Some(cut) = self.deepest_cut(start, end) else {
                segment += 1;
                continue;
            };
            turns[cut.wall] += 1;
            let turn = self.pushed_clear(cut.point, Some(cut.aside))?;
            // A turn that lands on an end of its own chord bends nothing.
            let bends = distance_xz(turn, start) >= EPS && distance_xz(turn, end) >= EPS;
            if turns[cut.wall] > MAX_TURNS || !bends {
                return None;
            }
            points.insert(segment + 1, turn);
        }
        self.drop_needless_turns(&mut points);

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

    /// `portal` drawn in from its walls, onto one spot where it is too narrow.
    fn gate(&self, (left, right): (Vec3, Vec3)) -> FunnelGate {
        let width = distance_xz(left, right);
        let inset = |end: Vec3| {
            let wall = self.walls.iter().find(|wall| wall.at == end);
            wall.map_or(0.0, |wall| wall.radius * self.share)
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

    /// How far inside `wall`'s disk `point` lies, if it does.
    fn depth(&self, wall: &Wall, point: Vec3) -> Option<f32> {
        let depth = wall.radius * self.share - distance_xz(point, wall.at);
        (depth > EPS && (point.y - wall.at.y).abs() <= self.level).then_some(depth)
    }

    /// `point` moved out of every disk, away from the endpoint whose disk it is
    /// deepest in each time. The first push heads `toward` a point if one is
    /// given.
    fn pushed_clear(&self, mut point: Vec3, mut toward: Option<Vec3>) -> Option<Vec3> {
        for _ in 0..MAX_PUSHES {
            let deepest = self
                .walls
                .iter()
                .filter_map(|wall| Some((self.depth(wall, point)?, wall)))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, wall)) = deepest else {
                return Some(point);
            };
            let from = toward.take().unwrap_or(point);
            let away = Vec3::new(from.x - wall.at.x, 0.0, from.z - wall.at.z)
                .try_normalize()
                .unwrap_or(wall.interior);
            let height = point.y;
            point = wall.at + away * (wall.radius * self.share * STANDOFF);
            point.y = height;
        }
        None
    }

    fn deepest_cut(&self, start: Vec3, end: Vec3) -> Option<Cut> {
        let chord = Vec3::new(end.x - start.x, 0.0, end.z - start.z);
        let (_, wall, point) = self
            .walls
            .iter()
            .enumerate()
            .filter_map(|(index, wall)| {
                let along = (wall.at - start).dot(chord) / chord.length_squared().max(f32::EPSILON);
                let point = start.lerp(end, along.clamp(0.0, 1.0));
                Some((self.depth(wall, point)?, index, point))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        let at = self.walls[wall].at;
        let aside = if distance_xz(point, at) > EPS {
            point
        } else {
            self.beside(at, chord, point.y)
        };
        Some(Cut { wall, point, aside })
    }

    /// A point to one side of a chord that runs over a wall, on the side with
    /// ground to walk.
    fn beside(&self, at: Vec3, chord: Vec3, height: f32) -> Vec3 {
        let across = Vec3::new(-chord.z, 0.0, chord.x).normalize_or_zero() * self.graph.cell_size();
        let at = Vec3::new(at.x, height, at.z);
        let left = at + across * 0.5;
        if self.graph.region_at(left).is_some() {
            left
        } else {
            at - across * 0.5
        }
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
