//! The worst mandatory SH demand of any camera cell, for id 49's bound tail,
//! and of each seam window's, for id 63.
//! See: context/lib/build_pipeline.md §PRL section IDs (SH mandatory bound)

use std::time::Instant;

use postretro_level_format::SectionId;
use postretro_level_format::cell_residency_set::{CellResidencySetSection, DEFAULT_LEAD};
use postretro_level_format::cells::CellsSection;
use postretro_level_format::cluster_directory::{
    CLUSTER_HINT_FLAG_PINNED, ClusterDirectorySection, ClusterResourceDomain,
    ShMandatoryBoundEntry, ShMandatoryBoundFamily, WHOLE_MAP_WORST_CELL,
};
use postretro_level_format::mover_probe_channel::{MoverDirectRecord, MoverLightNamespace};
use postretro_level_format::sh_pool_cost::ShDenseSlotTextures;

use super::FinalizedShEmissionView;
use crate::cell_residency_bake::camera_cells;
use crate::seam_windows::SeamWindowCells;

mod report;
#[cfg(test)]
mod tests;

pub(crate) use report::ShMandatoryReport;

/// One list per cluster, flattened so a cell's walk reads each cluster's
/// members from one contiguous slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ClusterLists {
    offsets: Vec<usize>,
    items: Vec<u32>,
}

impl Default for ClusterLists {
    fn default() -> Self {
        Self {
            offsets: vec![0],
            items: Vec::new(),
        }
    }
}

impl ClusterLists {
    /// Append the next cluster's list.
    pub(super) fn push(&mut self, items: impl IntoIterator<Item = u32>) {
        self.items.extend(items);
        self.offsets.push(self.items.len());
    }

    pub(super) fn of(&self, cluster: u32) -> &[u32] {
        let cluster = cluster as usize;
        &self.items[self.offsets[cluster]..self.offsets[cluster + 1]]
    }

    fn cluster_count(&self) -> usize {
        self.offsets.len() - 1
    }
}

/// One sparse pool family: which rows each cluster names, and what a row
/// costs in that pool's two capacities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SparseFamilyDemand {
    /// This family's row in the id-49 resource table.
    pub(super) resource_index: u32,
    pub(super) cluster_rows: ClusterLists,
    /// `(entries, tile_f16)` of each row, indexed by row.
    pub(super) row_units: Vec<(u32, u32)>,
}

/// What each cluster stores, in the pools' own units: physical dense slots
/// and sparse units, never source bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ClusterStorageDemand {
    pub(super) cluster_nodes: ClusterLists,
    /// Stored tiles of each dense node, indexed by node.
    pub(super) node_slots: Vec<u32>,
    /// Ascending by `resource_index`.
    pub(super) families: Vec<SparseFamilyDemand>,
}

/// The bound's destinations: id 49's tail, the Build Summary and id 63.
pub(super) struct ShMandatoryBound {
    pub(super) entries: Vec<ShMandatoryBoundEntry>,
    pub(super) report: ShMandatoryReport,
    /// Per seam window, in their order.
    pub(super) windows: Vec<SeamWindowDemand>,
}

/// What one seam window asks of the SH pool.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SeamWindowDemand {
    pub(super) bound: Vec<ShMandatoryBoundEntry>,
    /// Ascending: what the runtime settles before a player enters the level
    /// here. The seam's own cells' sets at the lead a pool is sized from, and
    /// the pins.
    pub(super) settle_clusters: Vec<u32>,
}

pub(super) struct ShMandatoryBoundInputs<'a> {
    pub(super) directory: &'a ClusterDirectorySection,
    pub(super) cells: &'a CellsSection,
    pub(super) residency: Option<&'a CellResidencySetSection>,
    pub(super) emission: FinalizedShEmissionView<'a>,
    /// Id 57's, whether or not it streams: `emission` holds it only when it
    /// does.
    pub(super) mover_direct_records: &'a [MoverDirectRecord],
    /// `None` when no id 50 was written: no streamed pool exists to size.
    pub(super) demand: Option<&'a ClusterStorageDemand>,
    pub(super) windows: &'a [SeamWindowCells],
}

