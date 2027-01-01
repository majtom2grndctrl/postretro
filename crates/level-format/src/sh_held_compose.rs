//! Which affinity rows a level composes before it can be entered, and how many
//! frames they take beside a running level. One source, so the compiler prices
//! the work the renderer does.
//! See: context/lib/rendering_pipeline.md §4 (Held compose)

use crate::SectionId;
use crate::cluster_directory::ClusterDirectorySection;
use crate::sh_pool_size::affinity_cell_count;
use crate::sh_volume::OctahedralShProbe;

/// Row-passes a held level composes in a frame that draws another, and a
/// published one spends on rows left over at its commit. A row-pass is one
/// affinity row through one compose pass. Sized to about 1 ms of GPU at
/// about 10 us a row-pass on a Radeon Pro 5300M. That card and a GTX 1660 Super
/// kept their frame budget with it while a level loaded beside another.
pub const HELD_ROW_PASSES_BESIDE: usize = 100;

/// The compose passes a level runs besides the indirect one, which it always
/// runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShDirectPasses {
    /// The static direct pass.
    pub direct: bool,
    /// The animated direct pass, which runs only after a static one.
    pub animated: bool,
}

impl ShDirectPasses {
    /// The passes a row composes in, given which halves of it are resident.
    pub fn row_passes(self, indirect: bool, direct: bool) -> usize {
        let direct = usize::from(self.direct && direct);
        usize::from(indirect) + direct * (1 + usize::from(self.animated))
    }
}

/// What is left of one frame's row-passes.
#[derive(Debug, Clone, Copy)]
pub struct RowPassRoom {
    left: usize,
    untouched: bool,
}

impl RowPassRoom {
    pub fn new(row_passes: usize) -> Self {
        Self {
            left: row_passes,
            untouched: true,
        }
    }

    pub fn is_spent(&self) -> bool {
        self.left == 0
    }

