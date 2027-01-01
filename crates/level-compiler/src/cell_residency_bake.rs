//! CellResidencySet (id 51) bake: each camera cell's lightmap residency set.
//!
//! Samples the runtime portal walk from a lattice of eye points in every
//! camera cell, over the visibility world the runtime loader builds from the
//! same Cells, Portals and CellLocator sections; dilates each sampled set by
//! one portal hop; and records, per camera cell, every cell within portal-path
//! lead `MAX_LEAD_METERS` plus each such cell's dilated set, tagged with
//! the smallest lead that makes it mandatory. Pins are not baked (id 49 carries
//! them). A level whose portals the loader would reject has no meaningful set:
//! no section is emitted and the runtime runs lightmaps all-resident.
//!
//! The section is cached whole; on a miss, each camera cell's sampled set is
//! cached on its own, keyed on the cells its walks read (`walk_memo`), and
//! the dilation and lead map rerun over every cell.
//! See: context/lib/build_pipeline.md §PRL section IDs, §Build Cache

pub(crate) mod lead_map;
pub(crate) mod portal_distance;
pub(crate) mod pvs_sampling;
pub mod teleport_routes;
pub(crate) mod walk_memo;

#[cfg(test)]
pub(crate) mod test_fixtures;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod walk_memo_tests;

use postretro_level_format::cell_locator::CellLocatorSection;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::portal_graph::portal_graph_from_sections;
use postretro_level_format::portals::PortalsSection;
use postretro_level_loader::LevelWorld;

use crate::bake_control::BakeControl;
use crate::cache::{CacheKey, StageCache};
use crate::digest::{Digested, fold};
use lead_map::{
    LeadSources, MAX_LEAD_METERS, build_lead_map, dilate_one_hop, meters_fixed, portal_neighbours,
};
use portal_distance::{Neighbors, recompute_pairs};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::teleporters::TeleportersSection;
use pvs_sampling::{SamplingStats, sample_dense_memoized};
use teleport_routes::{TeleportResidencyInput, arrival_origins, build_routes};
use walk_memo::{CELL_RESIDENCY_WALK_STAGE_ID, CellIdentities, WalkMemo};

pub const CELL_RESIDENCY_SET_STAGE_ID: &str = "cell_residency_set";
/// Bump when sampling, dilation, the lead metric, the maximum lead, the
/// section encoding, or the key's inputs change.
///
/// v2: the key hashes the Cells fields the walk reads instead of the encoded
/// section, so per-cell face ranges no longer participate.
/// v3: canonical teleporter section data and zero-length arrival routes.
/// v4: entries hold the v2 section stored raw (the codec applies at pack, so
/// no entry holds coded bytes and the key needs no codec identity).
/// v5: the entry lists the key of every camera cell's walk entry
/// (`walk_memo`) ahead of the section, so a hit marks them used.
/// v6: the key folds the Portals, CellLocator and Teleporters sections'
/// digests instead of their bytes.
/// v7: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub const CELL_RESIDENCY_SET_STAGE_VERSION: u32 = 7;

/// Camera cells: every cell the camera can stand in (not solid, not
/// exterior), charted or not. Ascending.
pub(crate) fn camera_cells(cells: &CellsSection) -> Vec<u32> {
    cells
        .cells
        .iter()
        .enumerate()
        .filter(|(_, record)| !record.is_solid() && !record.is_exterior())
        .map(|(cell, _)| cell as u32)
        .collect()
}

/// How a build's camera cells were sampled: per camera cell, served by its
/// walk entry or walked. A whole-section hit samples none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CameraWalkCounts {
    pub cameras: usize,
    /// Camera cells whose walk entry served.
    pub served: usize,
    /// Camera cells walked this build.
    pub walked: usize,
    /// The cells each camera cell's walks read, summed over camera cells.
    pub dependency_cells: usize,
}

/// The residency set and how the build reached it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellResidencyOutcome {
    /// `None` when the level has no usable portals.
    pub section: Option<CellResidencySetSection>,
    /// Whether the whole-section memo served.
    pub section_hit: bool,
    /// Per camera cell, on a whole-section miss.
    pub walks: CameraWalkCounts,
}

