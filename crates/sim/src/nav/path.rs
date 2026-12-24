// One-shot pathfinding query over a NavGraph: A* across regions, then a Simple
// Stupid Funnel string-pull over the corridor's portal segments.
// See: context/lib/build_pipeline.md §Navigation bake

use std::cmp::Ordering;
use std::ops::Deref;
use std::sync::LazyLock;

use glam::Vec3;
use postretro_entities::components::agent::{CrossingKind, PathCrossing, PlannedRide};
use postretro_foundation::{GroundRef, SlopeParams};
use postretro_level_format::navmesh::{NavMoverLink, NavPortal};

use crate::collision::SKIN_DISTANCE;

use super::{NavGate, NavGraph, distance_xz};

mod clearance;
#[cfg(test)]
mod fresh_reference;
mod rounding;
mod scratch;
#[cfg(test)]
mod scratch_tests;
mod slope;

pub use scratch::NavScratch;
pub(in crate::nav) use slope::SlopeRules;

/// A funnelled path: the waypoint positions plus a parallel flag per waypoint.
///
/// Invariant: `points.len() == mandatory_waypoints.len()`. The two vectors are
/// built in lockstep and stay equal-length by construction; `mandatory_waypoints[i]`
/// marks `points[i]` as a clearance-mandated corner the consumer must not shortcut.
#[derive(Debug, Clone, PartialEq)]
pub struct NavPath {
    points: Vec<Vec3>,
    mandatory_waypoints: Vec<bool>,
    /// The gated portals and links the walk crosses, in order, each with the
    /// waypoint it is crossed toward.
    crossings: Vec<PathCrossing>,
    /// The steepest ground the route climbs, in degrees.
    steepest_deg: f32,
    /// The ride this path ends in. The route past it is planned after exit.
    ride: Option<PlannedRide>,
}

impl NavPath {
    fn direct(start: Vec3, goal: Vec3) -> Self {
        Self {
            points: vec![start, goal],
            mandatory_waypoints: vec![false, false],
            crossings: Vec::new(),
            steepest_deg: 0.0,
            ride: None,
        }
    }

    pub(crate) fn steepest_deg(&self) -> f32 {
        self.steepest_deg
    }

    pub(crate) fn crossings(&self) -> &[PathCrossing] {
        &self.crossings
    }

    pub(crate) fn ride(&self) -> Option<PlannedRide> {
        self.ride
    }

    /// Split into the parallel `(points, mandatory_waypoints)` vectors. The two
    /// are always equal length (see the `NavPath` invariant); consumers index
    /// them together.
    pub(crate) fn into_parts(self) -> (Vec<Vec3>, Vec<bool>) {
        (self.points, self.mandatory_waypoints)
    }
}

impl Deref for NavPath {
    type Target = [Vec3];

    fn deref(&self) -> &Self::Target {
        &self.points
    }
}

/// One-shot path query: A* over portal crossings + funnel string-pull. Resolves
/// the regions containing `start` and `goal`, runs A* over directed portal
/// crossings anchored on the true `start`/`goal` (edge cost = XZ distance
/// between portal-segment midpoints, seeded/closed on the real endpoints,
/// heuristic = straight-line XZ distance to `goal`), reconstructs the exact
/// portal corridor A* chose, then funnels it to the tightest waypoint list
/// within the corridor.
///
/// Endpoint resolution tolerates the eroded wall margin: each endpoint resolves
/// via [`NavGraph::resolve_region_at`], so a capsule legitimately standing
/// against a wall — inside the conservatively-eroded band and therefore outside
/// every region — still routes from/to its nearest region instead of failing.
/// Ground the walker cannot climb counts as off the mesh in the same way
/// ([`NavGraph::region_to_walk`]).
/// The emitted terminals normally keep the RAW `start`/`goal` positions; only the
/// region resolution snaps. This matters for pursuit: chase targets hug corners
/// and steered agents get pushed wall-ward, and a query that returned `None` for
/// those positions froze chasing agents in a permanent `blocked` state.
///
/// The one exception: a terminal snapped into the eroded band can land inside a
/// wide portal endpoint's clearance disk. Such a terminal is projected onto the
/// disk boundary, so the emitted first/last waypoint becomes a walkable STANDOFF
/// at the obstacle edge rather than the raw start/goal. The true entity target
/// stays on the agent's steering `destination` (independent of this path), which
/// is what engagement and arrival distance key off — the standoff is only where
/// the agent walks to.
///
/// Returns `None` when `start` or `goal` lies farther than the snap tolerance
/// from every region, when either endpoint is non-finite, or when no corridor
/// connects their regions. A reachable goal yields a path whose first/last
/// waypoints are `start`/`goal` (or their disk-boundary standoffs); a goal in the
/// start region is a trivial two-point `[start, goal]`.
///
/// Routes as a body with the default slopes; [`find_path_from`] takes a
/// character's own.
pub fn find_path(graph: &NavGraph, start: Vec3, goal: Vec3) -> Option<NavPath> {
    find_path_gated(graph, NavGate::OPEN, start, goal)
}

/// [`find_path`] refusing every portal `gate` holds closed. Regions are never
/// gated, so an agent beside a closed door plans out on its own side.
pub fn find_path_gated(
    graph: &NavGraph,
    gate: NavGate<'_>,
    start: Vec3,
    goal: Vec3,
) -> Option<NavPath> {
    find_path_gated_in(&mut NavScratch::new(), graph, gate, start, goal)
}

/// [`find_path_gated`] searching in `scratch`.
pub fn find_path_gated_in(
    scratch: &mut NavScratch,
    graph: &NavGraph,
    gate: NavGate<'_>,
    start: Vec3,
    goal: Vec3,
) -> Option<NavPath> {
    let start = NavStart {
        position: start,
        ground: GroundRef::World,
        height: graph.agent.height,
        slopes: default_slopes(),
        on_unclimbable: false,
    };
    find_path_from_in(scratch, graph, gate, start, goal)
}

/// The slopes of a body that authors none.
pub fn default_slopes() -> &'static SlopeParams {
    static SLOPES: LazyLock<SlopeParams> = LazyLock::new(SlopeParams::default);
    &SLOPES
}

/// Where a route starts and who walks it: a position, what the body stands on
/// there, how tall it is and what it can climb.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavStart<'a> {
    pub position: Vec3,
    pub ground: GroundRef,
    /// The body's full standing height; its feet sit half of it below
    /// `position`. Read only on a lift, to find the surface it stands on.
    pub height: f32,
    /// The route crosses only ground these can climb, and weighs a slow climb
    /// by the time it takes.
    pub slopes: &'a SlopeParams,
    /// The body stands on a face `slopes` gain nothing up, so its route comes
    /// down off it first.
    pub on_unclimbable: bool,
}

impl NavStart<'_> {
    /// The region a route from here searches out of, resolved as
    /// [`find_path_from`] resolves it. `None` off the mesh, and for a body on a
    /// lift it can ride: its search leaves through the lift's links, so the
    /// floor under it in XZ says nothing about where it can go.
    pub(crate) fn region(self, graph: &NavGraph, gate: NavGate<'_>) -> Option<usize> {
        match search_start(graph, gate, self)? {
            SearchStart::Region(region) => Some(region),
            SearchStart::Mover { .. } => None,
        }
    }
}

/// Where the search begins.
#[derive(Clone, Copy)]
enum SearchStart {
    Region(usize),
    /// On a lift docked at `dock`, its feet at world height `foot`. The floor
    /// under it in XZ says nothing about where it can go.
    Mover {
        mover_id: u32,
        dock: u32,
        foot: f32,
    },
}

/// [`find_path_gated`] for a body whose ground matters: one standing on a mover
/// resolves through its links, and a route may end in a ride.
///
/// A one-off query; a caller issuing many keeps a [`NavScratch`] and calls
/// [`find_path_from_in`], so each search touches only the nodes it visits.
pub fn find_path_from(
    graph: &NavGraph,
    gate: NavGate<'_>,
    from: NavStart<'_>,
    goal: Vec3,
) -> Option<NavPath> {
    find_path_from_in(&mut NavScratch::new(), graph, gate, from, goal)
}

/// [`find_path_from`] searching in `scratch`. The result does not depend on
/// what `scratch` searched before.
pub fn find_path_from_in(
    scratch: &mut NavScratch,
    graph: &NavGraph,
    gate: NavGate<'_>,
    from: NavStart<'_>,
    goal: Vec3,
) -> Option<NavPath> {
    route(graph, gate, from, goal, |search_start, goal_region| {
        astar_corridor(
            scratch,
            SlopeRules {
                graph,
                slopes: from.slopes,
            },
            gate,
            from.position,
            goal,
            search_start,
            goal_region,
        )
    })
}

/// [`find_path_from`] over the pre-scratch search, which allocates its arrays
/// per query: the reference reused scratch must match.
#[cfg(test)]
pub(crate) fn find_path_from_fresh(
    graph: &NavGraph,
    gate: NavGate<'_>,
    from: NavStart<'_>,
    goal: Vec3,
) -> Option<NavPath> {
    route(graph, gate, from, goal, |search_start, goal_region| {
        fresh_reference::astar_corridor(
            SlopeRules {
                graph,
                slopes: from.slopes,
            },
            gate,
            from.position,
            goal,
            search_start,
            goal_region,
        )
    })
}

