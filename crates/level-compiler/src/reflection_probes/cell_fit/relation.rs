// The cell→probe relation: each placed probe's runtime cells, from the faces it binds; one relation serves the compiler's fit and the runtime's demand.
// See: context/lib/resource_management.md §5.3

use postretro_level_format::cells::CellsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::reflection_probes::ReflectionProbeRelation;

use super::super::placement::PlacedProbe;
use super::face_bounds::{FaceBounds, fluid_face_bounds};

/// Each probe's runtime cells, sorted and deduplicated, probes in placement
/// order: an offset table of probe count + 1 into one cell list, the layout
/// section 54's relation stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProbeCellRelation {
    offsets: Vec<u32>,
    cells: Vec<u32>,
}

impl ProbeCellRelation {
    pub(crate) fn probe_count(&self) -> usize {
        self.offsets.len() - 1
    }

    /// Cell ids summed over probes: the stored list's length.
    #[cfg(test)]
    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    /// `probe`'s cells, ascending.
    pub(crate) fn cells_of(&self, probe: usize) -> &[u32] {
        &self.cells[self.offsets[probe] as usize..self.offsets[probe + 1] as usize]
    }

    /// The relation as section 54 stores it.
    pub(crate) fn into_section(self) -> ReflectionProbeRelation {
        ReflectionProbeRelation {
            offsets: self.offsets,
            cells: self.cells,
        }
    }

    /// The relation inverted over `cell_count` cells: each cell's probes,
    /// ascending.
    pub(crate) fn probes_by_cell(&self, cell_count: usize) -> anyhow::Result<CellProbes> {
        let mut counts = vec![0u32; cell_count + 1];
        for &cell in &self.cells {
            anyhow::ensure!(
                (cell as usize) < cell_count,
                "the probe relation names cell {cell}, past the level's {cell_count}"
            );
            counts[cell as usize + 1] += 1;
        }
        for i in 1..counts.len() {
            counts[i] += counts[i - 1];
        }
        let mut cursor = counts.clone();
        let mut probes = vec![0u32; self.cells.len()];
        // Probes ascend in the outer loop, so each cell's list ascends.
        for probe in 0..self.probe_count() {
            for &cell in self.cells_of(probe) {
                probes[cursor[cell as usize] as usize] = probe as u32;
                cursor[cell as usize] += 1;
            }
        }
        Ok(CellProbes {
            offsets: counts,
            probes,
        })
    }
}

/// The relation inverted: each runtime cell's probes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CellProbes {
    offsets: Vec<u32>,
    probes: Vec<u32>,
}

impl CellProbes {
    /// `cell`'s probes, ascending; empty past the cell count.
    pub(crate) fn probes_in(&self, cell: u32) -> &[u32] {
        match (
            self.offsets.get(cell as usize),
            self.offsets.get(cell as usize + 1),
        ) {
            (Some(&start), Some(&end)) => &self.probes[start as usize..end as usize],
            _ => &[],
        }
    }
}

/// Every probe's cells. A world face (id-17 numbering) belongs to the one
/// cell whose face range holds it: ranges index the final faces, after the
/// atlas stage's oversize-face cut, so the relation is exact face-in-cell. A
/// fluid face (id-52 numbering) belongs to every cell, not solid and not
/// exterior, whose bounds its bounds touch, the test the runtime fluid
/// collector culls with. Reads cell bounds and bindings only.
pub(crate) fn bake_relation(
    probes: &[PlacedProbe],
    cells: &CellsSection,
    volumes: &EnvironmentVolumesSection,
) -> anyhow::Result<ProbeCellRelation> {
    let face_cells = FaceCells::of(cells)?;
    let fluid_cells = FluidCells::of(cells);
    let mut offsets = Vec::with_capacity(probes.len() + 1);
    offsets.push(0u32);
    let mut out = Vec::new();
    let mut scratch = Vec::new();
    for (index, probe) in probes.iter().enumerate() {
        scratch.clear();
        for &face in &probe.world_faces {
            let cell = face_cells.cell_of(face).ok_or_else(|| {
                anyhow::anyhow!(
                    "probe {index} binds world face {face}, which no runtime cell holds"
                )
            })?;
            scratch.push(cell);
        }
        for &binding in &probe.fluid_faces {
            let bounds = fluid_face_bounds(volumes, binding)?;
            fluid_cells.touching(&bounds, &mut scratch);
        }
        scratch.sort_unstable();
        scratch.dedup();
        out.extend_from_slice(&scratch);
        offsets.push(u32::try_from(out.len())?);
    }
    Ok(ProbeCellRelation {
        offsets,
        cells: out,
    })
}

/// Each world face's runtime cell, from the cells' face ranges.
struct FaceCells(Vec<u32>);

impl FaceCells {
    fn of(cells: &CellsSection) -> anyhow::Result<Self> {
        let faces = cells
            .cells
            .iter()
            .map(|c| c.face_start as usize + c.face_count as usize)
            .max()
            .unwrap_or(0);
        let mut cell_of = vec![u32::MAX; faces];
        for (cell, record) in cells.cells.iter().enumerate() {
            let start = record.face_start as usize;
            for slot in &mut cell_of[start..start + record.face_count as usize] {
                anyhow::ensure!(
                    *slot == u32::MAX,
                    "runtime cells {} and {cell} both hold a face",
                    *slot
                );
                *slot = cell as u32;
            }
        }
        Ok(Self(cell_of))
    }

    fn cell_of(&self, face: u32) -> Option<u32> {
        self.0
            .get(face as usize)
            .copied()
            .filter(|&cell| cell != u32::MAX)
    }
}

/// The cells a fluid face can belong to, by ascending bounds minimum X, so a
/// face tests only the prefix whose minimum lies at or below its maximum.
struct FluidCells(Vec<(u32, FaceBounds)>);

impl FluidCells {
    fn of(cells: &CellsSection) -> Self {
        let mut candidates: Vec<(u32, FaceBounds)> = cells
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_solid() && !c.is_exterior())
            .map(|(cell, c)| (cell as u32, FaceBounds::of_cell(c)))
            .collect();
        candidates.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x).then(a.0.cmp(&b.0)));
        Self(candidates)
    }

    fn touching(&self, bounds: &FaceBounds, out: &mut Vec<u32>) {
        let end = self
            .0
            .partition_point(|(_, cell)| cell.min.x <= bounds.max.x);
        out.extend(
            self.0[..end]
                .iter()
                .filter(|(_, cell)| cell.touches(bounds))
                .map(|&(cell, _)| cell),
        );
    }
}

#[cfg(test)]
#[path = "relation_tests.rs"]
mod tests;
