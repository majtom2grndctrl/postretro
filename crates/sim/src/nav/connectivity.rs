// Which regions a body can get between, by portals, links and its own slopes,
// without pricing or pulling a route.
// See: context/lib/build_pipeline.md §Navigation bake (Slopes in routes)

use glam::Vec3;
use postretro_foundation::{GroundRef, SlopeParams};

use super::path::SlopeRules;
use super::{NavGate, NavGraph, NavStart, band_distance};

impl NavGraph {
    /// Whether two resolved endpoints connect through the portals and links
    /// open now, over ground `slopes` can climb. For a body on the ground it
    /// agrees with [`super::find_path_from`] but for one thing: it ignores which
    /// surface of a mover a link stands on, so a lift boarded at one deck and
    /// left at another reads as a way across where no route takes it.
    pub(crate) fn endpoints_are_topologically_connected(
        &self,
        gate: NavGate<'_>,
        slopes: &SlopeParams,
        start: Vec3,
        goal: Vec3,
    ) -> bool {
        let (Some(start), Some(goal)) = (
            self.region_to_walk(slopes, start),
            self.region_to_walk(slopes, goal),
        ) else {
            return false;
        };
        let always_open = self.gates.is_empty() && self.links.is_empty();
        self.may_connect(slopes, start, goal)
            && ((always_open && self.climbs_everywhere(slopes))
                || self.connected(Some(gate), slopes, start, goal))
    }

    /// Whether slopes alone let the body at `from` get to `goal`, with every
    /// mover taken as docked where it is needed. Also true where either end is
    /// off the mesh or on a mover, which says nothing about slopes, and at no
    /// cost in a level where nothing is too steep.
    pub(crate) fn slopes_allow(&self, from: NavStart<'_>, goal: Vec3) -> bool {
        if self.climbs_everywhere(from.slopes) || matches!(from.ground, GroundRef::Mover(_)) {
            return true;
        }
        match (
            self.region_stood_on(from),
            self.region_to_walk(from.slopes, goal),
        ) {
            (Some(start), Some(goal)) => {
                self.may_connect(from.slopes, start, goal)
                    && self.connected(None, from.slopes, start, goal)
            }
            _ => true,
        }
    }

    /// `false` where no route from region `start` to `goal` exists for `slopes`,
    /// whatever its doors and lifts do, in a few steps rather than a search of
    /// everything `start` reaches. `true` promises nothing. A start on refused
    /// ground is not judged: coming down off it is a way no slope measures.
    pub(super) fn may_connect(&self, slopes: &SlopeParams, start: usize, goal: usize) -> bool {
        self.refuses(slopes, start)
            || self
                .climbs
                .connects(start, goal, slopes.steepest_climb_deg())
    }

    /// The region a route for `slopes` ends in to reach `position`. Ground too
    /// steep for them is off their mesh, so a position on it resolves to the
    /// nearest ground they walk within the off-mesh snap tolerance, as one in
    /// the eroded band does: a route to a target on the first metre of a cliff
    /// ends at its foot ([`Self::end_of_route`]). A refused region where there
    /// is none.
    pub(crate) fn region_to_walk(&self, slopes: &SlopeParams, position: Vec3) -> Option<usize> {
        self.region_on_side(slopes, position, false)
    }

    /// [`Self::region_to_walk`], and the point a route to `goal` walks to: the
    /// goal itself, or the nearest to it on the region that stands in for ground
    /// the walker cannot climb, so nobody pushes against the face.
    pub(super) fn end_of_route(&self, slopes: &SlopeParams, goal: Vec3) -> Option<(usize, Vec3)> {
        let under = self.resolve_region_at(goal)?;
        let region = self.nearest_on_side(slopes, goal, under, false);
        if region == under {
            return Some((region, goal));
        }
        let rules = SlopeRules::new(self, slopes);
        let ([min_x, min_z], [max_x, max_z]) = {
            let footprint = &self.regions[region];
            (footprint.world_min_xz, footprint.world_max_xz)
        };
        let foot = Vec3::new(
            goal.x.min(max_x).max(min_x),
            goal.y + rules.floor(region) - rules.floor(under),
            goal.z.min(max_z).max(min_z),
        );
        Some((region, foot))
    }