/// Endpoint resolution, search, then funnel; `corridor` runs the search.
fn route(
    graph: &NavGraph,
    gate: NavGate<'_>,
    from: NavStart<'_>,
    goal: Vec3,
    corridor: impl FnOnce(SearchStart, usize) -> Option<Vec<CorridorHop>>,
) -> Option<NavPath> {
    let start = from.position;
    // Finiteness guard: a NaN/inf endpoint makes every funnel area comparison
    // false, silently collapsing the result to a straight `[start, goal]` line
    // that may cross solid geometry. Reject it rather than emit a path through a
    // wall. (`region_at` would also fail on NaN, but inf could resolve a region.)
    debug_assert!(
        start.is_finite() && goal.is_finite(),
        "find_path called with non-finite start/goal"
    );
    if !start.is_finite() || !goal.is_finite() {
        return None;
    }

    let goal_region = graph.region_to_walk(from.slopes, goal)?;
    let search_start = search_start(graph, gate, from)?;
    if let SearchStart::Region(start_region) = search_start
        && start_region == goal_region
    {
        // Same region: no portal to cross, the straight segment is the path. A
        // region is one level, so it climbs nothing even on refused ground.
        return Some(NavPath::direct(start, goal));
    }
    let rules = SlopeRules {
        graph,
        slopes: from.slopes,
    };
    let starts_refused =
        matches!(search_start, SearchStart::Region(region) if rules.refuses(region));
    if rules.refuses(goal_region) && !starts_refused {
        // Refused ground is only ever left, so no search would find a way in.
        return None;
    }

    let corridor = corridor(search_start, goal_region)?;
    let steepest_deg = steepest_climbed(rules, &corridor);
    let route = walked_route(graph, &corridor, start);
    let goal = route.ride.map_or(goal, |ride| ride.board_point);
    let ride = route.ride;
    let portals = &route.edges;
    if portals.is_empty() {
        let mut path = NavPath::direct(start, goal);
        path.ride = ride;
        path.steepest_deg = steepest_deg;
        return Some(path);
    }
    // The start/goal guard above does not cover the corridor's own geometry: a
    // corrupt baked portal endpoint (NaN/inf) makes the funnel's area tests false
    // and collapses the corridor to a straight `[start, goal]` line through walls,
    // exactly as a non-finite endpoint would. Bail rather than emit that path.
    if portals
        .iter()
        .any(|(l, r)| !l.is_finite() || !r.is_finite())
    {
        debug_assert!(
            false,
            "find_path: corridor has a non-finite portal endpoint"
        );
        return None;
    }
    // Funnel corners become capsule-center movement targets. Preserve the
    // collision sweep's skin across that seam so a radius-clear corner does
    // not still consume the first steering ticks in `collide_and_slide`.
    let corner_clearance_radius = graph.agent.radius.max(0.0) + SKIN_DISTANCE;
    let gates = inset_portals(portals, corner_clearance_radius)?;
    let pulled_path = funnel(start, goal, &gates);
    let mut path =
        clearance::ensure_endpoint_clearance(&pulled_path, &gates, corner_clearance_radius)
            .or_else(|| {
                rounding::round_corners(graph, start, goal, portals, corner_clearance_radius)
            })?;
    path.crossings = locate_crossings(
        &path.points,
        &route.edges,
        &route.crossings,
        corner_clearance_radius,
    );
    path.ride = ride;
    path.steepest_deg = steepest_deg;
    Some(path)
}

/// The search start for a body: its lift's links, or the region under it. A
/// mover that never rests at its stops is plain ground here, as for
/// [`NavGraph::between_docks`], which reads the same [`NavGraph::route_mover`].
fn search_start(graph: &NavGraph, gate: NavGate<'_>, from: NavStart<'_>) -> Option<SearchStart> {
    if let Some(mover_id) = graph.route_mover(gate, from.ground) {
        // Mid-travel there is nothing to plan from: the ride ends at a dock.
        let dock = gate.docked_waypoint(mover_id)?;
        return Some(SearchStart::Mover {
            mover_id,
            dock,
            foot: from.position.y - from.height * 0.5 - SKIN_DISTANCE,
        });
    }
    graph.region_stood_on(from).map(SearchStart::Region)
}

/// The steepest region `corridor` crosses, leaving out refused ground it only
/// comes down off at the start.
fn steepest_climbed(rules: SlopeRules<'_>, corridor: &[CorridorHop]) -> f32 {
    let graph = rules.graph;
    corridor
        .iter()
        .filter_map(|hop| match *hop {
            CorridorHop::Portal {
                portal_index,
                from_region,
            } => {
                let portal = &graph.portals()[portal_index];
                let (a, b) = (portal.region_a as usize, portal.region_b as usize);
                Some(if a == from_region { b } else { a })
            }
            CorridorHop::Exit { link, .. } => Some(graph.links()[link].region as usize),
            CorridorHop::Board { .. } => None,
        })
        .filter(|&region| !rules.refuses(region))
        .map(|region| graph.regions()[region].cell.slope_deg)
        .fold(0.0, f32::max)
}

/// Standing cost of a ride, in metres of walking: a lift is the long way round
/// unless it is the only way.
const RIDE_COST: f32 = 8.0;

/// How far past an edge a boarding or exit walk aims, in capsule radii: well onto
/// the far surface, so standing there is no accident of the rim.
const STEP_THROUGH_RADII: f32 = 3.0;

/// The route as walked: funnel edges up to the first ride, the crossings a
/// mover's dock can close, and that ride.
struct WalkedRoute {
    edges: Vec<(Vec3, Vec3)>,
    crossings: Vec<RouteCrossing>,
    ride: Option<PlannedRide>,
}

/// A crossing of the walked route, before the funnel fixes its waypoint.
struct RouteCrossing {
    kind: CrossingKind,
    index: u32,
    /// Which of the route's funnel edges it is.
    edge: usize,
}

impl WalkedRoute {
    /// Record a crossing over the edge pushed last.
    fn cross(&mut self, kind: CrossingKind, index: usize) {
        self.crossings.push(RouteCrossing {
            kind,
            index: index as u32,
            edge: self.edges.len() - 1,
        });
    }
}

fn walked_route(graph: &NavGraph, corridor: &[CorridorHop], start: Vec3) -> WalkedRoute {
    let portals = graph.portals();
    let links = graph.links();
    let reach = STEP_THROUGH_RADII * graph.agent.radius.max(0.1);
    let mut route = WalkedRoute {
        edges: Vec::with_capacity(corridor.len()),
        crossings: Vec::new(),
        ride: None,
    };
    for (index, hop) in corridor.iter().enumerate() {
        match *hop {
            CorridorHop::Portal {
                portal_index,
                from_region,
            } => {
                let portal = &portals[portal_index];
                let left = Vec3::from_array(portal.left);
                let right = Vec3::from_array(portal.right);
                // Crossing region_a -> region_b keeps the bake orientation;
                // crossing region_b -> region_a reverses it.
                route
                    .edges
                    .push(if from_region == portal.region_a as usize {
                        (left, right)
                    } else {
                        (right, left)
                    });
                // An ungated portal never closes, so only a gated one can
                // cut the route.
                if !graph.portal_gates(portal_index).is_empty() {
                    route.cross(CrossingKind::Portal, portal_index);
                }
            }
            CorridorHop::Board { link } => {
                let boarding = &links[link];
                // Links run mover to region, so boarding walks them backwards.
                route.edges.push((
                    Vec3::from_array(boarding.right),
                    Vec3::from_array(boarding.left),
                ));
                // Walking onto a mover depends on its dock, whether the route
                // rides it or only walks across.
                route.cross(CrossingKind::Link, link);
                if let Some(CorridorHop::Exit {
                    link: exit,
                    ride_from: Some(_),
                }) = corridor.get(index + 1)
                {
                    route.ride = Some(planned_ride(
                        boarding.waypoint,
                        link_midpoint(boarding) - link_outward(boarding) * reach,
                        &links[*exit],
                        reach,
                    ));
                    break;
                }
            }
            CorridorHop::Exit { link, ride_from } => {
                let exit = &links[link];
                if let Some(dock) = ride_from {
                    route.ride = Some(planned_ride(dock, start, exit, reach));
                    break;
                }
                route
                    .edges
                    .push((Vec3::from_array(exit.left), Vec3::from_array(exit.right)));
                route.cross(CrossingKind::Link, link);
            }
        }
    }
    route
}

/// Distance from an edge's line, in metres, within which a point counts as on
/// it. Funnel corners are interpolated along portal segments, so they sit on
/// the line only to rounding.
const ON_EDGE_LINE: f32 = 1.0e-4;

/// Signed XZ distance of `point` from the line through `edge`: positive on one
/// side, negative on the other, and zero within [`ON_EDGE_LINE`] of it. `None`
/// for a degenerate edge.
pub(super) fn edge_side(edge: (Vec3, Vec3), point: Vec3) -> Option<f32> {
    let (l, r) = edge;
    let along = Vec3::new(r.x - l.x, 0.0, r.z - l.z);
    let length = along.length();
    if length <= f32::EPSILON || !length.is_finite() {
        return None;
    }
    let side = (along.x * (point.z - l.z) - along.z * (point.x - l.x)) / length;
    Some(if side.abs() <= ON_EDGE_LINE {
        0.0
    } else {
        side
    })
}

/// Pin each crossing to the waypoint the path walks toward as it crosses: the
/// end of the first segment, at or after the previous crossing's, that leaves
/// one side of the edge's line for the other within the edge's extent, give or
/// take `tolerance`. A segment that only ends on the line has not crossed yet,
/// so a corner on a portal keeps that portal ahead until the agent walks off
/// the corner. A crossing no segment matches stays at the last waypoint, ahead
/// until the agent arrives, which can cost a replan but never misses a closure.
fn locate_crossings(
    points: &[Vec3],
    edges: &[(Vec3, Vec3)],
    crossings: &[RouteCrossing],
    tolerance: f32,
) -> Vec<PathCrossing> {
    let last = points.len().saturating_sub(1) as u32;
    let segments = points.len().saturating_sub(1);
    let mut from_segment = 0;
    crossings
        .iter()
        .map(|crossing| {
            let edge = edges[crossing.edge];
            let found = (from_segment..segments).find(|&segment| {
                segment_crosses_edge(points[segment], points[segment + 1], edge, tolerance)
            });
            if let Some(segment) = found {
                from_segment = segment;
            }
            PathCrossing {
                kind: crossing.kind,
                index: crossing.index,
                waypoint: found.map_or(last, |segment| segment as u32 + 1),
            }
        })
        .collect()
}

fn segment_crosses_edge(a: Vec3, b: Vec3, edge: (Vec3, Vec3), tolerance: f32) -> bool {
    let (Some(side_a), Some(side_b)) = (edge_side(edge, a), edge_side(edge, b)) else {
        return false;
    };
    if side_b == 0.0 || (side_a != 0.0 && side_a.signum() == side_b.signum()) {
        return false;
    }
    // Where the segment meets the line, measured along the edge.
    let meet = a + (b - a) * (side_a / (side_a - side_b));
    let (l, r) = edge;
    let along = Vec3::new(r.x - l.x, 0.0, r.z - l.z);
    let length = along.length();
    let at = Vec3::new(meet.x - l.x, 0.0, meet.z - l.z).dot(along) / length;
    (-tolerance..=length + tolerance).contains(&at)
}

