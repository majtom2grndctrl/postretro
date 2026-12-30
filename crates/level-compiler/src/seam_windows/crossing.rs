//! How long a player takes from the edge of a seam's prefetch region to the
//! seam: the time the next level has to load in.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use postretro_level_format::portal_graph::HubGraph;

use super::SUSTAINED_SPEED_METERS_PER_SECOND;

/// Where a player's run at the seam starts, and its metres along portals, the
/// measure a generated region is drawn by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum RegionCrossing {
    /// At the region's nearest way in from outside.
    WayIn(f64),
    /// At the region's far end: nothing but the seam leads out of it, and the
    /// seam opens only into it.
    FarEnd(f64),
    /// At the region's far end: nothing but the seam leads out of it, but a way
    /// from outside opens straight into the seam.
    PastRegion(f64),
    /// No way leads from the region to the seam.
    Apart,
}

impl RegionCrossing {
    /// The crossing of a window's region, generated or authored, from the
    /// window's three ascending cell lists. A way in that opens straight into
    /// the seam crosses no region, so it counts only where there is no other.
    pub(crate) fn of(hubs: &HubGraph, seam: &[u32], region: &[u32], window: &[u32]) -> Self {
        let holds = |cells: &[u32], cell: u32| cells.binary_search(&cell).is_ok();
        let approach = |cell: u32| holds(region, cell) && !holds(seam, cell);
        // The window is the region and one hop, so these are every neighbour a
        // player can stand in.
        let outside = |cell: u32| holds(window, cell) && !holds(region, cell);
        let past = hubs.meters_past(seam);
        let joins = |[front, back]: [u32; 2], inner: &dyn Fn(u32) -> bool| {
            (inner(front) && outside(back)) || (inner(back) && outside(front))
        };
        let way_in = past
            .portals
            .iter()
            .filter(|&&(sides, _)| joins(sides, &approach))
            .map(|&(_, meters)| meters)
            .filter(|meters| meters.is_finite())
            .min_by(f64::total_cmp);
        if let Some(meters) = way_in {
            return Self::WayIn(meters);
        }
        if region == seam {
            return Self::WayIn(0.0);
        }
        let far_end = region
            .iter()
            .filter(|&&cell| approach(cell))
            .map(|&cell| past.cells[cell as usize])
            .filter(|meters| meters.is_finite())
            .max_by(f64::total_cmp);
        let straight_in = past
            .portals
            .iter()
            .any(|&(sides, _)| joins(sides, &|cell| holds(seam, cell)));
        match far_end {
            None => Self::Apart,
            Some(meters) if straight_in => Self::PastRegion(meters),
            Some(meters) => Self::FarEnd(meters),
        }
    }

    /// `None` when the two are apart.
    pub(crate) fn seconds(self) -> Option<f64> {
        match self {
            Self::WayIn(meters) | Self::FarEnd(meters) | Self::PastRegion(meters) => {
                Some(meters / SUSTAINED_SPEED_METERS_PER_SECOND)
            }
            Self::Apart => None,
        }
    }
}
