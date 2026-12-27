//! The worst mandatory lightmap and mask pool demand of any camera cell, for
//! id 58 and the Build Summary, and of each seam window's, for id 63.
//! See: context/lib/build_pipeline.md §PRL section IDs (Lightmap pool bound)

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Instant;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::cluster_directory::ClusterDirectorySection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::lightmap_pool::{PackScratch, PoolDemand};
use postretro_level_format::lightmap_pool_bound::LightmapPoolBoundSection;
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;

use rayon::prelude::*;

use crate::cell_residency_bake::camera_cells;
use crate::governor::Governor;
use crate::seam_windows::SeamWindowCells;

mod cell_input;
mod demand;
mod report;
#[cfg(test)]
mod tests;

use cell_input::BoundCellInput;
use demand::{LayerPrices, layers_of};
pub(crate) use demand::{PoolLayers, all_resident_layers, pool_demand};
pub(crate) use report::LightmapPoolReport;

/// The bound's destinations: id 58, the Build Summary and id 63.
pub(super) struct LightmapPoolBound {
    /// `None` unless id 22 has blocks and id 51 is emitted.
    pub(super) section: Option<LightmapPoolBoundSection>,
    pub(super) report: LightmapPoolReport,
    /// Per seam window, in their order; zeros when `section` is `None`.
    pub(super) windows: Vec<PoolLayers>,
}

pub(super) struct LightmapPoolBoundInputs<'a> {
    pub(super) lightmap: &'a LightmapSection,
    pub(super) shadowmask: Option<&'a ShadowmaskAtlasSection>,
    pub(super) cells: &'a CellsSection,
    pub(super) directory: &'a ClusterDirectorySection,
    /// `None` when no id 51 was emitted: the level cannot stream.
    pub(super) residency: Option<&'a CellResidencySetSection>,
    pub(super) windows: &'a [SeamWindowCells],
    /// Bounds the parallel set packing to `-j`.
    pub(super) governor: &'a Governor,
}

/// Compute, price and report a level's bound. Runs on every build, cache hits
/// included, because pack is uncached.
pub(super) fn resolve_lightmap_pool_bound(
    inputs: LightmapPoolBoundInputs<'_>,
) -> anyhow::Result<LightmapPoolBound> {
    let LightmapPoolBoundInputs {
        lightmap,
        shadowmask,
        cells,
        directory,
        residency,
        windows,
        governor,
    } = inputs;
    let unstreamed = vec![PoolLayers::default(); windows.len()];
    if lightmap.blocks.is_empty() {
        return Ok(LightmapPoolBound {
            section: None,
            report: LightmapPoolReport::default(),
            windows: unstreamed,
        });
    }
    let started = Instant::now();
    let demand = pool_demand(lightmap, shadowmask)?;
    let prices = LayerPrices::of(lightmap)?;
    let all_resident = all_resident_layers(&demand)?;
    let bound = match residency {
        Some(residency) => {
            let input = BoundCellInput::new(residency, directory)?;
            let camera_cells = camera_cells(cells);
            let cell_blocks = CellBlocks::new(lightmap, cells.cells.len())?;
            let layers = cell_layers(
                &camera_cells,
                |cell, set| input.cells_of(cell, set),
                &cell_blocks,
                &demand,
                governor,
            )?;
            let worst = WorstDemand::of(&camera_cells, &layers, prices);
            let windows = window_layers(
                windows,
                &camera_cells,
                &layers,
                &input,
                &cell_blocks,
                &demand,
            )?;
            Some((input.lead(), worst, windows))
        }
        None => None,
    };
    let elapsed = started.elapsed();
    let section = bound
        .as_ref()
        .map(|(_, worst, _)| LightmapPoolBoundSection {
            worst_lightmap_layers: worst.layers.lightmap,
            worst_mask_layers: worst.layers.mask,
        });
    let (report, windows) = match bound {
        Some((lead, worst, windows)) => (
            LightmapPoolReport::streamed(lead, &worst, all_resident, prices, cells, elapsed),
            windows,
        ),
        None => (
            LightmapPoolReport::all_resident(all_resident, prices, elapsed),
            unstreamed,
        ),
    };
    report.log();
    Ok(LightmapPoolBound {
        section,
        report,
        windows,
    })
}

/// Each cell's blocks, a contiguous run of ids: the runtime's block map refuses
/// any other layout, so this does too rather than bound a level it cannot load.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CellBlocks(Vec<Range<u32>>);

impl CellBlocks {
    fn new(lightmap: &LightmapSection, cell_count: usize) -> anyhow::Result<Self> {
        let mut runs = vec![0..0; cell_count];
        for (block, record) in lightmap.blocks.iter().enumerate() {
            let block = block as u32;
            let run = runs.get_mut(record.cell_id as usize).ok_or_else(|| {
                anyhow::anyhow!(
                    "Lightmap pool bound: block {block} names cell {} past the \
                     {cell_count} cells",
                    record.cell_id
                )
            })?;
            if run.start == run.end {
                *run = block..block + 1;
            } else {
                anyhow::ensure!(
                    run.end == block,
                    "Lightmap pool bound: cell {}'s blocks are not contiguous",
                    record.cell_id
                );
                run.end += 1;
            }
        }
        Ok(Self(runs))
    }

