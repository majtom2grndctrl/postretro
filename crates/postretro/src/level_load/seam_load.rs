//! What a load beside the running level tells of itself before its pools exist:
//! its window at the seam it is loaded for, and what the fit guard weighs it at.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use std::collections::HashMap;
use std::path::Path;

use postretro_level_format::level_load_cost::{
    LevelLoadCost, LevelModels, LoadAssets, ModelLoad, price_level_load,
};
use postretro_level_format::pool_window_cost::{
    WindowRoleBytes, WindowedLightmapPools, price_pool_window,
};
use postretro_level_format::prm::cache_filename_for_key;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::seam_window::SeamWindow;
use postretro_render_cpu::sh_residency::WholeShPool;
use postretro_renderer::LoadPrice;

use super::ArrivalCells;

/// A load through a seam, once it is read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SeamLoad {
    /// The level has no window at the seam: nothing bounds the pools it would
    /// make beside the running level, so it makes none.
    NoWindow,
    Windowed(Box<WindowedLoad>),
}

/// A level whose first pools take its window at the seam.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WindowedLoad {
    pub(crate) window: SeamWindow,
    /// Where a swap through the seam places its players.
    arrival: ArrivalCells,
    /// All the level holds but its streamed pools.
    own: LevelLoadCost,
    first_pools: WindowRoleBytes,
    streams_lightmap: bool,
    fog_pixel_scale: u32,
    draws_fluid: bool,
}

impl WindowedLoad {
    /// What the renderer prices the load from.
    pub(crate) fn price(&self) -> LoadPrice<'_> {
        LoadPrice {
            own: &self.own,
            first_pools: self.first_pools,
            streams_lightmap: self.streams_lightmap,
            fog_pixel_scale: self.fog_pixel_scale,
            draws_fluid: self.draws_fluid,
        }
    }

    pub(crate) fn arrival(&self) -> &ArrivalCells {
        &self.arrival
    }

    /// Whether the price misses a model the load could not read.
    pub(crate) fn is_lower_bound(&self) -> bool {
        self.own.is_lower_bound()
    }
}

#[cfg(test)]
impl SeamLoad {
    /// A load of `world` that prices nothing, through a seam in the cells
    /// `seam`.
    pub(crate) fn arriving_in(world: &LevelWorld, seam: &[u32]) -> Self {
        let cells = postretro_render_cpu::seam_window::SeamWindowCells {
            seam: seam.to_vec(),
            ..Default::default()
        };
        Self::Windowed(Box::new(WindowedLoad {
            arrival: ArrivalCells::at_seam(world, &cells),
            window: SeamWindow {
                cells,
                pools: Default::default(),
            },
            own: LevelLoadCost::default(),
            first_pools: WindowRoleBytes::default(),
            streams_lightmap: false,
            fog_pixel_scale: 1,
            draws_fluid: false,
        }))
    }
}

/// What prep learned of the level, apart from the products the build takes.
pub(super) struct SeamLoadParts {
    pub(super) window: SeamWindow,
    pub(super) sh: Option<WholeShPool>,
    pub(super) lightmap: Option<WindowedLightmapPools>,
    pub(super) draws_fluid: bool,
    /// Every model the load reads.
    pub(super) handles: Vec<String>,
    /// Each of those that could be read, at what it uploads: none where the
    /// cache holds it.
    pub(super) models: HashMap<String, ModelLoad>,
}

/// Prices the load from the level as assembled. Reads the material bundles it
/// names, so it runs on the load pool.
pub(super) fn price_seam_load(
    world: &LevelWorld,
    parts: SeamLoadParts,
    prm_cache_root: &Path,
) -> Result<WindowedLoad, String> {
    let streams_lightmap = parts.lightmap.is_some();
    let pools = crate::render::windowed_level_pools(world, parts.sh, parts.lightmap)
        .map_err(|error| format!("{error:#}"))?;
    let cost =
        price_pool_window(&pools, &parts.window.pools).map_err(|error| format!("{error:#}"))?;
    let mut assets = PreppedAssets {
        prm_cache_root,
        models: &parts.models,
    };
    Ok(WindowedLoad {
        own: price_level_load(
            &world.priced_load(LevelModels::All(&parts.handles)),
            &mut assets,
        ),
        arrival: ArrivalCells::at_seam(world, &parts.window.cells),
        window: parts.window,
        first_pools: cost.first_pool,
        streams_lightmap,
        fog_pixel_scale: world.fog_pixel_scale,
        draws_fluid: parts.draws_fluid,
    })
}

struct PreppedAssets<'a> {
    prm_cache_root: &'a Path,
    models: &'a HashMap<String, ModelLoad>,
}

impl LoadAssets for PreppedAssets<'_> {
    fn material_sidecar(&mut self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let name = format!("{}.prm", cache_filename_for_key(key));
        std::fs::read(self.prm_cache_root.join(name)).ok()
    }

    fn model(&mut self, handle: &str) -> Option<ModelLoad> {
        self.models.get(handle).cloned()
    }
}

#[cfg(test)]
#[path = "seam_load_tests.rs"]
mod tests;