/// Bake or load the residency set; `None` when the level has no usable
/// portals. The world is always built first, so a cache hit never outlives a
/// loader that would now reject the portals.
pub fn cell_residency_set_bake_cached(
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
    teleporters: Option<TeleportResidencyInput<'_>>,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<Option<CellResidencySetSection>> {
    cell_residency_set_bake_outcome(cells, portals, locator, teleporters, cache, control)
        .map(|outcome| outcome.section)
}

/// [`cell_residency_set_bake_cached`] with its per-camera-cell counts.
pub fn cell_residency_set_bake_outcome(
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
    teleporters: Option<TeleportResidencyInput<'_>>,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<CellResidencyOutcome> {
    let Some(world) = residency_world(cells, portals, locator)? else {
        control.publish_total(0);
        return Ok(CellResidencyOutcome::default());
    };
    let cameras = camera_cells(cells);
    control.publish_total(cameras.len());

    let empty_teleporters = TeleportersSection::default();
    let section = teleporters
        .map(|input| input.section)
        .unwrap_or(&empty_teleporters);
    // This stage is the sections' only key reader: each is digested here,
    // once, and only by a keyed build.
    let key = cache
        .map(|_| {
            cell_residency_set_cache_key(
                cells,
                &Digested::new(portals),
                &Digested::new(locator),
                &Digested::new(section),
                teleporters.map(|input| input.hulls),
            )
        })
        .transpose()?;
    if let (Some(cache), Some(key)) = (cache, key.as_ref()) {
        match cache.get(key) {
            Some(data) => match parse_section_entry(&data, cells.cells.len()) {
                Ok((section, walk_keys)) => {
                    log::info!("[cache] cell_residency_set hit");
                    // The hit stands in for every walk entry it was
                    // assembled from: they stay live for the next edit.
                    for input in &walk_keys {
                        cache.mark_used(&walk_memo::walk_cache_key(input));
                    }
                    control.governor().checkpoint();
                    control.advance_cached(cameras.len());
                    return Ok(CellResidencyOutcome {
                        section: Some(section),
                        section_hit: true,
                        walks: CameraWalkCounts {
                            cameras: cameras.len(),
                            ..CameraWalkCounts::default()
                        },
                    });
                }
                Err(error) => {
                    log::warn!("[cache] corrupt cell_residency_set entry, re-baking: {error}");
                    log::info!("[cache] cell_residency_set miss");
                }
            },
            None => log::info!("[cache] cell_residency_set miss"),
        }
    }

    let routes = teleporters
        .map(|input| build_routes(input, cells, &world))
        .transpose()?
        .unwrap_or_default();
    let memo = cache.and_then(|cache| {
        let identities = CellIdentities::new(cells, portals);
        if identities.is_none() {
            log::warn!(
                "[cache] {CELL_RESIDENCY_WALK_STAGE_ID}: two cells share a label; walking every camera cell"
            );
        }
        identities.map(|identities| WalkMemo::new(cache, identities))
    });
    let (section, walks, walk_keys) = bake(
        &world,
        cells,
        portals,
        &cameras,
        &routes,
        memo.as_ref(),
        control,
    );
    if memo.is_some() {
        log::info!(
            "[cache] {CELL_RESIDENCY_WALK_STAGE_ID} {} of {} camera cell(s) served, {} walked; \
             a camera cell's walks read {:.1} of {} cells on average",
            walks.served,
            walks.cameras,
            walks.walked,
            walks.dependency_cells as f64 / walks.cameras.max(1) as f64,
            cells.cells.len(),
        );
    }
    if let (Some(cache), Some(key)) = (cache, key.as_ref()) {
        cache.put(key, &section_entry_bytes(&section, &walk_keys));
    }
    Ok(CellResidencyOutcome {
        section: Some(section),
        section_hit: false,
        walks,
    })
}

/// The runtime visibility world, or `None` when the loader would run the
/// level without portals.
fn residency_world(
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
) -> anyhow::Result<Option<LevelWorld>> {
    if portals.portals.is_empty() {
        log::info!(
            "[Compiler] CellResidencySet: level has no portals; omitting id 51, lightmaps run all-resident"
        );
        return Ok(None);
    }
    let world = LevelWorld::visibility_only_from_sections(cells, portals, locator).map_err(
        |error| anyhow::anyhow!("CellResidencySet: the runtime loader would reject this level's cells, portals or locator: {error}"),
    )?;
    if !world.has_portals {
        log::warn!(
            "[Compiler] CellResidencySet: the runtime loader rejects this level's portals; omitting id 51, lightmaps run all-resident"
        );
        return Ok(None);
    }
    Ok(Some(world))
}