fn planned_ride(
    board_waypoint: u32,
    board_point: Vec3,
    exit: &NavMoverLink,
    reach: f32,
) -> PlannedRide {
    PlannedRide {
        mover_id: exit.mover_id,
        board_waypoint,
        exit_waypoint: exit.waypoint,
        board_point,
        exit_point: link_midpoint(exit) + link_outward(exit) * reach,
    }
}

fn link_midpoint(link: &NavMoverLink) -> Vec3 {
    (Vec3::from_array(link.left) + Vec3::from_array(link.right)) * 0.5
}

/// The horizontal direction from mover to landing. Links carry portal
/// handedness, so `left` is on the left walking that way.
fn link_outward(link: &NavMoverLink) -> Vec3 {
    let along = Vec3::from_array(link.left) - Vec3::from_array(link.right);
    Vec3::new(along.z, 0.0, -along.x).normalize_or_zero()
}

/// One hop of the corridor.
#[derive(Clone, Copy)]
enum CorridorHop {
    /// A portal crossing; `from_region` is the region it leaves.
    Portal {
        portal_index: usize,
        from_region: usize,
    },
    /// Stepping onto a docked mover over a link.
    Board { link: usize },
    /// Stepping off a mover over a link. `ride_from` is the dock the mover
    /// carries the body from first, when the exit is not at the boarding dock.
    Exit { link: usize, ride_from: Option<u32> },
}

/// Midpoint of a portal's segment as a world position.
fn portal_midpoint(portal: &NavPortal) -> Vec3 {
    let l = Vec3::from_array(portal.left);
    let r = Vec3::from_array(portal.right);
    (l + r) * 0.5
}

/// Priority-queue entry: min-heap on `f = g + h` via `Reverse`-style ordering.
/// `node` is a *directed portal crossing* (see [`astar_corridor`]).
struct Frontier {
    node: usize,
    f: f32,
}

impl PartialEq for Frontier {
    fn eq(&self, other: &Self) -> bool {
        self.f == other.f
    }
}
impl Eq for Frontier {}
impl PartialOrd for Frontier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Frontier {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse so `BinaryHeap` (a max-heap) pops the smallest `f` first.
        // NaN is not expected (finite world coords); fall back to Equal.
        other.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
    }
}

/// A* over *directed portal crossings*, anchored on the true `start`/`goal`
/// positions (not region centroids). Each search node is one directed crossing
/// of a portal — encoded `2 * portal_index + dir`, `dir = 0` crossing
/// `region_a → region_b` (arriving in `region_b`), `dir = 1` the reverse. The
/// start expands to every portal of `start_region` at cost
/// `distance_xz(start, portal_mid)`; a crossing expands to the other portals of
/// the region it arrived in at portal-mid → portal-mid cost; a crossing arriving
/// in `goal_region` closes with the admissible straight-line heuristic
/// `distance_xz(portal_mid, goal)`, which is the exact remaining cost there, so
/// the first goal-region node popped is optimal.
///
/// Anchoring on the real endpoints (not centroids) is what lets two agents in
/// one large region pick *different* doorways toward the goal by where they
/// actually stand — the centroid metric charged both from the same region
/// center and mis-picked. Returns the ordered corridor of hops, each naming the
/// exact portal and the region it was left through (so a region pair joined by
/// two distinct portals resolves to the one A* costed). `None` when
/// disconnected, and where `rules` refuse every way through.
fn astar_corridor(
    scratch: &mut NavScratch,
    rules: SlopeRules<'_>,
    gate: NavGate<'_>,
    start: Vec3,
    goal: Vec3,
    search_start: SearchStart,
    goal_region: usize,
) -> Option<Vec<CorridorHop>> {
    let graph = rules.graph;
    let end_node = astar_search(scratch, rules, gate, start, goal, search_start, goal_region)?;
    let link_base = graph.portals().len() * 2;
    let portals = graph.portals();
    let from_region = |node: usize| -> usize {
        let p = &portals[node / 2];
        if node.is_multiple_of(2) {
            p.region_a as usize
        } else {
            p.region_b as usize
        }
    };
    Some(reconstruct(scratch, link_base, &from_region, end_node))
}

/// The A* search of [`astar_corridor`]: the node that closes the route, read
/// back through `scratch`, or `None` when disconnected. Once `scratch` has
/// grown to the graph and its heap to the largest frontier seen, it allocates
/// nothing.
fn astar_search(
    scratch: &mut NavScratch,
    rules: SlopeRules<'_>,
    gate: NavGate<'_>,
    start: Vec3,
    goal: Vec3,
    search_start: SearchStart,
    goal_region: usize,
) -> Option<usize> {
    let graph = rules.graph;
    let portals = graph.portals();
    let links = graph.links();
    // Node ids: `2 * portal + dir`, then per link `board` and `exit`.
    let link_base = portals.len() * 2;
    let board_node = |link: usize| link_base + 2 * link;
    let exit_node = |link: usize| link_base + 2 * link + 1;
    let link_of = |node: usize| (node - link_base) / 2;
    let is_board = |node: usize| node >= link_base && (node - link_base).is_multiple_of(2);
    let link_mid = |link: usize| link_midpoint(&links[link]);
    let mid = |node: usize| {
        if node < link_base {
            portal_midpoint(&portals[node / 2])
        } else {
            link_mid(link_of(node))
        }
    };
    let height = |node: usize| {
        if node < link_base {
            rules.portal_height(node / 2)
        } else {
            rules.floor(links[link_of(node)].region as usize)
        }
    };
    // The region a node arrives in; a boarding node arrives on a mover.
    let arrived_region = |node: usize| -> Option<usize> {
        if node >= link_base {
            return (!is_board(node)).then(|| links[link_of(node)].region as usize);
        }
        let p = &portals[node / 2];
        Some(if node.is_multiple_of(2) {
            p.region_b as usize
        } else {
            p.region_a as usize
        })
    };
    // The directed node that leaves `region` through portal `portal_index`, or
    // `None` when the portal does not touch `region`.
    let directed_leaving = |portal_index: usize, region: usize| -> Option<usize> {
        let p = &portals[portal_index];
        if p.region_a as usize == region {
            Some(2 * portal_index)
        } else if p.region_b as usize == region {
            Some(2 * portal_index + 1)
        } else {
            None
        }
    };
    // The least cost left from a crossing: exact once it arrives in the goal's
    // region, so the first such crossing popped closes the best route.
    let remaining = |node: usize| {
        let distance = distance_xz(mid(node), goal);
        match arrived_region(node) {
            Some(region) if region == goal_region => {
                rules.cost(region, rules.floor(region) - height(node), distance)
            }
            _ => distance,
        }
    };
    let surface_tolerance = graph.agent.step_height.max(0.01);
    // A link of the mover a body stands on at `dock`, its feet at world height
    // `foot`: its cost to reach from there, and the dock it rides from when it
    // is not this one. A ride costs its standing price plus the climb, so a
    // search that starts on the lift prices it as one that boards it does.
    let leave_mover = |exit: usize, dock: u32, foot: f32| -> Option<(f32, Option<u32>)> {
        let link = &links[exit];
        let surface = graph.mover_surface(link.mover_id, dock, foot);
        if (graph.link_surface(exit) - surface).abs() > surface_tolerance {
            return None;
        }
        if link.waypoint == dock {
            return Some((0.0, None));
        }
        let rides = gate.rests_at_stops(link.mover_id)
            && gate.moves_on_its_own(link.mover_id)
            && graph.is_terminus(link.mover_id, dock)
            && graph.is_terminus(link.mover_id, link.waypoint);
        let rise = (link.left[1] - foot).abs();
        rides.then_some((RIDE_COST + rise, Some(dock)))
    };

    let node_count = link_base + 2 * links.len();
    // Every node reads unvisited (`g` infinite, reached from nowhere) until
    // this query writes it.
    scratch.begin(node_count, links.len());

    match search_start {
        SearchStart::Region(start_region) => {
            // Seed: cross each portal of the start region, costed from the true start.
            for &portal_index in graph.region_portal_indices(start_region) {
                if gate.portal_closed(graph, portal_index) {
                    continue;
                }
                let Some(node) = directed_leaving(portal_index, start_region) else {
                    continue;
                };
                if !arrived_region(node).is_some_and(|to| rules.may_enter(start_region, to)) {
                    continue;
                }
                let rise = height(node) - rules.floor(start_region);
                let g = rules.cost(start_region, rise, distance_xz(start, mid(node)));
                if g < scratch.g(node) {
                    scratch.set_g(node, g);
                    scratch.set_came_from(node, None);
                    scratch.open.push(Frontier {
                        node,
                        f: g + remaining(node),
                    });
                }
            }
            for &link in graph.region_links(start_region) {
                if !gate.docked_at(links[link].mover_id, links[link].waypoint) {
                    continue;
                }
                if !rules.may_board(start_region, links[link].left[1]) {
                    continue;
                }
                let node = board_node(link);
                let g = distance_xz(start, link_mid(link));
                if g < scratch.g(node) {
                    scratch.set_g(node, g);
                    scratch.open.push(Frontier {
                        node,
                        f: g + remaining(node),
                    });
                }
            }
        }
        SearchStart::Mover {
            mover_id,
            dock,
            foot,
        } => {
            for link in graph.mover_links(mover_id) {
                let Some((cost, ride)) = leave_mover(link, dock, foot) else {
                    continue;
                };
                if rules.refuses(links[link].region as usize) {
                    continue;
                }
                let node = exit_node(link);
                let g = distance_xz(start, link_mid(link)) + cost;
                if g < scratch.g(node) {
                    scratch.set_g(node, g);
                    scratch.set_rode_from(link, ride);
                    scratch.open.push(Frontier {
                        node,
                        f: g + remaining(node),
                    });
                }
            }
        }
    }

    while let Some(Frontier { node, .. }) = scratch.open.pop() {
        let Some(region) = arrived_region(node) else {
            // Standing on a docked mover: every way off it is one step more.
            let boarded = link_of(node);
            let link = &links[boarded];
            for next_link in graph.mover_links(link.mover_id) {
                if next_link == boarded {
                    continue;
                }
                // The boarding edge lies on the surface the body stands on.
                let Some((cost, ride)) = leave_mover(next_link, link.waypoint, link.left[1]) else {
                    continue;
                };
                if rules.refuses(links[next_link].region as usize) {
                    continue;
                }
                let next = exit_node(next_link);
                let tentative =
                    scratch.g(node) + distance_xz(mid(node), link_mid(next_link)) + cost;
                if tentative < scratch.g(next) {
                    scratch.set_g(next, tentative);
                    scratch.set_came_from(next, Some(node));
                    scratch.set_rode_from(next_link, ride);
                    scratch.open.push(Frontier {
                        node: next,
                        f: tentative + remaining(next),
                    });
                }
            }
            continue;
        };
        if region == goal_region {
            return Some(node);
        }

        for &portal_index in graph.region_portal_indices(region) {
            if node < link_base && portal_index == node / 2 {
                continue; // don't immediately re-cross the portal just crossed
            }
            if gate.portal_closed(graph, portal_index) {
                continue;
            }
            let Some(next) = directed_leaving(portal_index, region) else {
                continue;
            };
            if !arrived_region(next).is_some_and(|to| rules.may_enter(region, to)) {
                continue;
            }
            let rise = height(next) - height(node);
            let tentative =
                scratch.g(node) + rules.cost(region, rise, distance_xz(mid(node), mid(next)));
            if tentative < scratch.g(next) {
                scratch.set_g(next, tentative);
                scratch.set_came_from(next, Some(node));
                scratch.open.push(Frontier {
                    node: next,
                    f: tentative + remaining(next),
                });
            }
        }
        for &link in graph.region_links(region) {
            if !gate.docked_at(links[link].mover_id, links[link].waypoint) {
                continue;
            }
            if !rules.may_board(region, links[link].left[1]) {
                continue;
            }
            let next = board_node(link);
            let rise = rules.floor(region) - height(node);
            let tentative =
                scratch.g(node) + rules.cost(region, rise, distance_xz(mid(node), link_mid(link)));
            if tentative < scratch.g(next) {
                scratch.set_g(next, tentative);
                scratch.set_came_from(next, Some(node));
                scratch.open.push(Frontier {
                    node: next,
                    f: tentative + remaining(next),
                });
            }
        }
    }

    None
}

