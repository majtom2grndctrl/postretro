// What a character's slopes make of the navmesh: which regions its route may
// enter, and what a climb through one costs.
// See: context/lib/build_pipeline.md §Navigation bake (Slopes in routes)

use postretro_foundation::SlopeParams;

use crate::nav::NavGraph;

/// Metres one region's floor may stand above another's and still count as level
/// with it. A region is one level; this only absorbs rounding.
const LEVEL_TOLERANCE: f32 = 0.01;

/// Metres short of a whole cell's rise a climbable region must stand to be the
/// far side of a dip ([`SlopeRules::may_enter`]), so rounding makes no lip one.
const DIP_MARGIN: f32 = 0.001;

/// The navmesh as one character climbs it. A region is refused where the
/// character has no footing or gains nothing uphill, whichever way a route
/// would cross it, so none leads down a slope it could not climb back.
#[derive(Clone, Copy)]
pub(in crate::nav) struct SlopeRules<'a> {
    pub(super) graph: &'a NavGraph,
    slopes: &'a SlopeParams,
    /// Up to here, degrees, a region neither slows nor stops the character.
    full_speed_deg: f32,
}

impl<'a> SlopeRules<'a> {
    pub(in crate::nav) fn new(graph: &'a NavGraph, slopes: &'a SlopeParams) -> Self {
        Self {
            graph,
            slopes,
            full_speed_deg: slopes.full_speed_deg(),
        }
    }

    /// Share of full speed kept uphill in `region`. `None` where it is refused.
    fn scale(&self, region: usize) -> Option<f32> {
        let steepness = self.graph.regions[region].cell.slope_deg;
        // Nearly every region of a level: a search asks this of each it meets.
        if steepness <= self.full_speed_deg {
            return Some(1.0);
        }
        self.slopes.climbing_scale(steepness)
    }

    pub(in crate::nav) fn refuses(&self, region: usize) -> bool {
        self.scale(region).is_none()
    }

    /// Whether a route may cross from `left` into `entered`. A route is only
    /// ever on refused ground because it started there, and then it may leave
    /// downhill or along the level, never up.
    ///
    /// Floors are read at cell centres, so where a steep face runs straight into
    /// a gentler rise, the way out of the dip between them reads as uphill. It
    /// is open from a region with none lower beside it, and only where it stands
    /// less than one cell's rise higher. Over the face's top edge the ground
    /// stands at least that much higher, or, off the grid's axes, there is lower
    /// ground beside it too.
    pub(in crate::nav) fn may_enter(&self, left: usize, entered: usize) -> bool {
        if !self.refuses(left) {
            return !self.refuses(entered);
        }
        let rise = self.floor(entered) - self.floor(left);
        if rise <= LEVEL_TOLERANCE {
            return true;
        }
        let gentle = self.graph.regions[entered].cell.slope_deg.to_radians();
        let cell_rise = self.graph.cell_size() * gentle.tan();
        !self.refuses(entered) && rise < cell_rise - DIP_MARGIN && !self.has_lower_neighbour(left)
    }

    fn has_lower_neighbour(&self, region: usize) -> bool {
        let portals = self.graph.region_portal_indices(region);
        portals.iter().any(|&portal| {
            let portal = &self.graph.portals()[portal];
            let other = portal.region_a + portal.region_b - region as u32;
            self.floor(region) - self.floor(other as usize) > LEVEL_TOLERANCE
        })
    }

    /// Whether a route may step from `left` onto a mover whose edge there
    /// stands at `height`.
    pub(in crate::nav) fn may_board(&self, left: usize, height: f32) -> bool {
        !self.refuses(left) || height <= self.floor(left) + LEVEL_TOLERANCE
    }

    /// The region's floor height, midway through its band.
    pub(in crate::nav) fn floor(&self, region: usize) -> f32 {
        let region = &self.graph.regions()[region];
        0.5 * (region.floor_y_min + region.floor_y_max)
    }

    /// The height a route crosses `portal` at: midway between its two floors,
    /// so each region answers for its own share of a climb.
    pub(super) fn portal_height(&self, portal: usize) -> f32 {
        let portal = &self.graph.portals()[portal];
        0.5 * (self.floor(portal.region_a as usize) + self.floor(portal.region_b as usize))
    }

    /// The cost of `distance` metres on plan through `region`, rising `rise`,
    /// which is asked only where it matters:
    /// how far the character would walk on the flat in the same time. Only the
    /// uphill part is slowed, and never below the distance, so straight-line
    /// distance stays an admissible heuristic.
    pub(super) fn cost(&self, region: usize, rise: impl FnOnce() -> f32, distance: f32) -> f32 {
        let scale = self.scale(region).unwrap_or(1.0);
        if scale >= 1.0 {
            return distance;
        }
        let rise = rise();
        if rise <= 0.0 {
            return distance;
        }
        let slope = self.graph.regions()[region].cell.slope_deg.to_radians();
        let uphill = (rise / slope.tan()).min(distance);
        let across_sq = distance * distance - uphill * uphill;
        ((uphill / scale).powi(2) + across_sq).sqrt()
    }
}
