//! What each seamless seam costs: its window, this map's share of the memory
//! target while the seam holds two maps, the lighting the map composes before a
//! player can enter it there, and the time its prefetch region gives.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use std::path::Path;

use postretro_level_format::cells::CellsSection;
use postretro_level_format::cluster_directory::{
    ClusterDirectorySection, ClusterResourceRecord, ShMandatoryBoundEntry,
};
use postretro_level_format::level_load_cost::{
    LevelLoad, LightmapLoad, LoadAssets, ModelLoad, ShLoad, StreamedShLoad, WholeShLoad,
    price_level_load,
};
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::mover_probe_channel::MoverDirectRecord;
use postretro_level_format::pool_window_cost::{
    PoolWindow, WindowedLightmapPools, WindowedPools, WindowedShPool, price_pool_window,
};
use postretro_level_format::portal_graph::{HubGraph, portal_graph_from_sections};
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::prm::cache_filename_for_key;
use postretro_level_format::seam_windows::SeamWindowsSection;
use postretro_level_format::seams::SeamsSection;
use postretro_level_format::sh_held_compose::{HeldComposeWork, HeldShLevel, ShDirectPasses};
use postretro_level_format::sh_pool_cost::sh_dense_slot_bytes;
use postretro_level_format::sh_pool_size::{ShPoolBound, ShPoolMap, ShSparseRows};
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;

use super::FinalizedShEmissionView;
use super::sh_mandatory_bound::{ClusterStorageDemand, dense_slot_textures};
use crate::seam_windows::RegionCrossing;

mod report;
#[cfg(test)]
mod tests;

use report::PricedSeam;
pub(crate) use report::SeamShareReport;

/// Where the build finds what a level names but does not hold.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LevelAssetRoots<'a> {
    /// The folder of baked `.prm` files.
    pub(crate) materials: &'a Path,
    /// The mod root model handles are relative to.
    pub(crate) content: &'a Path,
}

impl LoadAssets for LevelAssetRoots<'_> {
    fn material_sidecar(&mut self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let name = format!("{}.prm", cache_filename_for_key(key));
        std::fs::read(self.materials.join(name)).ok()
    }

    /// Silent on failure: baking the model's textures has already warned.
    fn model(&mut self, handle: &str) -> Option<ModelLoad> {
        let model = postretro_model::gltf_loader::load_model(&self.content.join(handle)).ok()?;
        Some(postretro_model::load_cost::model_load(&model))
    }
}

/// The streamed SH pool's sources; the level streams none without one.
pub(super) struct StreamedShPool<'a> {
    pub(super) demand: &'a ClusterStorageDemand,
    /// Id 49's bound tail, which `directory` does not hold yet.
    pub(super) level_bound: &'a [ShMandatoryBoundEntry],
    pub(super) directory: &'a ClusterDirectorySection,
    /// By window, the clusters the runtime settles before a player enters.
    pub(super) settle_clusters: &'a [Vec<u32>],
    pub(super) mover_direct_records: &'a [MoverDirectRecord],
}

pub(super) struct SeamShareInputs<'a> {
    pub(super) windows: &'a SeamWindowsSection,
    pub(super) seams: &'a SeamsSection,
    pub(super) emission: FinalizedShEmissionView<'a>,
    /// `None` when no id 50 was written.
    pub(super) sh_pool: Option<StreamedShPool<'a>>,
    pub(super) cells: &'a CellsSection,
    pub(super) portals: &'a PortalsSection,
    pub(super) lightmap: &'a LightmapSection,
    pub(super) shadowmask: Option<&'a ShadowmaskAtlasSection>,
    /// Id 51 was written.
    pub(super) lightmap_streams: bool,
    /// Every other section as packed: `sh` and `lightmap` are filled here.
    pub(super) load: LevelLoad<'a>,
}