/// Walk `came_from` back from the closing crossing to build the forward-ordered
/// corridor.
fn reconstruct(
    scratch: &NavScratch,
    link_base: usize,
    from_region: &impl Fn(usize) -> usize,
    end_node: usize,
) -> Vec<CorridorHop> {
    let mut hops = Vec::new();
    let mut current = Some(end_node);
    while let Some(node) = current {
        hops.push(if node < link_base {
            CorridorHop::Portal {
                portal_index: node / 2,
                from_region: from_region(node),
            }
        } else {
            let link = (node - link_base) / 2;
            if (node - link_base).is_multiple_of(2) {
                CorridorHop::Board { link }
            } else {
                CorridorHop::Exit {
                    link,
                    ride_from: scratch.rode_from(link),
                }
            }
        });
        current = scratch.came_from(node);
    }
    hops.reverse();
    hops
}

/// Twice the signed area of triangle (a, b, c) on the XZ plane. The sign encodes
/// turn handedness for the funnel's left/right tightening tests. In the XZ
/// projection (X east, Z north) with `left` placed on the agent's left of the
/// travel direction, the SSF tests expect `(b-a) x (c-a)` with Z taking the role
/// Y takes in the classic XY formulation — i.e. `abz*acx - abx*acz`.
fn triangle_area_xz(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let abx = b.x - a.x;
    let abz = b.z - a.z;
    let acx = c.x - a.x;
    let acz = c.z - a.z;
    abz * acx - abx * acz
}

#[derive(Clone, Copy)]
struct FunnelEndpoint {
    point: Vec3,
    raw_endpoint: Option<Vec3>,
    portal_interior_xz: Option<Vec3>,
}

impl FunnelEndpoint {
    fn terminal(point: Vec3) -> Self {
        Self {
            point,
            raw_endpoint: None,
            portal_interior_xz: None,
        }
    }
}

#[derive(Clone, Copy)]
struct FunnelGate {
    left: FunnelEndpoint,
    right: FunnelEndpoint,
}

/// Shrink portal gates before string-pulling so every funnel comparison and
/// committed apex uses the same clearance-safe geometry. Portal width and
/// direction are horizontal; Y is interpolated along the original endpoint
/// pair so stepped or sloped portal height remains meaningful.
fn inset_portals(portals: &[(Vec3, Vec3)], clearance_radius: f32) -> Option<Vec<FunnelGate>> {
    let clearance_radius = clearance_radius.max(0.0);
    portals
        .iter()
        .map(|&(left, right)| {
            let delta_xz = Vec3::new(right.x - left.x, 0.0, right.z - left.z);
            let width_xz = delta_xz.length();
            if !delta_xz.is_finite() || !width_xz.is_finite() {
                return None;
            }
            if width_xz <= 2.0 * clearance_radius || width_xz <= f32::EPSILON {
                let midpoint = (left + right) * 0.5;
                if !midpoint.is_finite() {
                    return None;
                }
                return Some(FunnelGate {
                    left: FunnelEndpoint::terminal(midpoint),
                    right: FunnelEndpoint::terminal(midpoint),
                });
            }

            let inset_fraction = clearance_radius / width_xz;
            let left_interior = delta_xz / width_xz;
            let gate = FunnelGate {
                left: FunnelEndpoint {
                    point: left.lerp(right, inset_fraction),
                    raw_endpoint: Some(left),
                    portal_interior_xz: Some(left_interior),
                },
                right: FunnelEndpoint {
                    point: right.lerp(left, inset_fraction),
                    raw_endpoint: Some(right),
                    portal_interior_xz: Some(-left_interior),
                },
            };
            (gate.left.point.is_finite()
                && gate.right.point.is_finite()
                && left_interior.is_finite())
            .then_some(gate)
        })
        .collect()
}

pub(super) fn segment_point_distance_xz(start: Vec3, end: Vec3, point: Vec3) -> f32 {
    let segment = Vec3::new(end.x - start.x, 0.0, end.z - start.z);
    let to_point = Vec3::new(point.x - start.x, 0.0, point.z - start.z);
    let length_squared = segment.length_squared();
    if length_squared <= f32::EPSILON {
        return to_point.length();
    }
    let t = (to_point.dot(segment) / length_squared).clamp(0.0, 1.0);
    (to_point - segment * t).length()
}

