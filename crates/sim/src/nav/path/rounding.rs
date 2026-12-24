// Clearance for paths the vertex repair (`clearance`) gives up on: corners whose
// portals crowd closer than the disks round their endpoints, as erosion cuts
// every corner of a baked floor and as a ramp's cell-wide regions line its side.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::Vec3;

use super::{FunnelEndpoint, FunnelGate, NavPath, edge_side, funnel, triangle_area_xz};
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

/// How near, in metres, two points on plan count as one: a corner two portals
/// share, or a portal's end a path runs over.
const TOUCH: f32 = 1.0e-3;

/// How far back along a path, in clearances, a portal may be crossed after the
/// one before it. Portals that meet at a seam are crossed in the other order on
/// its other side.
const ORDER_SLACK: f32 = 4.0;

/// The route from `start` to `goal` through `portals`, up to `clearance` from
/// every portal endpoint at the navmesh's edge. A portal endpoint with walkable
/// ground all round it is only a seam between regions, and the path may run over
/// it.
///
/// Each point the path cuts closest to an endpoint moves straight away from it,
/// which carries the path along a row of overlapping disks instead of round
/// each. A path that this carries past a wall, out of the corridor, is not taken.
/// Every turn is mandatory.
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
    /// Turns the path has taken round it.
    turns: u8,
}

/// The wall at `point`, no further than `level` over or under it. A portal's
/// height is the lowest floor along it, so on a slope two that share a corner
/// may differ.
fn wall_at(walls: &[Wall], point: Vec3, level: f32) -> Option<usize> {
    walls.iter().rposition(|wall| {
        distance_xz(wall.at, point) <= TOUCH && (wall.at.y - point.y).abs() <= level
    })
}

/// A point of a path, and how far along the pulled path it came from. A push
/// leaves the second alone: it says which floor the point is on.
#[derive(Clone, Copy)]
struct Stop {
    point: Vec3,
    along: f32,
}

/// The floor under the pulled path where it meets one portal.
struct Floor {
    along: f32,
    height: f32,
    /// The path crosses the portal. One that starts or ends off the mesh, past
    /// the portal's line, may not.
    crossed: bool,
}

/// What a path keeps clear of.
struct Corners<'a> {
    graph: &'a NavGraph,
    walls: Vec<Wall>,
    /// The pulled path's floor, portal by portal.
    floor: Vec<Floor>,
    /// How far over or under a path a wall may be and still stand beside it,
    /// not on the floor above or below.
    level: f32,
    /// How far back along a path a portal may be crossed after the one before.
    slack: f32,
    /// The share of each wall's radius to keep.
    share: f32,
}

/// Where a chord cuts deepest into a wall's disk.
struct Cut {
    wall: usize,
    stop: Stop,
    /// What to head for to leave the disk.
    aside: Vec3,
}