/// Compute, price and report a level's bound. Runs on every build, cache hits
/// included, because pack is uncached.
pub(super) fn resolve_sh_mandatory_bound(
    inputs: ShMandatoryBoundInputs<'_>,
) -> anyhow::Result<ShMandatoryBound> {
    let ShMandatoryBoundInputs {
        directory,
        cells,
        residency,
        emission,
        mover_direct_records,
        demand,
        windows,
    } = inputs;
    let Some(demand) = demand else {
        return Ok(ShMandatoryBound {
            entries: Vec::new(),
            report: ShMandatoryReport::default(),
            windows: vec![SeamWindowDemand::default(); windows.len()],
        });
    };
    let started = Instant::now();
    let entries = sh_mandatory_bound(directory, cells, residency, demand)?;
    let elapsed = started.elapsed();
    let windows = seam_window_demand(directory, cells, residency, demand, windows)?;
    let textures = dense_slot_textures(emission, mover_direct_records);
    let report = ShMandatoryReport::price(&entries, textures, cells, elapsed)?;
    report.log();
    Ok(ShMandatoryBound {
        entries,
        report,
        windows,
    })
}

/// The textures one dense slot of this level's streamed pool costs.
pub(super) fn dense_slot_textures(
    emission: FinalizedShEmissionView<'_>,
    mover_direct_records: &[MoverDirectRecord],
) -> ShDenseSlotTextures {
    let animated_direct_compose = emission.animated_direct_delta.is_some();
    ShDenseSlotTextures {
        indirect_format: emission.octahedral.irradiance_format,
        direct_format: emission.direct.map(|direct| direct.irradiance_format),
        direct_compose: emission.direct_delta.is_some()
            || animated_direct_compose
            || (emission.direct.is_some() && movers_gate_static_direct(mover_direct_records)),
        animated_direct_compose,
    }
}

/// Whether a mover gates a direct term that no delta layer carries. The runtime
/// then composes direct SH with neither id 41 nor id 45. An animated light's
/// term is always id 45's, so its records say nothing here.
fn movers_gate_static_direct(records: &[MoverDirectRecord]) -> bool {
    records.iter().any(|record| {
        record.carries_own_tile && record.namespace != MoverLightNamespace::AnimatedBaked
    })
}

/// Worst mandatory demand over every camera cell, with pins, each stored node
/// and row counted once however many clusters share it.
///
/// A level with no id 34 has nothing to bound. A level whose camera cells have
/// no usable mandatory sets stores the whole map at lead 0.
pub(super) fn sh_mandatory_bound(
    directory: &ClusterDirectorySection,
    cells: &CellsSection,
    residency: Option<&CellResidencySetSection>,
    demand: &ClusterStorageDemand,
) -> anyhow::Result<Vec<ShMandatoryBoundEntry>> {
    match BoundSource::of(directory, cells, residency, demand)? {
        BoundSource::NoProbes => Ok(Vec::new()),
        BoundSource::WholeMap => Ok(vec![whole_map_bound(demand)?]),
        BoundSource::CellSets(mut fits) => fits
            .worst_of(&camera_cells(cells))?
            .into_iter()
            .map(|worst| worst.into_entry(demand))
            .collect(),
    }
}

/// Each window's demand. Its bound, at the level bound's leads, is the worst
/// over the window's cells alone, raised to its seam's own cells' sets held at once.
/// A seam that spans cells can need that union, and no one cell's set shows it.
pub(super) fn seam_window_demand(
    directory: &ClusterDirectorySection,
    cells: &CellsSection,
    residency: Option<&CellResidencySetSection>,
    demand: &ClusterStorageDemand,
    windows: &[SeamWindowCells],
) -> anyhow::Result<Vec<SeamWindowDemand>> {
    if windows.is_empty() {
        return Ok(Vec::new());
    }
    match BoundSource::of(directory, cells, residency, demand)? {
        BoundSource::NoProbes => Ok(vec![SeamWindowDemand::default(); windows.len()]),
        BoundSource::WholeMap => {
            let whole_map = SeamWindowDemand {
                bound: vec![whole_map_bound(demand)?],
                settle_clusters: (0..u32::try_from(directory.clusters.len())?).collect(),
            };
            Ok(vec![whole_map; windows.len()])
        }
        BoundSource::CellSets(mut fits) => windows
            .iter()
            .map(|window| -> anyhow::Result<SeamWindowDemand> {
                let mut worst = fits.worst_of(&window.window)?;
                let mut settle_clusters = Vec::new();
                fits.at_each_lead(&window.seam, |lead, walk| {
                    if lead == 0 {
                        settle_clusters = walk.clusters();
                    }
                    worst[lead].raise(&walk.totals);
                })?;
                let bound = worst
                    .into_iter()
                    .map(|worst| worst.into_entry(demand))
                    .collect::<anyhow::Result<_>>()?;
                Ok(SeamWindowDemand {
                    bound,
                    settle_clusters,
                })
            })
            .collect(),
    }
}