/// Simple Stupid Funnel string-pull over an ordered list of traversal-oriented
/// `FunnelGate`s (each carrying its clearance-inset `left`/`right`
/// `FunnelEndpoint`). Emits the tightest `FunnelEndpoint` list from `start` to
/// `goal` that stays within the corridor. The first waypoint is `start`, the last
/// is `goal`; a straight corridor collapses to `[start, goal]`.
///
/// Only the `point` of each emitted endpoint is load-bearing downstream: the
/// clearance repair rebuilds its obstacle disks from `gates`, not from the
/// raw-endpoint/interior metadata that rides along on committed apexes.
fn funnel(start: Vec3, goal: Vec3, portals: &[FunnelGate]) -> Vec<FunnelEndpoint> {
    let start_endpoint = FunnelEndpoint::terminal(start);
    let mut path = vec![start_endpoint];

    let mut apex = start;
    let mut left = start_endpoint;
    let mut right = start_endpoint;
    let mut left_index = 0usize;
    let mut right_index = 0usize;

    // Append the goal as a degenerate final portal so the funnel pulls all the
    // way to it with the same logic as any interior gate.
    let mut gates: Vec<FunnelGate> = Vec::with_capacity(portals.len() + 1);
    gates.extend_from_slice(portals);
    let goal_endpoint = FunnelEndpoint::terminal(goal);
    gates.push(FunnelGate {
        left: goal_endpoint,
        right: goal_endpoint,
    });

    let mut i = 0;
    while i < gates.len() {
        let gate_left = gates[i].left;
        let gate_right = gates[i].right;

        // Tighten the right side.
        if triangle_area_xz(apex, right.point, gate_right.point) <= 0.0 {
            if apex == right.point || triangle_area_xz(apex, left.point, gate_right.point) > 0.0 {
                // Still inside the funnel — narrow the right edge.
                right = gate_right;
                right_index = i;
            } else {
                // Right over left: the left vertex becomes a new apex/corner.
                let new_apex = left;
                path.push(new_apex);
                apex = new_apex.point;
                // Restart the funnel from the vertex after the new apex.
                left_index += 1;
                right_index = left_index;
                left = new_apex;
                right = new_apex;
                i = left_index;
                continue;
            }
        }

        // Tighten the left side.
        if triangle_area_xz(apex, left.point, gate_left.point) >= 0.0 {
            if apex == left.point || triangle_area_xz(apex, right.point, gate_left.point) < 0.0 {
                left = gate_left;
                left_index = i;
            } else {
                let new_apex = right;
                path.push(new_apex);
                apex = new_apex.point;
                right_index += 1;
                left_index = right_index;
                left = new_apex;
                right = new_apex;
                i = right_index;
                continue;
            }
        }

        i += 1;
    }

    // Always end on the goal (the degenerate last gate guarantees reachability,
    // but the apex may already sit at goal if the corridor pulled straight).
    if path.last().expect("path starts with `start`").point != goal {
        path.push(goal_endpoint);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::navmesh::{NAVMESH_VERSION, NavMeshSection, NavPortal, NavRegion};

    const EPS: f32 = 1e-4;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() <= EPS
    }

    fn approx_xz(a: Vec3, b: Vec3) -> bool {
        approx_eq(a.x, b.x) && approx_eq(a.z, b.z)
    }

    /// Base section header shared by the hand-built fixtures (origin at world
    /// zero, unit cells), with caller-supplied regions and portals.
    fn section(regions: Vec<NavRegion>, portals: Vec<NavPortal>) -> NavMeshSection {
        NavMeshSection {
            version: NAVMESH_VERSION,
            origin: [0.0, 0.0, 0.0],
            cell_size: 1.0,
            dim_x: 64,
            dim_z: 64,
            agent_radius: 0.3,
            agent_height: 1.8,
            step_height: 0.4,
            max_slope_deg: 45.0,
            regions,
            portals,
            gates: Vec::new(),
            links: Vec::new(),
        }
    }

    fn region(x0: u32, z0: u32, x1: u32, z1: u32) -> NavRegion {
        NavRegion {
            x0,
            z0,
            x1,
            z1,
            floor_y_min: 0.0,
            floor_y_max: 0.5,
            slope_deg: 0.0,
        }
    }

    /// Three regions stacked along +Z, each [0,4) wide, joined end to end by two
    /// full-width portals. A straight corridor.
    fn straight_corridor_section() -> NavMeshSection {
        section(
            vec![region(0, 0, 4, 4), region(0, 4, 4, 8), region(0, 8, 4, 12)],
            vec![
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [0.0, 0.0, 4.0],
                    right: [4.0, 0.0, 4.0],
                },
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [0.0, 0.0, 8.0],
                    right: [4.0, 0.0, 8.0],
                },
            ],
        )
    }

    #[test]
    fn find_path_returns_none_when_start_outside_all_regions() {
        let graph = NavGraph::from_section(&straight_corridor_section());
        let path = find_path(
            &graph,
            Vec3::new(100.0, 0.0, 100.0),
            Vec3::new(2.0, 0.0, 2.0),
        );
        assert!(path.is_none());
    }

    #[test]
    fn find_path_returns_none_when_goal_outside_all_regions() {
        let graph = NavGraph::from_section(&straight_corridor_section());
        let path = find_path(
            &graph,
            Vec3::new(2.0, 0.0, 2.0),
            Vec3::new(100.0, 0.0, 100.0),
        );
        assert!(path.is_none());
    }

    #[test]
    fn find_path_snaps_eroded_band_endpoints_onto_the_graph() {
        // Both endpoints sit just OUTSIDE every region (the eroded wall margin a
        // capsule can legitimately occupy) but within the snap tolerance
        // (radius 0.3 + 1.5 * cell 1.0 = 1.8). The query must resolve each to
        // its nearest region and route, keeping the RAW endpoint positions.
        let graph = NavGraph::from_section(&straight_corridor_section());
        let start = Vec3::new(2.0, 0.0, -0.4); // 0.4 below region 0
        let goal = Vec3::new(2.0, 0.0, 12.4); // 0.4 past region 2
        assert!(graph.region_at(start).is_none() && graph.region_at(goal).is_none());

        let path = find_path(&graph, start, goal).expect("eroded-band endpoints must route");
        assert!(approx_xz(path[0], start), "raw start preserved: {path:?}");
        assert!(
            approx_xz(*path.last().unwrap(), goal),
            "raw goal preserved: {path:?}"
        );
    }

    #[test]
    fn find_path_still_rejects_endpoints_far_off_the_mesh() {
        let graph = NavGraph::from_section(&straight_corridor_section());
        // 3.0 beyond the last region: past the 1.8 snap tolerance.
        assert!(find_path(&graph, Vec3::new(2.0, 0.0, 1.0), Vec3::new(2.0, 0.0, 15.0)).is_none());
        assert!(find_path(&graph, Vec3::new(2.0, 0.0, -3.0), Vec3::new(2.0, 0.0, 1.0)).is_none());
    }

    #[test]
    fn find_path_returns_direct_two_points_when_goal_in_start_region() {
        let graph = NavGraph::from_section(&straight_corridor_section());
        let start = Vec3::new(1.0, 0.0, 1.0);
        let goal = Vec3::new(3.0, 0.0, 3.0);
        let path = find_path(&graph, start, goal).expect("same-region path exists");
        assert_eq!(path.len(), 2);
        assert!(approx_xz(path[0], start));
        assert!(approx_xz(path[1], goal));
    }

    #[test]
    fn find_path_returns_none_when_goal_region_unreachable() {
        // Two regions with NO portal between them: disconnected graph.
        let graph = NavGraph::from_section(&section(
            vec![region(0, 0, 4, 4), region(0, 8, 4, 12)],
            vec![],
        ));
        let path = find_path(&graph, Vec3::new(2.0, 0.0, 2.0), Vec3::new(2.0, 0.0, 10.0));
        assert!(path.is_none());
    }

    #[test]
    fn find_path_collapses_straight_corridor_to_two_points() {
        let graph = NavGraph::from_section(&straight_corridor_section());
        let start = Vec3::new(2.0, 0.0, 1.0);
        let goal = Vec3::new(2.0, 0.0, 11.0);
        let path = find_path(&graph, start, goal).expect("connected corridor");
        // Start and goal share an X; the funnel pulls a straight line.
        assert_eq!(path.len(), 2, "straight corridor should not bend: {path:?}");
        assert!(approx_xz(path[0], start));
        assert!(approx_xz(path[1], goal));
    }

    /// L-shaped corridor: region 0 at the bottom, region 1 above it, region 2 to
    /// the +X side of region 1. The inner corner sits where the two portals meet.
    ///
    ///   region 1 [0,4) x [4,8)   ── portal 1-2 at x=4 ──  region 2 [4,8) x [4,8)
    ///        │
    ///   portal 0-1 at z=4
    ///        │
    ///   region 0 [0,4) x [0,4)
    fn l_corridor_section() -> NavMeshSection {
        section(
            vec![region(0, 0, 4, 4), region(0, 4, 4, 8), region(4, 4, 8, 8)],
            vec![
                // Portal 0<->1 spans z=4, x in [0,4].
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [0.0, 0.0, 4.0],
                    right: [4.0, 0.0, 4.0],
                },
                // Portal 1<->2 spans x=4, z in [4,8].
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [4.0, 0.0, 8.0],
                    right: [4.0, 0.0, 4.0],
                },
            ],
        )
    }

    #[test]
    fn find_path_bends_l_corridor_at_inset_corner_clearing_every_segment() {
        let graph = NavGraph::from_section(&l_corridor_section());
        // Start low in region 0, goal in region 2 (+X side). Start and goal are
        // chosen so the straight segment would exit the corridor at the z=4
        // portal (x would reach 5.5 > 4), forcing the funnel to bend.
        let start = Vec3::new(1.0, 0.0, 1.0);
        let goal = Vec3::new(7.0, 0.0, 5.0);
        let path = find_path(&graph, start, goal).expect("L corridor connects");

        // The inner corner is the shared endpoint of the two portals at (4,*,4).
        let inner_corner = Vec3::new(4.0, 0.0, 4.0);
        assert!(
            path.len() >= 3,
            "an L-bend must introduce at least one interior waypoint: {path:?}"
        );
        assert!(approx_xz(path[0], start));
        assert!(approx_xz(*path.last().unwrap(), goal));

        // Two independent, complementary guarantees on the same path. First: the
        // bend lands at the exact inner-corner endpoint inset by the canonical
        // agent radius plus collision skin, not the raw wall corner — a specific
        // location the general clearance test below cannot pin (a wide detour
        // would also clear the disk). Second: no segment cuts the corner's
        // clearance disk anywhere along its length — a universal property the
        // single exact-bend waypoint cannot certify (a segment can touch the disk
        // boundary at the bend yet dip closer elsewhere).
        let inset_corner = Vec3::new(4.0, 0.0, 4.0 + graph.agent.radius + SKIN_DISTANCE);
        let bends_at_inset_corner = path[1..path.len() - 1]
            .iter()
            .any(|w| approx_xz(*w, inset_corner));
        assert!(
            bends_at_inset_corner,
            "expected a bend inset from the inner corner {inner_corner:?}, got {path:?}"
        );

        let effective_clearance = graph.agent.radius + SKIN_DISTANCE;
        for segment in path.windows(2) {
            let clearance = segment_point_distance_xz(segment[0], segment[1], inner_corner);
            assert!(
                clearance + EPS >= effective_clearance,
                "segment {segment:?} cuts the corner disk: clearance={clearance}, path={path:?}"
            );
        }
    }

    #[test]
    fn a_route_records_each_gated_portal_at_the_waypoint_it_is_walked_toward() {
        use postretro_level_format::navmesh::NavMoverGate;

        let mut section = l_corridor_section();
        section.gates = (0..2)
            .map(|portal| NavMoverGate {
                mover_id: 1,
                waypoint: 0,
                portal,
            })
            .collect();
        let graph = NavGraph::from_section(&section);
        let path = find_path(&graph, Vec3::new(1.0, 0.0, 1.0), Vec3::new(7.0, 0.0, 5.0))
            .expect("L corridor connects");
        // The bend sits on the second portal's line; reaching it does not cross.
        let inset_corner = Vec3::new(4.0, 0.0, 4.0 + graph.agent.radius + SKIN_DISTANCE);
        let corner = path
            .iter()
            .position(|w| approx_xz(*w, inset_corner))
            .expect("the route bends at the inset corner") as u32;

        let crossings = path.crossings();
        assert_eq!(crossings.len(), 2, "{crossings:?}");
        assert_eq!(
            (crossings[0].kind, crossings[0].index),
            (CrossingKind::Portal, 0)
        );
        assert!(crossings[0].waypoint <= corner, "{crossings:?} {path:?}");
        assert_eq!(
            (crossings[1].kind, crossings[1].index, crossings[1].waypoint),
            (CrossingKind::Portal, 1, corner + 1),
            "{path:?}"
        );
    }

    #[test]
    fn an_ungated_portal_is_no_crossing() {
        let graph = NavGraph::from_section(&l_corridor_section());
        let path = find_path(&graph, Vec3::new(1.0, 0.0, 1.0), Vec3::new(7.0, 0.0, 5.0))
            .expect("L corridor connects");
        assert!(path.crossings().is_empty(), "no mover can close it");
    }

    // Raw wide-portal endpoints of `l_corridor_section`: the two ends of the z=4
    // portal and the far end of the x=4 portal. `(4,*,4)` is shared by both.
    const L_CORRIDOR_ENDPOINTS: [Vec3; 3] = [
        Vec3::new(0.0, 0.0, 4.0),
        Vec3::new(4.0, 0.0, 4.0),
        Vec3::new(4.0, 0.0, 8.0),
    ];

    #[test]
    fn find_path_projects_start_inside_wide_endpoint_disk_to_a_standoff() {
        // R1: the endpoint-snap admits a terminal inside a WIDE portal endpoint's
        // clearance disk (a start hugging a doorway jamb). The agent's own start
        // (`repaired[0]`) cannot be pulled clear by appending points — it is the
        // chord's fixed near end — so the pre-fix repair churned its budget and
        // dropped a routable corridor to `None`, re-freezing the chaser. The fix
        // projects the start onto the disk boundary — a walkable standoff — and
        // still routes.
        let graph = NavGraph::from_section(&l_corridor_section());
        let clearance = graph.agent.radius + SKIN_DISTANCE;
        // `start` hugs the (0,*,4) jamb from the region-0 side, 0.224 m off it —
        // inside the 0.32 m disk. Its offset points into the wide opening, so the
        // funnel crosses both gates interior (no bend) and the standoff routes
        // straight on. (A pre-fix run churns this exact fixture to `None`.)
        let jamb = Vec3::new(0.0, 0.0, 4.0);
        let start = Vec3::new(0.2, 0.0, 3.9);
        let goal = Vec3::new(7.0, 0.0, 5.0);
        assert_eq!(graph.region_at(start), Some(0), "start is in region 0");
        assert!(
            distance_xz(start, jamb) < clearance,
            "fixture must place the start inside the endpoint disk"
        );

        let path =
            find_path(&graph, start, goal).expect("start-in-disk corridor must not drop to None");

        // The emitted first waypoint is a projected standoff, no longer the raw
        // start, and it clears the endpoint disk by the effective clearance.
        assert!(
            !approx_xz(path[0], start),
            "start terminal must be projected off the raw position: {path:?}"
        );
        assert!(
            distance_xz(path[0], jamb) + EPS >= clearance,
            "projected start must clear the endpoint disk: {path:?}"
        );
        assert!(
            approx_xz(*path.last().unwrap(), goal),
            "clean goal preserved: {path:?}"
        );

        // Interior clearance still holds: no segment cuts any wide-portal endpoint.
        for segment in path.windows(2) {
            for raw in L_CORRIDOR_ENDPOINTS {
                assert!(
                    segment_point_distance_xz(segment[0], segment[1], raw) + EPS >= clearance,
                    "segment {segment:?} cuts endpoint {raw:?}; path={path:?}"
                );
            }
        }
    }

    #[test]
    fn find_path_projects_goal_inside_wide_endpoint_disk_to_a_standoff() {
        // R1, goal side: the goal terminal is the immovable FAR end of the final
        // segment, which the pre-fix repair also could not move — a goal inside a
        // wide endpoint disk churned to `None` too. The fix projects it to a
        // boundary standoff.
        let graph = NavGraph::from_section(&l_corridor_section());
        let clearance = graph.agent.radius + SKIN_DISTANCE;
        // `goal` sits 0.224 m off the (4,*,8) endpoint inside region 2, so the
        // straight corridor crosses both gates interior and the final segment
        // approaches the endpoint from one side — the standoff clears without a
        // disk-cutting bend.
        let endpoint = Vec3::new(4.0, 0.0, 8.0);
        let start = Vec3::new(1.0, 0.0, 1.0);
        let goal = Vec3::new(4.1, 0.0, 7.8);
        assert_eq!(graph.region_at(goal), Some(2), "goal is in region 2");
        assert!(
            distance_xz(goal, endpoint) < clearance,
            "fixture must place the goal inside the endpoint disk"
        );

        let path =
            find_path(&graph, start, goal).expect("goal-in-disk corridor must not drop to None");

        assert!(approx_xz(path[0], start), "clean start preserved: {path:?}");
        assert!(
            !approx_xz(*path.last().unwrap(), goal),
            "goal terminal must be projected off the raw position: {path:?}"
        );
        assert!(
            distance_xz(*path.last().unwrap(), endpoint) + EPS >= clearance,
            "projected goal must clear the endpoint disk: {path:?}"
        );

        for segment in path.windows(2) {
            for raw in L_CORRIDOR_ENDPOINTS {
                assert!(
                    segment_point_distance_xz(segment[0], segment[1], raw) + EPS >= clearance,
                    "segment {segment:?} cuts endpoint {raw:?}; path={path:?}"
                );
            }
        }
    }

    #[test]
    fn find_path_single_region_routes_start_to_goal_directly() {
        let graph = NavGraph::from_section(&section(vec![region(0, 0, 8, 8)], vec![]));
        let start = Vec3::new(1.0, 0.0, 1.0);
        let goal = Vec3::new(6.0, 0.0, 6.0);
        let path = find_path(&graph, start, goal).expect("single region path");
        assert_eq!(path.len(), 2);
        assert!(approx_xz(path[0], start));
        assert!(approx_xz(path[1], goal));
    }

    #[test]
    fn find_path_handles_reversed_portal_traversal_via_left_right_swap() {
        // Corridor whose region indices descend along the path of travel, so at
        // least one portal is crossed region_b -> region_a (reversed). Regions
        // are laid out so the natural route is region 2 -> region 1 -> region 0
        // along -Z, but we still travel from the higher-index region to the
        // lower. Build an L so handedness matters: a wrong swap would fail to
        // bend at the inner corner.
        //
        //   region 0 [4,8) x [4,8)  ── portal 0-1 at x=4 ── region 1 [0,4) x [4,8)
        //                                                          │
        //                                                  portal 1-2 at z=4
        //                                                          │
        //                                                   region 2 [0,4) x [0,4)
        let graph = NavGraph::from_section(&section(
            vec![region(4, 4, 8, 8), region(0, 4, 4, 8), region(0, 0, 4, 4)],
            vec![
                // Portal 0<->1 spans x=4, z in [4,8].
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [4.0, 0.0, 4.0],
                    right: [4.0, 0.0, 8.0],
                },
                // Portal 1<->2 spans z=4, x in [0,4].
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [4.0, 0.0, 4.0],
                    right: [0.0, 0.0, 4.0],
                },
            ],
        ));
        // Travel from region 2 (low) up to region 0 (+X), crossing both portals
        // in the region_b -> region_a direction. Goal at z=5 forces a bend (the
        // straight segment would exit the corridor at the z=4 portal).
        let start = Vec3::new(1.0, 0.0, 1.0); // region 2
        let goal = Vec3::new(7.0, 0.0, 5.0); // region 0
        let path = find_path(&graph, start, goal).expect("reversed corridor connects");

        assert!(approx_xz(path[0], start));
        assert!(approx_xz(*path.last().unwrap(), goal));
        let inset_corner = Vec3::new(4.0, 0.0, 4.0 + graph.agent.radius + SKIN_DISTANCE);
        let bends_at_inset_corner = path[1..path.len() - 1]
            .iter()
            .any(|w| approx_xz(*w, inset_corner));
        assert!(
            bends_at_inset_corner,
            "reversed L corridor must still bend inset from its inner corner {inset_corner:?}, got {path:?}"
        );
    }

    #[test]
    fn funnel_uses_midpoint_for_equal_effective_diameter_with_unequal_endpoint_y() {
        let endpoint = Vec3::new(4.0, 1.0, 4.0);
        let opposite_endpoint = Vec3::new(4.74, 3.0, 4.0);

        let gates = inset_portals(&[(endpoint, opposite_endpoint)], 0.37).unwrap();
        let gate = gates[0];

        // Regression: 3D width treated this stepped portal as wide even though
        // its horizontal width is exactly the inclusive midpoint threshold.
        let midpoint = Vec3::new(4.37, 2.0, 4.0);
        assert!(gate.left.point.is_finite() && gate.right.point.is_finite());
        assert!(gate.left.point.abs_diff_eq(midpoint, EPS));
        assert!(gate.right.point.abs_diff_eq(midpoint, EPS));
    }

    #[test]
    fn funnel_insets_wide_unequal_y_portal_by_horizontal_fraction() {
        let left = Vec3::new(0.0, 1.0, 4.0);
        let right = Vec3::new(2.0, 3.0, 4.0);

        let gates = inset_portals(&[(left, right)], 0.4).unwrap();
        let gate = gates[0];

        assert!(gate.left.point.abs_diff_eq(Vec3::new(0.4, 1.4, 4.0), EPS));
        assert!(gate.right.point.abs_diff_eq(Vec3::new(1.6, 2.6, 4.0), EPS));
    }

    #[test]
    fn find_path_repairs_oblique_straight_chord_near_raw_portal_endpoint() {
        let mut navmesh = section(
            vec![region(0, 0, 4, 4), region(0, 4, 4, 8)],
            vec![NavPortal {
                region_a: 0,
                region_b: 1,
                left: [0.0, 0.0, 4.0],
                right: [4.0, 0.0, 4.0],
            }],
        );
        navmesh.agent_radius = 0.35;
        let graph = NavGraph::from_section(&navmesh);
        let raw_endpoint = Vec3::new(0.0, 0.0, 4.0);
        let clearance = graph.agent.radius + SKIN_DISTANCE;
        let start = Vec3::new(0.0, 0.0, 3.0);
        let goal = Vec3::new(0.74, 0.0, 5.0);

        assert!(
            segment_point_distance_xz(start, goal, raw_endpoint) < clearance,
            "fixture must reproduce the oblique straight-chord failure"
        );
        let path = find_path(&graph, start, goal).expect("connected corridor");
        assert!(
            path.len() > 2,
            "unsafe straight chord must be repaired: {path:?}"
        );
        assert!(path.mandatory_waypoints.iter().any(|mandatory| *mandatory));
        for segment in path.windows(2) {
            assert!(
                segment_point_distance_xz(segment[0], segment[1], raw_endpoint) + EPS >= clearance,
                "repaired segment {segment:?} cuts endpoint disk; path={path:?}"
            );
        }
    }

    #[test]
    fn find_path_rejects_finite_portal_endpoints_whose_delta_overflows() {
        let graph = NavGraph::from_section(&section(
            vec![region(0, 0, 4, 4), region(0, 4, 4, 8)],
            vec![NavPortal {
                region_a: 0,
                region_b: 1,
                left: [f32::MAX, 0.0, 4.0],
                right: [-f32::MAX, 0.0, 4.0],
            }],
        ));

        // Regression: finite endpoint subtraction overflowed while insetting,
        // and NaN gates collapsed the funnel to a bad direct route.
        let path = find_path(&graph, Vec3::new(1.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 6.0));
        assert!(path.is_none());
    }

    #[test]
    fn find_path_keeps_every_segment_crossing_inside_preinset_portals() {
        let mut navmesh = section(
            vec![
                region(7, 0, 9, 1),
                region(0, 1, 8, 2),
                region(0, 2, 6, 3),
                region(3, 3, 5, 5),
            ],
            vec![
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [7.0, 0.0, 1.0],
                    right: [8.0, 0.0, 1.0],
                },
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [0.0, 0.0, 2.0],
                    right: [6.0, 0.0, 2.0],
                },
                NavPortal {
                    region_a: 2,
                    region_b: 3,
                    left: [3.0, 0.0, 3.0],
                    right: [5.0, 0.0, 3.0],
                },
            ],
        );
        navmesh.agent_radius = 0.35;
        let graph = NavGraph::from_section(&navmesh);
        let start = Vec3::new(8.0, 0.0, 0.2);
        let goal = Vec3::new(4.0, 0.0, 4.0);
        let path = find_path(&graph, start, goal).expect("four-region corridor connects");
        let inset = graph.agent.radius + SKIN_DISTANCE;

        // Regression: the returned corner was inset while the funnel apex stayed
        // raw, letting a later segment cross the first portal outside its gate.
        for (portal_z, raw_min_x, raw_max_x) in [(1.0, 7.0, 8.0), (2.0, 0.0, 6.0), (3.0, 3.0, 5.0)]
        {
            let crossing = path.windows(2).find_map(|segment| {
                let dz = segment[1].z - segment[0].z;
                if dz.abs() <= EPS {
                    return None;
                }
                let t = (portal_z - segment[0].z) / dz;
                (-EPS..=1.0 + EPS)
                    .contains(&t)
                    .then_some(segment[0].x + t * (segment[1].x - segment[0].x))
            });
            let crossing_x = crossing.expect("path must cross each corridor portal");
            assert!(
                crossing_x + EPS >= raw_min_x + inset && crossing_x - EPS <= raw_max_x - inset,
                "portal z={portal_z} crossing x={crossing_x} leaves inset range [{}, {}], path={path:?}",
                raw_min_x + inset,
                raw_max_x - inset,
            );
        }
    }

    #[test]
    fn find_path_follows_cheaper_of_two_doorways_between_same_region_pair() {
        // Region 0 and region 1 are joined by TWO distinct portals at different X
        // offsets. A* must select the doorway cheaper from the true start and
        // goal, and the funnel must pull through THAT doorway — the one A*
        // costed — not whichever appears first in the portal array.
        //
        // Both endpoints sit at x=6. The near doorway [6,8] is cheaper from
        // those endpoint anchors than the far doorway [0,2], so A* picks it.
        let graph = NavGraph::from_section(&section(
            vec![region(4, 0, 8, 4), region(0, 4, 8, 8)],
            vec![
                // Doorway near x=1 (the FAR / costlier one).
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [0.0, 0.0, 4.0],
                    right: [2.0, 0.0, 4.0],
                },
                // Doorway near x=7 (the CHEAP one A* should select).
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [6.0, 0.0, 4.0],
                    right: [8.0, 0.0, 4.0],
                },
            ],
        ));
        let start = Vec3::new(6.0, 0.0, 1.0);
        let goal = Vec3::new(6.0, 0.0, 7.0);
        let path = find_path(&graph, start, goal).expect("two-doorway corridor connects");

        // Both start and goal sit at x=6. Routing through the far doorway [0,2]
        // would force an interior waypoint at x <= 2; the cheap doorway [6,8]
        // lets the funnel stay near x=6. A first-match portal pick (which would
        // grab the far doorway, index 0) would string-pull through x<=2.
        let detours_through_far_door = path.iter().any(|w| w.x <= 2.0 + EPS);
        assert!(
            !detours_through_far_door,
            "funnel must follow the cheaper doorway A* selected (near x=6), not the far one: {path:?}"
        );
        assert!(approx_xz(path[0], start));
        assert!(approx_xz(*path.last().unwrap(), goal));
    }

    #[test]
    fn find_path_exits_the_doorway_nearest_the_start_from_one_large_region() {
        // AC6: one large region offers TWO doorways toward the goal region. Each
        // agent must leave through the doorway beside where it actually stands —
        // the true-start-anchored A*'s discriminating case. The old
        // centroid-anchored cost charged both starts from the same region center,
        // so it would send one of them across the room to the wrong doorway.
        //
        // region 0 (large room) [0,8) x [0,4); region 1 (goal room) [0,8) x [4,8).
        // Two doorways at z=4: door A over x in [0,2], door B over x in [6,8].
        let make_graph = || {
            NavGraph::from_section(&section(
                vec![region(0, 0, 8, 4), region(0, 4, 8, 8)],
                vec![
                    // Door A (near x=1).
                    NavPortal {
                        region_a: 0,
                        region_b: 1,
                        left: [0.0, 0.0, 4.0],
                        right: [2.0, 0.0, 4.0],
                    },
                    // Door B (near x=7).
                    NavPortal {
                        region_a: 0,
                        region_b: 1,
                        left: [6.0, 0.0, 4.0],
                        right: [8.0, 0.0, 4.0],
                    },
                ],
            ))
        };
        let goal = Vec3::new(4.0, 0.0, 6.0); // centered in the goal room

        // Where does the path cross the z=4 doorway line?
        let crossing_x = |path: &NavPath| -> f32 {
            path.windows(2)
                .find_map(|seg| {
                    let dz = seg[1].z - seg[0].z;
                    if dz.abs() <= EPS {
                        return None;
                    }
                    let t = (4.0 - seg[0].z) / dz;
                    (-EPS..=1.0 + EPS)
                        .contains(&t)
                        .then_some(seg[0].x + t * (seg[1].x - seg[0].x))
                })
                .expect("path must cross the z=4 doorway line")
        };

        // Start beside door A → exit through door A (x in [0,2] band).
        let graph = make_graph();
        let path_a = find_path(&graph, Vec3::new(1.0, 0.0, 2.0), goal).expect("routes via door A");
        let xa = crossing_x(&path_a);
        assert!(
            xa <= 2.0 + EPS,
            "agent beside door A must exit through it (x<=2), crossed at x={xa}: {path_a:?}"
        );

        // Start beside door B → exit through door B (x in [6,8] band). The
        // centroid metric would send this one through the same door as start A.
        let path_b = find_path(&graph, Vec3::new(7.0, 0.0, 2.0), goal).expect("routes via door B");
        let xb = crossing_x(&path_b);
        assert!(
            xb >= 6.0 - EPS,
            "agent beside door B must exit through it (x>=6), crossed at x={xb}: {path_b:?}"
        );
    }

    #[test]
    fn find_path_routes_bent_twin_portal_chicane_without_dropping_to_none() {
        // Guards `ensure_endpoint_clearance` against dropping a routable bent
        // twin-portal chicane to `None`. The funnel's naive chord grazes a raw
        // endpoint disk; the repair must bevel it clear and still return `Some`
        // with every segment clearing every wide-portal raw endpoint.
        //
        // Fixture gap size is load-bearing. The repair offsets bevels along the
        // portal normal (axis-aligned), so it can only thread a pinch gap that is
        // comfortably wider than `2 * clearance` — an axis-aligned route exists
        // there with margin. The two convex corners are set ~0.94 apart against a
        // 0.64 (`2 * clearance`) minimum, a ~0.30 m safe gap. That is wide enough
        // for a clean bevel route yet tight enough that the naive chord still cuts
        // corner_b's disk (~0.077 m of incursion), so the repair genuinely fires
        // rather than the corridor collapsing to a trivial straight `[start,
        // goal]`. A gap only marginally above `2 * clearance` (e.g. ~0.05 m) has
        // no axis-aligned threading — the sole clear route is a segment tilted off
        // the normal axis, which this repair does not emit — so shrinking the gap
        // would make the drop a genuine geometric limit, not a regression.
        //
        // Regions are integer cells for `region_at`; the portal geometry is float.
        let mut navmesh = section(
            vec![region(0, 0, 6, 2), region(0, 2, 6, 3), region(0, 3, 6, 6)],
            vec![
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [0.0, 0.0, 2.0],
                    right: [3.2, 0.0, 2.0],
                },
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [2.4, 0.0, 2.5],
                    right: [6.0, 0.0, 2.5],
                },
            ],
        );
        navmesh.agent_radius = 0.3;
        let graph = NavGraph::from_section(&navmesh);
        let clearance = graph.agent.radius + SKIN_DISTANCE;

        // The two convex pinch corners are distinct and comfortably more than
        // 2*clearance apart — a real safe gap the axis-aligned repair can thread.
        let corner_a = Vec3::new(3.2, 0.0, 2.0);
        let corner_b = Vec3::new(2.4, 0.0, 2.5);
        assert!(distance_xz(corner_a, corner_b) > 2.0 * clearance + 0.25);

        let start = Vec3::new(1.0, 0.0, 0.5);
        let goal = Vec3::new(4.0, 0.0, 4.0);
        let path =
            find_path(&graph, start, goal).expect("routable twin-portal chicane must not drop");

        assert!(approx_xz(path[0], start));
        assert!(approx_xz(*path.last().unwrap(), goal));
        // The repair must genuinely fire: the naive funnel chord cuts corner_b's
        // disk, so the returned path bends at a clearance-mandated waypoint rather
        // than collapsing to a straight `[start, goal]`.
        assert!(
            path.len() > 2 && path.mandatory_waypoints.iter().any(|mandatory| *mandatory),
            "endpoint-clearance repair must insert a mandatory bend: {path:?}"
        );

        // Guarantee: every returned segment clears every wide-portal raw endpoint
        // by the effective clearance, within test epsilon.
        let raw_endpoints = [
            Vec3::new(0.0, 0.0, 2.0),
            corner_a,
            corner_b,
            Vec3::new(6.0, 0.0, 2.5),
        ];
        for segment in path.windows(2) {
            for raw in raw_endpoints {
                assert!(
                    segment_point_distance_xz(segment[0], segment[1], raw) + EPS >= clearance,
                    "segment {segment:?} cuts raw endpoint {raw:?}; path={path:?}"
                );
            }
        }
    }

    #[test]
    fn find_path_projects_both_terminals_in_wide_endpoint_disks_to_standoffs() {
        // Both endpoints snapped into a disk at once on one funnelled L route: the
        // start hugs the (0,*,4) jamb and the goal hugs the (4,*,8) endpoint, each
        // inside its wide-portal clearance disk. The start branch (`repaired[0]`)
        // and the goal branch (`repaired[last]`) must BOTH project to boundary
        // standoffs and the corridor must still route. Combines the two single-side
        // R1 fixtures to pin their interaction.
        let graph = NavGraph::from_section(&l_corridor_section());
        let clearance = graph.agent.radius + SKIN_DISTANCE;
        let start_jamb = Vec3::new(0.0, 0.0, 4.0);
        let goal_endpoint = Vec3::new(4.0, 0.0, 8.0);
        let start = Vec3::new(0.2, 0.0, 3.9);
        let goal = Vec3::new(4.1, 0.0, 7.8);
        assert_eq!(graph.region_at(start), Some(0), "start is in region 0");
        assert_eq!(graph.region_at(goal), Some(2), "goal is in region 2");
        assert!(
            distance_xz(start, start_jamb) < clearance
                && distance_xz(goal, goal_endpoint) < clearance,
            "fixture must place BOTH terminals inside their endpoint disks"
        );

        let path = find_path(&graph, start, goal)
            .expect("both-terminals-in-disk corridor must not drop to None");

        assert!(
            !approx_xz(path[0], start),
            "start terminal must be projected off its raw position: {path:?}"
        );
        assert!(
            distance_xz(path[0], start_jamb) + EPS >= clearance,
            "projected start must clear its endpoint disk: {path:?}"
        );
        assert!(
            !approx_xz(*path.last().unwrap(), goal),
            "goal terminal must be projected off its raw position: {path:?}"
        );
        assert!(
            distance_xz(*path.last().unwrap(), goal_endpoint) + EPS >= clearance,
            "projected goal must clear its endpoint disk: {path:?}"
        );

        // Interior clearance still holds: no segment cuts any wide-portal endpoint.
        for segment in path.windows(2) {
            for raw in L_CORRIDOR_ENDPOINTS {
                assert!(
                    segment_point_distance_xz(segment[0], segment[1], raw) + EPS >= clearance,
                    "segment {segment:?} cuts endpoint {raw:?}; path={path:?}"
                );
            }
        }
    }

    #[test]
    fn find_path_returns_none_for_unthreadable_pinch_gap_limit() {
        // Characterizes the KNOWN pinch-gap limit (see the twin-portal chicane
        // test): the endpoint-clearance repair offsets bevels along the portal
        // normal (axis-aligned), so it cannot thread a pinch narrower than
        // `2 * clearance`. Here the two convex corners are 0.5 apart — BELOW
        // `2 * clearance` (0.64) — so their clearance disks OVERLAP and no route
        // crosses the throat clear (portal 0-1 ends at x=2.7, portal 1-2 starts at
        // x=2.7, so any crossing passes the overlapping disks). The funnel's tight
        // route through the throat cannot be repaired clear, so `find_path` bails to
        // a clean `None` (the repair budget bounds the churn). This is the documented
        // residual, NOT a bug: a `None` here is expected, and the test guards that it
        // stays graceful — no panic, no NaN, no emitted path that grazes the disks.
        // The start is a snapped eroded-band terminal (region_at `None`) that reaches
        // this limit, so the `None` comes from the repair, not from endpoint resolve.
        let mut navmesh = section(
            vec![
                region(0, 0, 60, 20),
                region(0, 20, 60, 25),
                region(0, 25, 60, 60),
            ],
            vec![
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [0.0, 0.0, 2.0],
                    right: [2.7, 0.0, 2.0],
                },
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [2.7, 0.0, 2.5],
                    right: [6.0, 0.0, 2.5],
                },
            ],
        );
        navmesh.cell_size = 0.1;
        navmesh.agent_radius = 0.3;
        let graph = NavGraph::from_section(&navmesh);
        let clearance = graph.agent.radius + SKIN_DISTANCE;

        // The two convex pinch corners overlap: distance < 2 * clearance, so the
        // throat between them has no clearance-safe crossing.
        let corner_a = Vec3::new(2.7, 0.0, 2.0);
        let corner_b = Vec3::new(2.7, 0.0, 2.5);
        assert!(
            distance_xz(corner_a, corner_b) < 2.0 * clearance,
            "fixture must overlap the disks so the throat is genuinely unroutable"
        );

        // Start snapped from the eroded band (region_at `None`) just below region 0;
        // it must still resolve so the `None` is attributable to the pinch repair.
        let start = Vec3::new(1.0, 0.0, -0.2);
        let goal = Vec3::new(4.0, 0.0, 4.0);
        assert!(
            graph.region_at(start).is_none() && graph.resolve_region_at(start).is_some(),
            "start must be off-mesh yet snap onto the graph"
        );
        assert_eq!(graph.region_at(goal), Some(2), "goal is in region 2");

        assert!(
            find_path(&graph, start, goal).is_none(),
            "an unthreadable sub-2*clearance pinch must drop to a clean None"
        );
    }

    const LIFT: u32 = 3;
    /// The lift's top dock: as high as the east floor.
    const LIFT_TOP: f32 = 8.0;

    /// A lift whose deck spans x 10..14, z 3..7, docked low between the west
    /// floor (region 0) and, docked high, the east floor (region 2). A corridor
    /// north of the shaft (region 1) walks round from west to east.
    fn lift_and_walk_round() -> (NavGraph, crate::kinematic_mover::MoverDockTable) {
        let region = |x0, z0, x1, z1, low, high| NavRegion {
            x0,
            z0,
            x1,
            z1,
            floor_y_min: low,
            floor_y_max: high,
            slope_deg: 0.0,
        };
        let mut section = section(
            vec![
                region(0, 0, 10, 10, 0.0, 0.0),
                region(6, 10, 14, 12, 0.0, LIFT_TOP),
                region(14, 0, 24, 12, LIFT_TOP, LIFT_TOP),
            ],
            vec![
                NavPortal {
                    region_a: 0,
                    region_b: 1,
                    left: [6.0, 0.0, 10.0],
                    right: [10.0, 0.0, 10.0],
                },
                NavPortal {
                    region_a: 1,
                    region_b: 2,
                    left: [14.0, LIFT_TOP, 12.0],
                    right: [14.0, LIFT_TOP, 10.0],
                },
            ],
        );
        section.links = vec![
            NavMoverLink {
                mover_id: LIFT,
                waypoint: 0,
                region: 0,
                left: [10.0, 0.0, 3.0],
                right: [10.0, 0.0, 7.0],
            },
            NavMoverLink {
                mover_id: LIFT,
                waypoint: 1,
                region: 2,
                left: [14.0, LIFT_TOP, 7.0],
                right: [14.0, LIFT_TOP, 3.0],
            },
        ];
        let mut graph = NavGraph::from_section(&section);
        graph.validate_mover_records(&[crate::nav::NavMoverBound {
            mover_id: LIFT,
            waypoint_heights: vec![0.0, LIFT_TOP],
        }]);

        let mut movers = crate::kinematic_mover::MoverTickStateTable::default();
        movers.watch_mover_docks(&[], &[(LIFT, 0), (LIFT, 1)]);
        let mut docks = movers.docks().clone();
        // Started and waiting at its low dock: it rests there and will leave.
        docks.update(&postretro_entities::KinematicMoverComponent::new(
            LIFT,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::Y * LIFT_TOP],
                waypoint_names: vec!["low".into(), "high".into()],
                speed_mps: 2.0,
                wait_ms: 500.0,
                mode: postretro_entities::KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        ));
        (graph, docks)
    }

    /// A body of `height` standing on the lift's deck at its low dock.
    fn aboard(height: f32) -> NavStart<'static> {
        NavStart {
            position: Vec3::new(12.0, height * 0.5 + SKIN_DISTANCE, 5.0),
            ground: GroundRef::Mover(LIFT),
            height,
            slopes: default_slopes(),
            on_unclimbable: false,
        }
    }

    // A ride from the deck costs its climb, as one boarded from the floor does:
    // here the walk round is shorter than the ride's standing price plus its
    // 8 m rise, though not shorter than the standing price alone.
    #[test]
    fn a_ride_from_the_deck_costs_its_climb_like_one_boarded_from_the_floor() {
        let (graph, docks) = lift_and_walk_round();
        let gate = NavGate::new(&docks);
        let goal = Vec3::new(20.0, LIFT_TOP + 0.9 + SKIN_DISTANCE, 5.0);

        let path = find_path_from(&graph, gate, aboard(1.8), goal).expect("a route east");

        assert!(path.ride().is_none(), "walked round: {path:?}");
        assert!(
            path.iter().any(|point| point.z > 10.0),
            "through the north corridor: {path:?}"
        );
    }

    // The deck surface a body stands on comes from its own height, not the
    // baked agent's: a short body on the deck still leaves by the deck's links.
    #[test]
    fn a_body_on_a_lift_finds_its_deck_from_its_own_height() {
        let (graph, docks) = lift_and_walk_round();
        let gate = NavGate::new(&docks);
        let west = Vec3::new(5.0, 0.9 + SKIN_DISTANCE, 5.0);

        let short = aboard(0.8);
        assert!(
            find_path_from(&graph, gate, short, west).is_some(),
            "it steps off onto the west floor"
        );
        let misread = NavStart {
            height: graph.agent_params().height,
            ..short
        };
        assert!(
            find_path_from(&graph, gate, misread, west).is_none(),
            "read at the baked height, its feet sit below the deck"
        );
    }

    // Known failure, outside the E17 mover work: the mover-setpiece riders'
    // route out of the risen room rounds this corner. The bake's rounded
    // erosion at a floor hole leaves one-cell strips whose portal endpoints sit
    // about 0.35 m apart; their clearance disks overlap, each bevel lands inside the
    // next disk, and the repair spends its budget, so the route reads as none.
    #[test]
    #[ignore = "known failure: clearance repair livelocks on a stepped eroded corner"]
    fn a_route_rounds_a_stepped_eroded_corner() {
        // The regions and portals `mover-setpiece` bakes at the rising-room
        // shaft's corner, re-indexed west to east.
        let strip = |x0, z0, x1| NavRegion {
            x0,
            z0,
            x1,
            z1: 127,
            floor_y_min: 0.0,
            floor_y_max: 0.0,
            slope_deg: 0.0,
        };
        let step = |region_a: u32, x: f32, z: f32| NavPortal {
            region_a,
            region_b: region_a + 1,
            left: [x, 0.0, -0.762],
            right: [x, 0.0, z],
        };
        let section = NavMeshSection {
            origin: [-40.64, -4.8768, -32.512],
            cell_size: 0.25,
            dim_x: 163,
            dim_z: 131,
            agent_radius: 0.4,
            step_height: 0.5,
            ..section(
                vec![
                    strip(113, 49, 147),
                    strip(147, 48, 148),
                    strip(148, 47, 149),
                    strip(149, 12, 160),
                ],
                vec![
                    step(0, -3.89, -20.262),
                    step(1, -3.64, -20.512),
                    step(2, -3.39, -20.762),
                ],
            )
        };
        let graph = NavGraph::from_section(&section);
        let start = Vec3::new(-5.0, 0.0, -10.0);
        let goal = Vec3::new(-2.0, 0.0, -27.0);
        assert_eq!(graph.region_at(start), Some(0));
        assert_eq!(graph.region_at(goal), Some(3));
        assert!(
            find_path(&graph, start, goal).is_some(),
            "a corridor joins the two regions, so a route exists"
        );
    }
}