/// The bake over a world that has portals: each camera cell's sampled set
/// served by `memo` or walked, then the lead map over every cell, whole.
fn bake(
    world: &LevelWorld,
    cells: &CellsSection,
    portals: &PortalsSection,
    cameras: &[u32],
    routes: &[teleport_routes::TeleportResidencyRoute],
    memo: Option<&WalkMemo<'_>>,
    control: &BakeControl,
) -> (CellResidencySetSection, CameraWalkCounts, Vec<[u8; 32]>) {
    let started = std::time::Instant::now();
    let cell_count = cells.cells.len();
    let max_lead = meters_fixed(MAX_LEAD_METERS);
    let graph = portal_graph_from_sections(cells, portals);
    let neighbors = Neighbors::from_pairs(cell_count, &recompute_pairs(&graph, max_lead));
    let sampling_started = std::time::Instant::now();
    let pvs = sample_dense_memoized(world, (cells, portals), cameras, memo, control);
    let sampling_elapsed = sampling_started.elapsed();
    log_sampling(&pvs.stats);
    let walks = CameraWalkCounts {
        cameras: cameras.len(),
        served: pvs.served,
        walked: cameras.len() - pvs.served,
        dependency_cells: pvs.dependency_cells,
    };
    let visible = dilate_one_hop(&pvs.dense, &portal_neighbours(&graph));
    let arrival_origins = arrival_origins(routes, &neighbors, cameras, cell_count, max_lead);
    let map = build_lead_map(
        &LeadSources {
            neighbors: &neighbors,
            visible: &visible,
            arrival_origins: &arrival_origins,
            cell_count,
        },
        cameras,
        max_lead,
    );
    let section = map.into_section();
    log::info!(
        "[Compiler] CellResidencySet: {} camera cells, {} entries (max {} per camera), {} raw bytes, max lead {MAX_LEAD_METERS} m, {:.3} s ({:.3} s sampling)",
        cameras.len(),
        section.entries.len(),
        (0..cell_count)
            .map(|camera| section.entries_for(camera).len())
            .max()
            .unwrap_or(0),
        section.raw_len(),
        started.elapsed().as_secs_f64(),
        sampling_elapsed.as_secs_f64(),
    );
    (section, walks, pvs.entry_keys)
}

/// The whole-section entry: the walk entry key inputs the section was
/// assembled from (a count, then 32 bytes each), then the section stored
/// raw.
fn section_entry_bytes(section: &CellResidencySetSection, walk_keys: &[[u8; 32]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + walk_keys.len() * 32);
    out.extend_from_slice(&(walk_keys.len() as u32).to_le_bytes());
    for input in walk_keys {
        out.extend_from_slice(input);
    }
    out.extend_from_slice(&section.to_bytes(BlockCodec::Raw));
    out
}

/// [`section_entry_bytes`] read back for a level of `cell_count` cells.
fn parse_section_entry(
    bytes: &[u8],
    cell_count: usize,
) -> Result<(CellResidencySetSection, Vec<[u8; 32]>), String> {
    let count = bytes
        .get(..4)
        .map(|word| u32::from_le_bytes(word.try_into().unwrap()) as usize)
        .ok_or("truncated walk key count")?;
    let keys_end = count
        .checked_mul(32)
        .and_then(|len| len.checked_add(4))
        .filter(|&end| end <= bytes.len())
        .ok_or("truncated walk keys")?;
    let walk_keys = bytes[4..keys_end].as_chunks::<32>().0.to_vec();
    let section = CellResidencySetSection::from_bytes(&bytes[keys_end..], cell_count)
        .map_err(|error| error.to_string())?;
    Ok((section, walk_keys))
}

fn log_sampling(stats: &SamplingStats) {
    log::info!(
        "[Compiler] CellResidencySet sampling: {} eye candidates ({} in cell, {} inset, {} rejected; missed into solid {}, exterior {}, other cell {}), {} camera cells without an eye point, {} walks ({} step-limited, {} frustum fallback)",
        stats.candidates,
        stats.in_cell,
        stats.inset,
        stats.rejected,
        stats.missed_into_solid,
        stats.missed_into_exterior,
        stats.missed_into_other_cell,
        stats.cells_without_eye,
        stats.walks,
        stats.step_limit_walks,
        stats.frustum_all_walks,
    );
}