/// What a level offers to bound.
enum BoundSource<'a> {
    /// No id 34.
    NoProbes,
    /// No usable mandatory sets: every probe stays loaded.
    WholeMap,
    CellSets(Box<CellFits<'a>>),
}

impl<'a> BoundSource<'a> {
    fn of(
        directory: &ClusterDirectorySection,
        cells: &CellsSection,
        residency: Option<&'a CellResidencySetSection>,
        demand: &'a ClusterStorageDemand,
    ) -> anyhow::Result<Self> {
        if directory.clusters.is_empty() || !names_dense_probes(directory) {
            return Ok(Self::NoProbes);
        }
        anyhow::ensure!(
            demand.cluster_nodes.cluster_count() == directory.clusters.len(),
            "SH mandatory bound covers {} clusters, id 49 has {}",
            demand.cluster_nodes.cluster_count(),
            directory.clusters.len(),
        );
        let usable = residency.filter(|residency| {
            residency.camera_cell_count() == cells.cells.len() && !camera_cells(cells).is_empty()
        });
        match usable {
            Some(residency) => Ok(Self::CellSets(Box::new(CellFits::new(
                directory, residency, demand,
            )?))),
            None => Ok(Self::WholeMap),
        }
    }
}

/// The demand of camera cells' mandatory sets, pins included, at every stored
/// lead.
struct CellFits<'a> {
    residency: &'a CellResidencySetSection,
    cell_to_cluster: Vec<u32>,
    leads: Vec<u32>,
    walk: UnionWalk<'a>,
    pinned: UnionTotals,
    /// How far into each walked cell's entries the walk is.
    cursors: Vec<usize>,
}

impl<'a> CellFits<'a> {
    fn new(
        directory: &ClusterDirectorySection,
        residency: &'a CellResidencySetSection,
        demand: &'a ClusterStorageDemand,
    ) -> anyhow::Result<Self> {
        let mut walk = UnionWalk::new(demand);
        // Every camera cell shares the pins, so they are walked once and stamped
        // past any cell's stamp: no per-cell work, and no cell counts them twice.
        walk.stamp = PINNED_STAMP;
        for cluster in pinned_clusters(directory) {
            anyhow::ensure!(
                (cluster as usize) < directory.clusters.len(),
                "SH mandatory bound: pin names cluster {cluster} outside id 49"
            );
            walk.add_cluster(cluster);
        }
        let pinned = walk.totals.clone();
        walk.stamp = 0;
        Ok(Self {
            residency,
            cell_to_cluster: cell_to_cluster(directory)?,
            leads: stored_leads(residency.max_lead),
            walk,
            pinned,
            cursors: Vec::new(),
        })
    }

    /// The worst single cell of `cells` at each stored lead.
    fn worst_of(&mut self, cells: &[u32]) -> anyhow::Result<Vec<WorstCell>> {
        let demand = self.walk.demand;
        let mut worst: Vec<WorstCell> = self
            .leads
            .iter()
            .map(|&lead| WorstCell::new(lead, demand))
            .collect();
        for &cell in cells {
            self.at_each_lead(&[cell], |lead, walk| worst[lead].offer(cell, &walk.totals))?;
        }
        Ok(worst)
    }

    /// Visit the walk over `cells`' sets held at once, by stored lead index.
    fn at_each_lead(
        &mut self,
        cells: &[u32],
        mut visit: impl FnMut(usize, &UnionWalk<'_>),
    ) -> anyhow::Result<()> {
        self.walk.restart(&self.pinned);
        self.cursors.clear();
        self.cursors.resize(cells.len(), 0);
        // Entries ascend by lead, so one walk serves every stored lead: each
        // lead's union is the running union once every cell has passed it.
        for (index, &lead) in self.leads.iter().enumerate() {
            for (&cell, cursor) in cells.iter().zip(&mut self.cursors) {
                let entries = &self.residency.entries_for(cell as usize)[*cursor..];
                for entry in entries.iter().take_while(|entry| entry.lead <= lead) {
                    let cluster = *self
                        .cell_to_cluster
                        .get(entry.cell_id as usize)
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "SH mandatory bound: id 51 names cell {} outside id 49",
                                entry.cell_id
                            )
                        })?;
                    self.walk.add_cluster(cluster);
                    *cursor += 1;
                }
            }
            visit(index, &self.walk);
        }
        Ok(())
    }
}