/// Prices and reports every window. Only a map with a seamless seam pays for
/// it: pricing reads each texture bundle and model the level names.
pub(super) fn resolve_seam_share(
    inputs: SeamShareInputs<'_>,
    assets: &mut dyn LoadAssets,
) -> anyhow::Result<SeamShareReport> {
    let SeamShareInputs {
        windows,
        seams,
        emission,
        sh_pool,
        cells,
        portals,
        lightmap,
        shadowmask,
        lightmap_streams,
        load,
    } = inputs;
    let lightmap_index = lightmap.index();
    let shadowmask_index = shadowmask.map(ShadowmaskAtlasSection::index);
    let resources = sh_pool
        .as_ref()
        .map_or(&[][..], |pool| &pool.directory.resources);
    let level = LevelLoad {
        sh: Some(sh_load(emission, sh_pool.is_some())),
        lightmap: Some(LightmapLoad {
            lightmap: &lightmap_index,
            shadowmask: shadowmask_index.as_ref(),
            streamed: lightmap_streams,
        }),
        ..load
    };
    let pools = WindowedPools {
        sh: match &sh_pool {
            Some(pool) => windowed_sh_pool(emission, pool)?,
            None => None,
        },
        lightmap: (lightmap_streams && !lightmap_index.records.is_empty())
            .then(|| WindowedLightmapPools::of_indices(&lightmap_index, shadowmask_index.as_ref()))
            .flatten(),
    };
    let hubs = HubGraph::new(&portal_graph_from_sections(cells, portals));
    let priced = windows
        .records
        .iter()
        .enumerate()
        .map(|(window_index, record)| -> anyhow::Result<PricedSeam> {
            let seam = seams.seams.get(record.seam_index as usize).ok_or_else(|| {
                anyhow::anyhow!("SeamWindows: no seam {} to price", record.seam_index)
            })?;
            let window = PoolWindow {
                sh: sized_bound(&record.sh_bound, resources)?.unwrap_or_default(),
                lightmap: record.lightmap_layers,
            };
            Ok(PricedSeam {
                name: seam.name.clone(),
                window_bytes: price_pool_window(&pools, &window)?.larger().total(),
                settle: match &sh_pool {
                    Some(pool) => settle_work(emission, pool, window_index)?,
                    None => HeldComposeWork::default(),
                },
                crossing: RegionCrossing::of(
                    &hubs,
                    &record.seam_cells,
                    &record.region_cells,
                    &record.window_cells,
                ),
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let report = SeamShareReport::new(priced, price_level_load(&level, assets));
    report.log();
    Ok(report)
}

/// What the runtime composes for a window's settle set, by its own rule.
fn settle_work(
    emission: FinalizedShEmissionView<'_>,
    pool: &StreamedShPool<'_>,
    window_index: usize,
) -> anyhow::Result<HeldComposeWork> {
    let textures = dense_slot_textures(emission, pool.mover_direct_records);
    let level = HeldShLevel {
        directory: pool.directory,
        grid_dimensions: emission.octahedral.grid_dimensions,
        probes: &emission.octahedral.probes,
        direct_base: emission.direct.is_some(),
        passes: ShDirectPasses {
            direct: textures.direct_compose,
            animated: textures.animated_direct_compose,
        },
    };
    let clusters = pool
        .settle_clusters
        .get(window_index)
        .ok_or_else(|| anyhow::anyhow!("SeamWindows: window {window_index} has no settle set"))?;
    Ok(level.compose_work(clusters)?)
}

/// How the runtime will load the volumes, from the sections as packed.
fn sh_load(emission: FinalizedShEmissionView<'_>, streamed: bool) -> ShLoad {
    if streamed {
        ShLoad::Streamed(StreamedShLoad {
            grid_dimensions: emission.octahedral.grid_dimensions,
            direct: emission.direct.is_some() || emission.direct_delta.is_some(),
            animated_direct: emission.animated_direct_delta.is_some(),
        })
    } else {
        ShLoad::Whole(WholeShLoad::of_sections(
            emission.octahedral,
            emission.direct,
            emission.delta,
            emission.direct_delta,
            emission.animated_direct_delta,
        ))
    }
}

/// `None` when the level has no probe to pool.
fn windowed_sh_pool(
    emission: FinalizedShEmissionView<'_>,
    pool: &StreamedShPool<'_>,
) -> anyhow::Result<Option<WindowedShPool>> {
    let Some(whole_map) = sized_bound(pool.level_bound, &pool.directory.resources)? else {
        return Ok(None);
    };
    let textures = dense_slot_textures(emission, pool.mover_direct_records);
    let slot_bytes = sh_dense_slot_bytes(textures).ok_or_else(|| {
        anyhow::anyhow!("SeamWindows: the pool cannot allocate atlas formats {textures:?}")
    })?;
    let dense_slots: u64 = pool
        .demand
        .node_slots
        .iter()
        .map(|&slots| u64::from(slots))
        .sum();
    let families = [
        emission.delta.map(ShSparseRows::indirect),
        emission.direct_delta.map(ShSparseRows::direct),
        emission
            .animated_direct_delta
            .map(ShSparseRows::animated_direct),
    ]
    .into_iter()
    .flatten()
    .map(|rows| rows.family())
    .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(WindowedShPool {
        map: ShPoolMap {
            dense_slots: u32::try_from(dense_slots)?,
            slot_bytes,
            families,
        },
        whole_map,
    }))
}

/// The first stored lead's figures, the one the runtime sizes a pool from.
/// `None` when the level bounds nothing.
fn sized_bound(
    entries: &[ShMandatoryBoundEntry],
    resources: &[ClusterResourceRecord],
) -> anyhow::Result<Option<ShPoolBound>> {
    entries
        .first()
        .map(|entry| {
            ShPoolBound::from_entry(entry, resources).ok_or_else(|| {
                anyhow::anyhow!("SeamWindows: a bound names a family outside id 49's table")
            })
        })
        .transpose()
}
