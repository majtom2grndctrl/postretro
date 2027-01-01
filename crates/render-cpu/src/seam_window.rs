//! A loaded level's window at one of its seams, in what sizes its streamed
//! pools.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_level_format::pool_window_cost::PoolWindow;
use postretro_level_format::seam_windows::SeamWindowRecord;
use postretro_level_format::seams::SeamMode;
use postretro_level_loader::LevelWorld;

use crate::sh_residency::window_pool_bound;

/// The window compiled for a seamless seam of a level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeamWindow {
    pub cells: SeamWindowCells,
    pub pools: PoolWindow,
}

/// The compiled cell sets at a seam, each ascending.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeamWindowCells {
    /// The cells the seam itself reaches into: where a player arrives through it,
    /// so what a swap frame places and lights first.
    pub seam: Vec<u32>,
    /// Where the level beyond the seam is wanted.
    pub region: Vec<u32>,
    /// The region and one portal hop past it.
    pub window: Vec<u32>,
}

impl SeamWindowCells {
    pub fn in_region(&self, cell: u32) -> bool {
        self.region.binary_search(&cell).is_ok()
    }

    pub fn in_window(&self, cell: u32) -> bool {
        self.window.binary_search(&cell).is_ok()
    }
}

impl SeamWindow {
    /// `world`'s window at the seam called `name`. `None` when it has no such
    /// seamless seam, no window compiled for it (a level built before windows
    /// has none), or a window without the figure its SH pools need.
    pub fn of_level(world: &LevelWorld, name: &str) -> Option<Self> {
        let index = world
            .seams
            .seams
            .iter()
            .position(|seam| seam.name == name && seam.mode == SeamMode::Seamless)?;
        let record = world.seam_windows.as_ref()?.record_for(index)?;
        Self::of_record(world, record)
    }

    fn of_record(world: &LevelWorld, record: &SeamWindowRecord) -> Option<Self> {
        let sh = match world.sh_stream_manifest() {
            Some(manifest) => window_pool_bound(
                &record.sh_bound,
                &manifest.cluster_directory().resources,
                world.baked_max_lead(),
            )?,
            None => Default::default(),
        };
        Some(Self {
            cells: SeamWindowCells {
                seam: record.seam_cells.clone(),
                region: record.region_cells.clone(),
                window: record.window_cells.clone(),
            },
            pools: PoolWindow {
                sh,
                lightmap: record.lightmap_layers,
            },
        })
    }
}