/// The two stored leads: default and baked maximum, or one when the maximum
/// does not exceed the default.
fn stored_leads(max_lead: u32) -> Vec<u32> {
    if max_lead > DEFAULT_LEAD {
        vec![DEFAULT_LEAD, max_lead]
    } else {
        vec![max_lead]
    }
}

/// The unique union of every cluster, which no sum of per-cluster figures can
/// give: clusters share nodes and rows.
fn whole_map_bound(demand: &ClusterStorageDemand) -> anyhow::Result<ShMandatoryBoundEntry> {
    let mut walk = UnionWalk::new(demand);
    walk.restart(&UnionTotals::new(demand));
    for cluster in 0..u32::try_from(demand.cluster_nodes.cluster_count())? {
        walk.add_cluster(cluster);
    }
    let mut worst = WorstCell::new(0, demand);
    worst.offer(WHOLE_MAP_WORST_CELL, &walk.totals);
    worst.into_entry(demand)
}

fn names_dense_probes(directory: &ClusterDirectorySection) -> bool {
    directory.resources.iter().any(|resource| {
        resource.section_id == SectionId::OctahedralShVolume as u32
            && resource.domain == ClusterResourceDomain::DenseProbe
    })
}

pub(super) fn pinned_clusters(
    directory: &ClusterDirectorySection,
) -> impl Iterator<Item = u32> + '_ {
    directory
        .cluster_hints
        .iter()
        .filter(|hint| hint.flags & CLUSTER_HINT_FLAG_PINNED != 0)
        .map(|hint| hint.cluster_id)
}

fn cell_to_cluster(directory: &ClusterDirectorySection) -> anyhow::Result<Vec<u32>> {
    let mut map = vec![u32::MAX; directory.runtime_cell_count as usize];
    for (cluster_id, cluster) in directory.clusters.iter().enumerate() {
        let start = cluster.member_start as usize;
        let members = directory
            .members
            .get(start..start + cluster.member_count as usize)
            .ok_or_else(|| {
                anyhow::anyhow!("SH mandatory bound: cluster {cluster_id} members exceed id 49")
            })?;
        for &cell in members {
            *map.get_mut(cell as usize).ok_or_else(|| {
                anyhow::anyhow!("SH mandatory bound: cluster {cluster_id} names cell {cell}")
            })? = u32::try_from(cluster_id)?;
        }
    }
    anyhow::ensure!(
        !map.contains(&u32::MAX),
        "SH mandatory bound: id 49 leaves a cell in no cluster"
    );
    Ok(map)
}

/// A camera cell's running demand: dense slots, then each family's
/// `(entries, tile_f16)` in [`ClusterStorageDemand::families`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UnionTotals {
    dense_slots: u64,
    families: Vec<(u64, u64)>,
}

impl UnionTotals {
    fn new(demand: &ClusterStorageDemand) -> Self {
        Self {
            dense_slots: 0,
            families: vec![(0, 0); demand.families.len()],
        }
    }
}

/// Above every per-cell stamp, so stamped-as-pinned reads as already counted.
const PINNED_STAMP: u32 = u32::MAX;

/// A unique union built with stamp arrays: membership is one compare per
/// node or row, and starting the next cell clears nothing.
struct UnionWalk<'a> {
    demand: &'a ClusterStorageDemand,
    stamp: u32,
    cluster_stamps: Vec<u32>,
    node_stamps: Vec<u32>,
    row_stamps: Vec<Vec<u32>>,
    totals: UnionTotals,
}

impl<'a> UnionWalk<'a> {
    fn new(demand: &'a ClusterStorageDemand) -> Self {
        Self {
            demand,
            stamp: 0,
            cluster_stamps: vec![0; demand.cluster_nodes.cluster_count()],
            node_stamps: vec![0; demand.node_slots.len()],
            row_stamps: demand
                .families
                .iter()
                .map(|family| vec![0; family.row_units.len()])
                .collect(),
            totals: UnionTotals::new(demand),
        }
    }