    /// Take `cost`, or refuse it. A frame with any room takes one group
    /// whatever it costs, so compose always advances.
    pub fn take(&mut self, cost: usize) -> bool {
        if cost > self.left && !(self.untouched && self.left > 0) {
            return false;
        }
        self.left = self.left.saturating_sub(cost);
        self.untouched = false;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AffinityRowError {
    #[error("an affinity row or probe lies outside the grid")]
    OutsideGrid,
    #[error("one affinity row resolves to multiple scaled-node writers")]
    MultipleWriters,
    #[error("a cluster's ranges lie outside id 49")]
    MalformedDirectory,
}

/// The affinity row of a 4×4×4 brick. `None` past the grid.
pub fn affinity_row(brick: [u32; 3], grid: [u32; 3]) -> Option<u32> {
    let [across, up, deep] = grid.map(|dimension| dimension.div_ceil(4));
    if brick[0] >= across || brick[1] >= up || brick[2] >= deep {
        return None;
    }
    let slab = across.checked_mul(up)?;
    (brick[0] + brick[1] * across).checked_add(brick[2].checked_mul(slab)?)
}

/// The dense probes of affinity `row`, cut at the grid's far faces.
pub fn row_probes([width, height, depth]: [u32; 3], row: u32) -> impl Iterator<Item = u32> {
    let [across, up] = [width.div_ceil(4), height.div_ceil(4)];
    let corner = [row % across, row / across % up, row / (across * up)].map(|at| at * 4);
    let end = |at: u32, size: u32| (at + 4).min(size);
    (corner[2]..end(corner[2], depth)).flat_map(move |z| {
        (corner[1]..end(corner[1], height)).flat_map(move |y| {
            (corner[0]..end(corner[0], width)).map(move |x| x + width * (y + height * z))
        })
    })
}

/// The affinity rows a run of `len` probes from dense index `start` crosses,
/// each once per crossing.
pub fn run_rows([width, height, _]: [u32; 3], start: u32, len: u32) -> impl Iterator<Item = u32> {
    let [across, up] = [width.div_ceil(4), height.div_ceil(4)];
    let end = start + len;
    let mut dense = start;
    std::iter::from_fn(move || {
        if dense >= end {
            return None;
        }
        let [x, y, z] = [
            dense % width,
            dense / width % height,
            dense / (width * height),
        ];
        // To the next row along x, or the next line of the grid.
        dense += (4 - x % 4).min(width - x);
        Some(x / 4 + across * (y / 4 + up * (z / 4)))
    })
}

/// The row that composes `row`'s stored tile when a node spanning several
/// bricks stores it: that node's first brick. `node_at` gives a probe's node
/// origin, in bricks, where its node spans more than one.
pub fn scaled_writer_row(
    grid: [u32; 3],
    row: u32,
    node_at: impl Fn(u32) -> Option<[u32; 3]>,
) -> Result<Option<u32>, AffinityRowError> {
    let rows = affinity_cell_count(grid.map(|dimension| dimension.div_ceil(4)));
    let probes = affinity_cell_count(grid);
    if probes.is_err() || rows.is_ok_and(|rows| row >= rows) {
        return Err(AffinityRowError::OutsideGrid);
    }
    let mut writer = None;
    for origin in row_probes(grid, row).filter_map(node_at) {
        let row = affinity_row(origin, grid).ok_or(AffinityRowError::OutsideGrid)?;
        if writer.is_some_and(|prior| prior != row) {
            return Err(AffinityRowError::MultipleWriters);
        }
        writer = Some(row);
    }
    Ok(writer)
}

/// The brick a node of `scale` that holds `brick` starts at.
pub fn node_origin(brick: [u32; 3], scale: u8) -> [u32; 3] {
    brick.map(|coordinate| (coordinate >> scale) << scale)
}

/// The streamed SH volume whose clusters compose.
#[derive(Debug, Clone, Copy)]
pub struct HeldShLevel<'a> {
    pub directory: &'a ClusterDirectorySection,
    pub grid_dimensions: [u32; 3],
    pub probes: &'a [OctahedralShProbe],
    /// The level stores id 35, so a cluster's probes carry direct light too.
    pub direct_base: bool,
    pub passes: ShDirectPasses,
}

/// What a set of clusters composes before the last of them can be sampled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldComposeWork {
    /// Rows, each once.
    pub rows: usize,
    /// Rows by the passes each composes in. A row whose tile another writes
    /// brings that row along, again if an earlier frame composed it.
    pub row_passes: usize,
    /// Frames of [`HELD_ROW_PASSES_BESIDE`] they fill, with every cluster
    /// landed and the running level composing none of its own.
    pub frames: usize,
}

const INDIRECT: u8 = 1;
const DIRECT: u8 = 2;