    /// `set`'s blocks into `blocks`, ascending and each once.
    fn collect(&self, set: &[u32], blocks: &mut Vec<u32>) -> anyhow::Result<()> {
        blocks.clear();
        for &cell in set {
            let run = self.0.get(cell as usize).ok_or_else(|| {
                anyhow::anyhow!("Lightmap pool bound: a set names cell {cell} past the level")
            })?;
            blocks.extend(run.clone());
        }
        blocks.sort_unstable();
        blocks.dedup();
        Ok(())
    }
}

/// Each pool's worst layers, and the cell the author should look at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WorstDemand {
    /// Each pool's own maximum, across different cells if need be: each pool
    /// is a separate allocation and must hold whichever cell is worst for it.
    layers: PoolLayers,
    /// `None` when the level has no camera cell.
    peak: Option<PeakCell>,
}

/// The cell with the most bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PeakCell {
    cell: u32,
    /// That cell's own layers across both pools, exactly: a pool's margin,
    /// cap and spare are not the cell's, and the cap would tie unequal cells.
    bytes: u64,
}

impl WorstDemand {
    /// The worst of `layers`, one per camera cell, taken in cell order.
    fn of(camera_cells: &[u32], layers: &[PoolLayers], prices: LayerPrices) -> Self {
        let mut worst = Self::default();
        for (&cell, &layers) in camera_cells.iter().zip(layers) {
            worst.offer(cell, layers, prices);
        }
        worst
    }

    fn offer(&mut self, cell: u32, layers: PoolLayers, prices: LayerPrices) {
        self.layers = higher(self.layers, layers);
        let bytes = prices.all_resident_bytes(layers);
        let beats = |peak: PeakCell| (bytes, Reverse(cell)) > (peak.bytes, Reverse(peak.cell));
        if bytes > 0 && self.peak.is_none_or(beats) {
            self.peak = Some(PeakCell { cell, bytes });
        }
    }
}

/// Every camera cell's packed layers, in `camera_cells` order. `cell_set` is
/// the bound's one cell input. Neighbouring cells often hold the same set, so
/// each distinct block set packs once. Distinct sets pack in parallel on
/// `governor`, each alone, so the answer never depends on the worker count.
fn cell_layers(
    camera_cells: &[u32],
    mut cell_set: impl FnMut(u32, &mut Vec<u32>),
    cell_blocks: &CellBlocks,
    demand: &PoolDemand,
    governor: &Governor,
) -> anyhow::Result<Vec<PoolLayers>> {
    let mut distinct: HashMap<Box<[u32]>, usize> = HashMap::new();
    let mut sets: Vec<Box<[u32]>> = Vec::new();
    let mut set_of_cell = Vec::with_capacity(camera_cells.len());
    let mut set = Vec::new();
    let mut blocks = Vec::with_capacity(demand.block_count());
    for &cell in camera_cells {
        set.clear();
        cell_set(cell, &mut set);
        cell_blocks.collect(&set, &mut blocks)?;
        let index = match distinct.get(blocks.as_slice()) {
            Some(&index) => index,
            None => {
                let key: Box<[u32]> = blocks.as_slice().into();
                distinct.insert(key.clone(), sets.len());
                sets.push(key);
                sets.len() - 1
            }
        };
        set_of_cell.push(index);
    }
    let packed: Vec<anyhow::Result<PoolLayers>> = sets
        .par_iter()
        .map_init(PackScratch::default, |scratch, blocks| {
            let _permit = governor.enter();
            layers_of(demand, blocks, scratch)
        })
        .collect();
    set_of_cell
        .iter()
        .map(|&index| {
            packed[index]
                .as_ref()
                .copied()
                .map_err(|error| anyhow::anyhow!("{error:#}"))
        })
        .collect()
}

/// Each window's layers: its worst camera cell's, raised to its seam's own
/// cells' sets held at once, which a seam spanning cells can need and no one
/// cell's set shows. That union packs afresh, because a larger set can pack
/// into fewer layers than a set within it.
fn window_layers(
    windows: &[SeamWindowCells],
    camera_cells: &[u32],
    cell_layers: &[PoolLayers],
    input: &BoundCellInput<'_>,
    cell_blocks: &CellBlocks,
    demand: &PoolDemand,
) -> anyhow::Result<Vec<PoolLayers>> {
    let mut scratch = PackScratch::default();
    let mut set = Vec::new();
    let mut blocks = Vec::new();
    windows
        .iter()
        .map(|window| -> anyhow::Result<PoolLayers> {
            let mut bound = PoolLayers::default();
            for cell in &window.window {
                let at = camera_cells.binary_search(cell).map_err(|_| {
                    anyhow::anyhow!(
                        "Lightmap pool bound: seam {}'s window names cell {cell}, which no \
                         camera stands in",
                        window.seam_index
                    )
                })?;
                bound = higher(bound, cell_layers[at]);
            }
            set.clear();
            for &cell in &window.seam {
                input.cells_of(cell, &mut set);
            }
            cell_blocks.collect(&set, &mut blocks)?;
            Ok(higher(bound, layers_of(demand, &blocks, &mut scratch)?))
        })
        .collect()
}

/// Each pool's higher figure.
fn higher(a: PoolLayers, b: PoolLayers) -> PoolLayers {
    PoolLayers {
        lightmap: a.lightmap.max(b.lightmap),
        mask: a.mask.max(b.mask),
    }
}