    fn restart(&mut self, base: &UnionTotals) {
        self.stamp += 1;
        self.totals.clone_from(base);
    }

    /// Every cluster of the running union, pins included, ascending.
    fn clusters(&self) -> Vec<u32> {
        (0..)
            .zip(&self.cluster_stamps)
            .filter(|&(_, &seen)| seen >= self.stamp)
            .map(|(cluster, _)| cluster)
            .collect()
    }

    fn add_cluster(&mut self, cluster: u32) {
        let stamp = self.stamp;
        let seen = &mut self.cluster_stamps[cluster as usize];
        if *seen >= stamp {
            return;
        }
        *seen = stamp;
        for &node in self.demand.cluster_nodes.of(cluster) {
            let seen = &mut self.node_stamps[node as usize];
            if *seen < stamp {
                *seen = stamp;
                self.totals.dense_slots += u64::from(self.demand.node_slots[node as usize]);
            }
        }
        for (index, family) in self.demand.families.iter().enumerate() {
            let stamps = &mut self.row_stamps[index];
            let totals = &mut self.totals.families[index];
            for &row in family.cluster_rows.of(cluster) {
                let seen = &mut stamps[row as usize];
                if *seen < stamp {
                    *seen = stamp;
                    let (entries, tile_f16) = family.row_units[row as usize];
                    totals.0 += u64::from(entries);
                    totals.1 += u64::from(tile_f16);
                }
            }
        }
    }
}

/// The worst demand seen at one lead.
///
/// Each figure keeps its own maximum, across different cells if need be. The
/// dense pool and every sparse pool are separate allocations, each sized from
/// its own figure, so each must hold whichever cell is worst for it. Taking
/// one cell's vector instead would undersize a family whenever its worst cell
/// is not the dense worst. Independent maxima can overstate the total for any
/// single cell, but they can never understate a pool.
#[derive(Debug)]
struct WorstCell {
    lead: u32,
    /// The cell of the dense worst. Ties keep the lowest cell.
    cell: Option<u32>,
    totals: UnionTotals,
}

impl WorstCell {
    fn new(lead: u32, demand: &ClusterStorageDemand) -> Self {
        Self {
            lead,
            cell: None,
            totals: UnionTotals::new(demand),
        }
    }

    fn offer(&mut self, cell: u32, candidate: &UnionTotals) {
        if self.cell.is_none() || candidate.dense_slots > self.totals.dense_slots {
            self.cell = Some(cell);
            self.totals.dense_slots = candidate.dense_slots;
        }
        for (worst, candidate) in self.totals.families.iter_mut().zip(&candidate.families) {
            worst.0 = worst.0.max(candidate.0);
            worst.1 = worst.1.max(candidate.1);
        }
    }

    /// Hold `union` too, keeping the cell the worst single set names.
    fn raise(&mut self, union: &UnionTotals) {
        self.totals.dense_slots = self.totals.dense_slots.max(union.dense_slots);
        for (worst, union) in self.totals.families.iter_mut().zip(&union.families) {
            worst.0 = worst.0.max(union.0);
            worst.1 = worst.1.max(union.1);
        }
    }

    fn into_entry(self, demand: &ClusterStorageDemand) -> anyhow::Result<ShMandatoryBoundEntry> {
        let units = |value: u64, name: &str| {
            u32::try_from(value)
                .map_err(|_| anyhow::anyhow!("SH mandatory bound: {value} {name} exceed u32"))
        };
        Ok(ShMandatoryBoundEntry {
            lead: self.lead,
            worst_dense_slots: units(self.totals.dense_slots, "dense slots")?,
            worst_cell: self
                .cell
                .ok_or_else(|| anyhow::anyhow!("SH mandatory bound saw no camera cell"))?,
            families: demand
                .families
                .iter()
                .zip(self.totals.families)
                .map(|(family, (entries, tile_f16))| {
                    Ok(ShMandatoryBoundFamily {
                        resource_index: family.resource_index,
                        worst_entries: units(entries, "sparse entries")?,
                        worst_tile_f16: units(tile_f16, "sparse f16 values")?,
                    })
                })
                .collect::<anyhow::Result<_>>()?,
        })
    }
}