impl HeldShLevel<'_> {
    /// The work of `clusters` landing in that order.
    pub fn compose_work(&self, clusters: &[u32]) -> Result<HeldComposeWork, AffinityRowError> {
        let grid = self.grid_dimensions;
        let row_count = affinity_cell_count(grid.map(|dimension| dimension.div_ceil(4)))
            .map_err(|_| AffinityRowError::OutsideGrid)? as usize;
        let mut resident = vec![0u8; row_count];
        let mut order = Vec::new();
        for &cluster in clusters {
            self.visit_cluster_rows(cluster, |row, halves| {
                let held = resident
                    .get_mut(row as usize)
                    .ok_or(AffinityRowError::OutsideGrid)?;
                if *held == 0 {
                    order.push(row);
                }
                *held |= halves;
                Ok(())
            })?;
        }

        let passes = |row: u32| {
            let halves = resident[row as usize];
            self.passes
                .row_passes(halves & INDIRECT != 0, halves & DIRECT != 0)
        };
        let mut work = HeldComposeWork::default();
        let mut room = RowPassRoom::new(0);
        // The frame each row last composed in; 0 for none yet.
        let mut composed_in = vec![0usize; row_count];
        for row in order {
            if composed_in[row as usize] != 0 || passes(row) == 0 {
                continue;
            }
            let writer = scaled_writer_row(grid, row, |dense| self.scaled_node_at(dense))?
                .filter(|&writer| writer != row && passes(writer) > 0);
            let cost = |frame: usize| {
                let writer = writer.filter(|&writer| composed_in[writer as usize] != frame);
                passes(row) + writer.map_or(0, passes)
            };
            let mut taken = cost(work.frames);
            if !room.take(taken) {
                work.frames += 1;
                room = RowPassRoom::new(HELD_ROW_PASSES_BESIDE);
                taken = cost(work.frames);
                room.take(taken);
            }
            work.row_passes += taken;
            for row in std::iter::once(row).chain(writer) {
                work.rows += usize::from(composed_in[row as usize] == 0);
                composed_in[row as usize] = work.frames;
            }
        }
        Ok(work)
    }

    /// Every row `cluster` makes resident, with the halves it brings. A row
    /// repeats.
    fn visit_cluster_rows(
        &self,
        cluster: u32,
        mut visit: impl FnMut(u32, u8) -> Result<(), AffinityRowError>,
    ) -> Result<(), AffinityRowError> {
        let directory = self.directory;
        let ranges = directory
            .clusters
            .get(cluster as usize)
            .and_then(|cluster| {
                let start = cluster.range_start as usize;
                directory
                    .ranges
                    .get(start..start.checked_add(cluster.range_count as usize)?)
            })
            .ok_or(AffinityRowError::MalformedDirectory)?;
        for range in ranges {
            let section = directory
                .resources
                .get(range.resource_index as usize)
                .ok_or(AffinityRowError::MalformedDirectory)?
                .section_id;
            let end = range
                .start
                .checked_add(range.count)
                .ok_or(AffinityRowError::MalformedDirectory)?;
            if section == SectionId::OctahedralShVolume as u32 {
                let halves = INDIRECT | if self.direct_base { DIRECT } else { 0 };
                for run in self.valid_runs(range.start..end)? {
                    for row in run_rows(self.grid_dimensions, run.start, run.end - run.start) {
                        visit(row, halves)?;
                    }
                }
                continue;
            }
            let halves = if section == SectionId::DeltaShVolumes as u32 {
                INDIRECT
            } else if section == SectionId::DirectShDeltaVolumes as u32
                || section == SectionId::AnimatedDirectShDeltaVolumes as u32
            {
                DIRECT
            } else {
                continue;
            };
            for row in range.start..end {
                visit(row, halves)?;
            }
        }
        Ok(())
    }

    /// The runs of stored probes in `range`: a chunk leaves out the rest.
    fn valid_runs(
        &self,
        range: std::ops::Range<u32>,
    ) -> Result<Vec<std::ops::Range<u32>>, AffinityRowError> {
        let probes = self
            .probes
            .get(range.start as usize..range.end as usize)
            .ok_or(AffinityRowError::OutsideGrid)?;
        let mut runs: Vec<std::ops::Range<u32>> = Vec::new();
        for (dense, probe) in range.zip(probes) {
            if probe.validity == 0 {
                continue;
            }
            match runs.last_mut() {
                Some(run) if run.end == dense => run.end += 1,
                _ => runs.push(dense..dense + 1),
            }
        }
        Ok(runs)
    }

    /// The origin of probe `dense`'s node, when it spans several bricks.
    fn scaled_node_at(&self, dense: u32) -> Option<[u32; 3]> {
        let probe = self.probes.get(dense as usize)?;
        let [width, height, _] = self.grid_dimensions;
        (probe.validity != 0 && probe.node_scale > 0).then(|| {
            let probe_at = [
                dense % width,
                dense / width % height,
                dense / (width * height),
            ];
            node_origin(probe_at.map(|at| at / 4), probe.node_scale)
        })
    }
}

#[cfg(test)]
#[path = "sh_held_compose_tests.rs"]
mod tests;