/// Whole-section key over every input the bake reads: the Cells fields the
/// walk reads, the Portals, CellLocator and Teleporters sections by digest,
/// the maximum lead, and the runtime portal walk's epoch (the sampled sets
/// are that walk's output). Lights, charts and hints never participate, so a
/// lighting-only edit hits.
pub(crate) fn cell_residency_set_cache_key(
    cells: &CellsSection,
    portals: &Digested<'_, PortalsSection>,
    locator: &Digested<'_, CellLocatorSection>,
    teleporters: &Digested<'_, TeleportersSection>,
    hulls: Option<&[crate::partition::CellHull]>,
) -> anyhow::Result<CacheKey> {
    let mut hasher = blake3::Hasher::new();
    let cells = walk_cell_bytes(cells);
    hasher.update(&(cells.len() as u64).to_le_bytes());
    hasher.update(&cells);
    fold(&mut hasher, "portals", portals.digest()?);
    fold(&mut hasher, "cell locator", locator.digest()?);
    fold(&mut hasher, "teleporters", teleporters.digest()?);
    // Exact classification reads f64 cell hulls, which the encoded f32
    // locator and Cells bounds alone cannot distinguish near a contact.
    if !teleporters.teleporters.is_empty() {
        let hulls = hulls
            .ok_or_else(|| anyhow::anyhow!("nonempty teleporters require final cell hulls"))?;
        hasher.update(&(hulls.len() as u64).to_le_bytes());
        for hull in hulls {
            hasher.update(&(hull.pieces.len() as u64).to_le_bytes());
            for piece in &hull.pieces {
                for value in piece
                    .bounds
                    .min
                    .to_array()
                    .into_iter()
                    .chain(piece.bounds.max.to_array())
                {
                    hasher.update(&value.to_le_bytes());
                }
                hasher.update(&(piece.defining_planes.len() as u64).to_le_bytes());
                for &(normal, distance) in &piece.defining_planes {
                    for value in normal.to_array().into_iter().chain([distance]) {
                        hasher.update(&value.to_le_bytes());
                    }
                }
            }
        }
    }
    hasher.update(&meters_fixed(MAX_LEAD_METERS).to_le_bytes());
    hasher.update(&postretro_visibility::PORTAL_WALK_EPOCH.to_le_bytes());
    Ok(CacheKey::new(
        CELL_RESIDENCY_SET_STAGE_ID,
        CELL_RESIDENCY_SET_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    ))
}

/// [`cell_residency_set_cache_key`] over plain sections, each digested here.
#[cfg(test)]
pub(crate) fn cell_residency_set_cache_key_of(
    cells: &CellsSection,
    portals: &PortalsSection,
    locator: &CellLocatorSection,
    teleporters: &TeleportersSection,
    hulls: Option<&[crate::partition::CellHull]>,
) -> CacheKey {
    cell_residency_set_cache_key(
        cells,
        &Digested::new(portals),
        &Digested::new(locator),
        &Digested::new(teleporters),
        hulls,
    )
    .expect("the sections digest")
}

/// The Cells section without face ranges: per cell its bounds, flags and
/// portal-ref range (an empty range's start zeroed, as the encoder does),
/// then the portal refs. The walk reads drawability from the flags and face
/// counts only for stats, so atlas preparation re-ranging faces without
/// changing any cell's drawability leaves the key alone.
fn walk_cell_bytes(cells: &CellsSection) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(16 + cells.cells.len() * 36 + cells.portal_refs.len() * 4);
    bytes.extend_from_slice(&(cells.cells.len() as u64).to_le_bytes());
    for cell in &cells.cells {
        for v in cell.bounds_min.iter().chain(&cell.bounds_max) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&cell.flags.to_le_bytes());
        let portal_ref_start = if cell.portal_ref_count == 0 {
            0
        } else {
            cell.portal_ref_start
        };
        bytes.extend_from_slice(&portal_ref_start.to_le_bytes());
        bytes.extend_from_slice(&cell.portal_ref_count.to_le_bytes());
    }
    bytes.extend_from_slice(&(cells.portal_refs.len() as u64).to_le_bytes());
    for portal_ref in &cells.portal_refs {
        bytes.extend_from_slice(&portal_ref.to_le_bytes());
    }
    bytes
}