    /// The region a body stands on. At a slope's edge the navmesh counts whole
    /// cells as slope or as level, so what the body last stood on decides which
    /// side it is on.
    pub(crate) fn region_stood_on(&self, from: NavStart<'_>) -> Option<usize> {
        self.region_on_side(from.slopes, from.position, from.on_unclimbable)
    }

    fn region_on_side(&self, slopes: &SlopeParams, position: Vec3, refused: bool) -> Option<usize> {
        let under = self.resolve_region_at(position)?;
        Some(self.nearest_on_side(slopes, position, under, refused))
    }

    /// `under`, the region at `position`, if `slopes` refuse it as `refused`
    /// says; else the nearest that is so, or `under` where none is near.
    fn nearest_on_side(
        &self,
        slopes: &SlopeParams,
        position: Vec3,
        under: usize,
        refused: bool,
    ) -> usize {
        if self.refuses(slopes, under) == refused {
            return under;
        }
        // A floor a storey under a ramp is no nearer to a body on the ramp.
        let near = |i: usize| band_distance(&self.regions[i], position.y) <= self.agent.height;
        self.nearest_region(position, |i| self.refuses(slopes, i) == refused && near(i))
            .unwrap_or(under)
    }

    /// Whether a route query can end at `position` for a body with `slopes`: it
    /// lies on a region, or within the off-mesh snap tolerance of one, that the
    /// body could walk onto.
    pub fn holds(&self, slopes: &SlopeParams, position: Vec3) -> bool {
        self.resolve_region_at(position)
            .is_some_and(|region| !self.refuses(slopes, region))
    }

    /// Whether routes for `slopes` stay off `region`.
    pub(crate) fn refuses(&self, slopes: &SlopeParams, region: usize) -> bool {
        SlopeRules::new(self, slopes).refuses(region)
    }

    fn climbs_everywhere(&self, slopes: &SlopeParams) -> bool {
        slopes.climbs_all_to(self.steepest_deg)
    }

    /// Flood from `start` across portals and links `slopes` allow. With a
    /// `gate`, only those open now: a link is open while its mover docks at its
    /// waypoint, and leads to the mover's other links as A* would, at the same
    /// dock or by a ride between termini. Off the per-tick path: only a refused
    /// route, and a knocked agent's check of the route it holds, reach it, and
    /// only in a level with mover records or ground too steep.
    fn connected(
        &self,
        gate: Option<NavGate<'_>>,
        slopes: &SlopeParams,
        start: usize,
        goal: usize,
    ) -> bool {
        if start == goal {
            return true;
        }
        let rules = SlopeRules::new(self, slopes);
        let mut seen = vec![false; self.regions.len()];
        let mut frontier = vec![start];
        seen[start] = true;
        let mut reach = |region: usize, frontier: &mut Vec<usize>| {
            if let Some(slot) = seen.get_mut(region)
                && !*slot
            {
                *slot = true;
                frontier.push(region);
            }
        };
        while let Some(region) = frontier.pop() {
            if region == goal {
                return true;
            }
            for &portal_index in self.region_portal_indices(region) {
                if gate.is_some_and(|gate| gate.portal_closed(self, portal_index)) {
                    continue;
                }
                let portal = &self.portals[portal_index];
                let next = if portal.region_a as usize == region {
                    portal.region_b as usize
                } else {
                    portal.region_a as usize
                };
                if next < self.regions.len() && rules.may_enter(region, next) {
                    reach(next, &mut frontier);
                }
            }
            for &boarding in self.region_links(region) {
                let board = &self.links[boarding];
                if !rules.may_board(region, board.left[1]) {
                    continue;
                }
                let rides = match gate {
                    None => true,
                    Some(gate) if !gate.docked_at(board.mover_id, board.waypoint) => continue,
                    Some(gate) => {
                        gate.rests_at_stops(board.mover_id)
                            && gate.moves_on_its_own(board.mover_id)
                            && self.is_terminus(board.mover_id, board.waypoint)
                    }
                };
                for exit in self.mover_links(board.mover_id) {
                    let exit = &self.links[exit];
                    let same_dock = exit.waypoint == board.waypoint;
                    let ridden =
                        rides && (gate.is_none() || self.is_terminus(exit.mover_id, exit.waypoint));
                    if (same_dock || ridden) && !rules.refuses(exit.region as usize) {
                        reach(exit.region as usize, &mut frontier);
                    }
                }
            }
        }
        false
    }
}