impl<'a> Corners<'a> {
    fn of(graph: &'a NavGraph, portals: &[(Vec3, Vec3)], clearance: f32) -> Self {
        let steepest = graph.agent.max_slope_deg.to_radians().tan();
        let level = graph.agent.step_height + clearance * steepest;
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
                match wall_at(&walls, at, level) {
                    Some(shared) => walls[shared].radius = walls[shared].radius.min(radius),
                    None => walls.push(Wall {
                        at,
                        interior: flat_direction(at, other),
                        radius,
                        turns: 0,
                    }),
                }
            }
        }
        Self {
            graph,
            walls,
            floor: Vec::with_capacity(portals.len()),
            level,
            slack: ORDER_SLACK * clearance,
            share: 1.0,
        }
    }

    /// `None` where the path does not settle clear of the walls, or settles
    /// past one.
    fn round(&mut self, start: Vec3, goal: Vec3, portals: &[(Vec3, Vec3)]) -> Option<NavPath> {
        let gates: Vec<FunnelGate> = portals.iter().map(|&portal| self.gate(portal)).collect();
        let path = funnel(start, goal, &gates);
        let last = path.len().checked_sub(1).filter(|&last| last > 0)?;
        self.lay_floor(&path, portals);
        let mut stops: Vec<Stop> = Vec::with_capacity(path.len());
        let mut moved_ends = [false; 2];
        let mut along = 0.0;
        for (i, waypoint) in path.iter().enumerate() {
            let point = waypoint.point;
            if i > 0 {
                along += distance_xz(path[i - 1].point, point);
            }
            // An end may lie in the eroded band beyond the corridor, so it moves
            // toward the way it is walked, not on into the wall.
            let toward = match i {
                0 => Some(path[1].point),
                _ if i == last => Some(path[last - 1].point),
                _ => None,
            };
            let clear = self.pushed_clear(Stop { point, along }, toward)?;
            if toward.is_some() {
                moved_ends[usize::from(i != 0)] = clear.point != point;
            }
            stops.push(clear);
        }

        for wall in &mut self.walls {
            wall.turns = 0;
        }
        let mut segment = 0;
        while segment + 1 < stops.len() {
            let (from, to) = (stops[segment], stops[segment + 1]);
            let Some(cut) = self.deepest_cut(from, to) else {
                segment += 1;
                continue;
            };
            let turn = self.pushed_clear(cut.stop, Some(cut.aside))?;
            // A turn that lands on an end of its own chord bends nothing.
            let bends = [from, to]
                .iter()
                .all(|end| distance_xz(turn.point, end.point) >= EPS);
            let turns = &mut self.walls[cut.wall].turns;
            *turns += 1;
            if *turns > MAX_TURNS || !bends {
                return None;
            }
            stops.insert(segment + 1, turn);
        }
        self.drop_needless_turns(&mut stops, portals);
        // At a share of 0 nothing moved: it is the pulled path itself.
        if self.share > 0.0 && !self.keeps_to_corridor(start, &stops, goal, portals) {
            return None;
        }

        let mut mandatory = vec![true; stops.len()];
        mandatory[0] = moved_ends[0];
        mandatory[stops.len() - 1] = moved_ends[1];
        Some(NavPath {
            points: stops.iter().map(|stop| stop.point).collect(),
            mandatory_waypoints: mandatory,
            crossings: Vec::new(),
            steepest_deg: 0.0,
            ride: None,
        })
    }

    /// Note the floor `path` has under it at each of `portals`.
    fn lay_floor(&mut self, path: &[FunnelEndpoint], portals: &[(Vec3, Vec3)]) {
        self.floor.clear();
        let mut walk = Walk::along(path.len(), |i| path[i].point, self.slack);
        for &portal in portals {
            let crossed = walk.cross(portal, None);
            self.floor.push(Floor {
                along: walk.reached,
                height: 0.5 * (portal.0.y + portal.1.y),
                crossed,
            });
        }
    }

    /// Whether the walk from `start` by `stops` to `goal` goes through every
    /// portal the pulled path does, past no wall at a portal's end.
    fn keeps_to_corridor(
        &self,
        start: Vec3,
        stops: &[Stop],
        goal: Vec3,
        portals: &[(Vec3, Vec3)],
    ) -> bool {
        // An end moved off a wall is still walked to from where the body stands.
        let point = |i: usize| match i.checked_sub(1) {
            None => start,
            Some(i) => stops.get(i).map_or(goal, |stop| stop.point),
        };
        let mut walk = Walk::along(stops.len() + 2, point, self.slack);
        portals
            .iter()
            .zip(&self.floor)
            .filter(|(_, floor)| floor.crossed)
            .all(|(&portal, _)| walk.cross(portal, Some(self.graph)))
    }

    /// `portal` drawn in from its walls, onto one spot where it is too narrow.
    fn gate(&self, (left, right): (Vec3, Vec3)) -> FunnelGate {
        let width = distance_xz(left, right);
        let inset = |end: Vec3| {
            wall_at(&self.walls, end, self.level)
                .map_or(0.0, |wall| self.walls[wall].radius * self.share)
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

    /// How far inside `wall`'s disk `stop` lies, if it does.
    fn depth(&self, wall: &Wall, stop: Stop) -> Option<f32> {
        let depth = wall.radius * self.share - distance_xz(stop.point, wall.at);
        (depth > EPS && self.stands_beside(wall, stop.along)).then_some(depth)
    }

    /// Whether `wall` is on the floor the path has under it at `along`, as the
    /// portals before and after tell it. The path's own height does not: it runs
    /// straight between turns, over whatever the ground does, and from the
    /// centre of the body at its ends.
    fn stands_beside(&self, wall: &Wall, along: f32) -> bool {
        let next = self.floor.partition_point(|floor| floor.along < along);
        let (low, high) = self.floor[next.saturating_sub(1)..]
            .iter()
            .take(if next == 0 { 1 } else { 2 })
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), floor| {
                (low.min(floor.height), high.max(floor.height))
            });
        (low - self.level..=high + self.level).contains(&wall.at.y)
    }

    /// `stop` moved out of every disk, away from the endpoint whose disk it is
    /// deepest in each time. The first push heads `toward` a point if one is
    /// given.
    fn pushed_clear(&self, mut stop: Stop, mut toward: Option<Vec3>) -> Option<Stop> {
        for _ in 0..MAX_PUSHES {
            let deepest = self
                .walls
                .iter()
                .filter_map(|wall| Some((self.depth(wall, stop)?, wall)))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, wall)) = deepest else {
                return Some(stop);
            };
            let from = toward.take().unwrap_or(stop.point);
            let away = Vec3::new(from.x - wall.at.x, 0.0, from.z - wall.at.z)
                .try_normalize()
                .unwrap_or(wall.interior);
            let height = stop.point.y;
            stop.point = wall.at + away * (wall.radius * self.share * STANDOFF);
            stop.point.y = height;
        }
        None
    }

    fn deepest_cut(&self, from: Stop, to: Stop) -> Option<Cut> {
        let (start, end) = (from.point, to.point);
        let chord = Vec3::new(end.x - start.x, 0.0, end.z - start.z);
        let (_, wall, stop) = self
            .walls
            .iter()
            .enumerate()
            .filter_map(|(index, wall)| {
                let share = (wall.at - start).dot(chord) / chord.length_squared().max(f32::EPSILON);
                let share = share.clamp(0.0, 1.0);
                let stop = Stop {
                    point: start.lerp(end, share),
                    along: from.along + (to.along - from.along) * share,
                };
                Some((self.depth(wall, stop)?, index, stop))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        let at = self.walls[wall].at;
        let aside = if distance_xz(stop.point, at) > EPS {
            stop.point
        } else {
            self.beside(at, chord)
        };
        Some(Cut { wall, stop, aside })
    }

    /// A point to one side of a chord that runs over a wall, on the side with
    /// ground to walk.
    fn beside(&self, at: Vec3, chord: Vec3) -> Vec3 {
        let across = Vec3::new(-chord.z, 0.0, chord.x).normalize_or_zero() * self.graph.cell_size();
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
    fn drop_needless_turns(&self, stops: &mut Vec<Stop>, portals: &[(Vec3, Vec3)]) {
        let mut i = 1;
        while i + 1 < stops.len() {
            let (before, after) = (stops[i - 1], stops[i + 1]);
            let ways = [before.point, stops[i].point, after.point];
            if self.deepest_cut(before, after).is_none()
                && !portals
                    .iter()
                    .any(|&(left, right)| in_triangle_xz(left, ways) || in_triangle_xz(right, ways))
            {
                stops.remove(i);
                i = i.saturating_sub(1).max(1);
            } else {
                i += 1;
            }
        }
    }
}

fn in_triangle_xz(p: Vec3, [a, b, c]: [Vec3; 3]) -> bool {
    let sides = [(a, b), (b, c), (c, a)].map(|(from, to)| triangle_area_xz(from, to, p));
    sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0)
}

/// A path followed from portal to portal.
struct Walk<P> {
    /// The path's points by index, `points` of them.
    point: P,
    points: usize,
    /// The first leg not wholly behind, and the distance walked to its start.
    leg: usize,
    leg_from: f32,
    /// The distance walked to the furthest portal crossed.
    reached: f32,
    slack: f32,
}

impl<P: Fn(usize) -> Vec3> Walk<P> {
    fn along(points: usize, point: P, slack: f32) -> Self {
        Self {
            point,
            points,
            leg: 0,
            leg_from: 0.0,
            reached: 0.0,
            slack,
        }
    }

    /// Walk on to where the path goes through `portal`, and say whether it does.
    /// `seams` is as for [`crossing`].
    fn cross(&mut self, portal: (Vec3, Vec3), seams: Option<&NavGraph>) -> bool {
        if edge_side(portal, portal.0).is_none() {
            // No width to miss.
            return true;
        }
        let earliest = self.reached - self.slack;
        let mut from = self.leg_from;
        for leg in self.leg..self.points.saturating_sub(1) {
            let (a, b) = ((self.point)(leg), (self.point)(leg + 1));
            let length = distance_xz(a, b);
            let at = crossing(portal, a, b, seams).map(|share| from + share * length);
            if let Some(at) = at.filter(|&at| at >= earliest) {
                self.reached = self.reached.max(at);
                return true;
            }
            from += length;
            if from < earliest {
                (self.leg, self.leg_from) = (leg + 1, from);
            }
        }
        false
    }
}

/// How much of the way from `a` to `b` lies before `portal`, where the segment
/// goes through it or touches it. With `seams` it may also pass beyond an end,
/// as long as the ground on both sides of the portal's line is joined from there
/// to where it passes: beyond a seam, never beyond a wall.
fn crossing(portal: (Vec3, Vec3), a: Vec3, b: Vec3, seams: Option<&NavGraph>) -> Option<f32> {
    let (side_a, side_b) = (edge_side(portal, a)?, edge_side(portal, b)?);
    if side_a * side_b > 0.0 {
        return None;
    }
    let (left, right) = portal;
    let width = distance_xz(left, right);
    let rightward = flat_direction(left, right);
    let across = |point: Vec3| (point - left).dot(rightward);
    let share = if side_a != side_b {
        side_a / (side_a - side_b)
    } else {
        // It runs along the portal's line, and meets the portal where it first
        // comes to it.
        let (from, to) = (across(a), across(b));
        let first = (from.clamp(0.0, width) - from) / (to - from);
        if first.is_finite() {
            first.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let meet = across(a.lerp(b, share));
    let (end, outward, past) = if meet < -TOUCH {
        (left, -rightward, -meet)
    } else if meet > width + TOUCH {
        (right, rightward, meet - width)
    } else {
        return Some(share);
    };
    // Ground joined all round a corner is joined along the cells on either side.
    let graph = seams?;
    let cell = graph.cell_size();
    (0..(past / cell).ceil() as usize)
        .all(|cells| !is_at_edge(graph, end + outward * (cells as f32 * cell)))
        .then_some(share)
}

#[cfg(test)]
mod tests {
    use super::super::segment_point_distance_xz;
    use super::*;
    use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavPortal, NavRegion};

    const RADIUS: f32 = 0.4;
    const CLEARANCE: f32 = 0.42;

    type Edge = (Vec3, Vec3);

    /// Regions as `[x0, z0, x1, z1]` in cells of 0.25 m, each joined to the next
    /// by the portal between them.
    fn corridor(regions: [[u32; 4]; 3], portals: &[Edge; 2]) -> NavGraph {
        let regions = regions.map(|[x0, z0, x1, z1]| NavRegion {
            x0,
            z0,
            x1,
            z1,
            floor_y_min: 0.0,
            floor_y_max: 0.0,
            slope_deg: 0.0,
        });
        let portals = [0usize, 1].map(|i| NavPortal {
            region_a: i as u32,
            region_b: i as u32 + 1,
            left: portals[i].0.to_array(),
            right: portals[i].1.to_array(),
        });
        NavGraph::from_section(&NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0; 3],
            cell_size: 0.25,
            dim_x: 40,
            dim_z: 40,
            agent_radius: RADIUS,
            agent_height: 1.8,
            step_height: 0.4,
            max_slope_deg: 45.0,
            regions: regions.to_vec(),
            portals: portals.to_vec(),
            gates: Vec::new(),
            links: Vec::new(),
        })
    }

    fn at(x: f32, z: f32) -> Vec3 {
        Vec3::new(x, 0.0, z)
    }

    /// Whether a path walked toward +Z crosses a portal along X between its ends.
    fn goes_through(path: &NavPath, (left, right): Edge) -> bool {
        path.windows(2).any(|leg| {
            let (a, b) = (leg[0], leg[1]);
            let share = (left.z - a.z) / (b.z - a.z).max(f32::EPSILON);
            let x = a.x + (b.x - a.x) * share;
            (-0.001..=1.001).contains(&share) && (left.x - 0.01..=right.x + 0.01).contains(&x)
        })
    }

    fn room_beside(path: &NavPath, wall: Vec3) -> f32 {
        path.windows(2)
            .map(|leg| segment_point_distance_xz(leg[0], leg[1], wall))
            .fold(f32::INFINITY, f32::min)
    }

    // Regression: a corner pushed off one wall landed past the wall opposite, and
    // as that was clear of every disk the path went round behind it, off the mesh.
    #[test]
    fn a_path_between_two_near_walls_goes_through_every_portal() {
        let cases = [
            // A step to the left through a strip one cell deep.
            (
                [[4, 0, 10, 12], [0, 12, 10, 13], [0, 13, 3, 24]],
                [
                    (at(1.0, 3.0), at(2.5, 3.0)),
                    (at(0.0, 3.25), at(0.75, 3.25)),
                ],
                (at(2.4, 2.6), at(0.1, 4.0)),
            ),
            // A way on one cell wide.
            (
                [[10, 2, 20, 12], [10, 12, 17, 13], [10, 13, 11, 16]],
                [
                    (at(2.5, 3.0), at(4.25, 3.0)),
                    (at(2.5, 3.25), at(2.75, 3.25)),
                ],
                (at(3.375, 2.375), at(2.6875, 3.875)),
            ),
        ];
        for (regions, portals, (start, goal)) in cases {
            let graph = corridor(regions, &portals);
            let path = round_corners(&graph, start, goal, &portals, CLEARANCE)
                .expect("the mesh joins the two ends");
            for portal in portals {
                assert!(
                    goes_through(&path, portal),
                    "past the end of {portal:?}: {path:?}"
                );
            }
        }
    }

    // Regression: a wall's height was compared with the straight line between two
    // turns, which climbs evenly from the body's centre at one end to its centre
    // at the other, so a wall at the foot of a rise was not seen.
    #[test]
    fn a_path_over_rising_ground_keeps_clear_of_a_wall_at_its_foot() {
        let portals = [
            (at(2.5, 5.0), at(5.0, 5.0)),
            (Vec3::new(2.5, 1.5, 6.0), Vec3::new(5.0, 1.5, 6.0)),
        ];
        let graph = corridor(
            [[0, 0, 20, 20], [10, 20, 20, 24], [10, 24, 20, 40]],
            &portals,
        );
        let start = Vec3::new(1.6, 0.92, 3.8);
        let goal = Vec3::new(4.8, 3.92, 6.6);
        let wall = portals[0].0;
        assert!(
            segment_point_distance_xz(start, goal, wall) < 0.8 * CLEARANCE,
            "the straight way cuts the corner"
        );

        let path = round_corners(&graph, start, goal, &portals, CLEARANCE).expect("a way round");
        let room = room_beside(&path, wall);
        assert!(room > CLEARANCE - 0.01, "{room} m off the wall: {path:?}");
    }

    // Regression: a corner shared by two portals at different heights counted as
    // two walls, and the wider portal's kept a path out of the middle of the
    // narrow one.
    #[test]
    fn a_narrow_portal_that_shares_a_corner_on_a_slope_is_walked_down_its_middle() {
        let (corner, opposite) = (at(1.0, 2.0), at(1.5, 2.0));
        let raised = |z: f32| Vec3::new(1.0, 0.3, z);
        let portals = [(corner, opposite), (raised(2.0), raised(3.5))];
        let graph = corridor([[0, 0, 12, 8], [4, 8, 6, 14], [0, 8, 4, 14]], &portals);
        let path = round_corners(&graph, at(1.25, 0.5), at(0.4, 2.9), &portals, CLEARANCE)
            .expect("the mesh joins the two ends");
        for wall in [corner, opposite] {
            let room = room_beside(&path, wall);
            assert!(room > 0.24, "{room} m off {wall}: {path:?}");
        }
    }
}
