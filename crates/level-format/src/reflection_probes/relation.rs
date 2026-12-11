// Section 54's cell→probe relation: the cells each probe's bound faces touch, as an offset table into one sorted cell list. The compiler's per-cell fit and the runtime's demand read the same relation.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §PRL section IDs (id 54)

use super::ReflectionProbesError;

/// Per probe in record order, the ascending, deduplicated runtime cell ids its
/// bound faces touch. Empty (no offsets, no cells) on a level without a usable
/// id 51, which keeps the level-wide cap and loads all-resident; the wire
/// writes that as an offset table of zeros. Otherwise `offsets` holds probe
/// count + 1 entries, starting at 0, never falling, ending at `cells.len()`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReflectionProbeRelation {
    pub offsets: Vec<u32>,
    pub cells: Vec<u32>,
}

impl super::ReflectionProbesSection {
    /// Whether the section was compiled without a usable id 51: an empty
    /// relation and both pool bounds 0. Such a level kept the level-wide cap
    /// and loads all-resident; the decoder refuses an empty relation beside
    /// any bound. The loader's residency choice and the compiler's Build
    /// Summary read this one rule.
    pub fn compiled_without_usable_id51(&self) -> bool {
        self.relation.is_empty() && self.water_pool_bound == 0 && self.world_pool_bound == 0
    }
}

impl ReflectionProbeRelation {
    /// Whether no probe lists a cell: the form a level without a usable id 51
    /// writes.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The cells probe `probe` belongs to; empty for an empty relation.
    pub fn cells_of(&self, probe: usize) -> &[u32] {
        match (self.offsets.get(probe), self.offsets.get(probe + 1)) {
            (Some(&start), Some(&end)) => &self.cells[start as usize..end as usize],
            _ => &[],
        }
    }

    /// The decoder's structural check over `probe_count` probes: an offset
    /// table starting at 0, never falling, and ending at the entry count, and
    /// each probe's cells strictly ascending. The entry count is the cell
    /// list's own length.
    pub(super) fn check_structure(&self, probe_count: usize) -> Result<(), ReflectionProbesError> {
        if self.offsets.is_empty() && self.cells.is_empty() {
            return Ok(());
        }
        let entries = self.cells.len();
        if self.offsets.len() != probe_count + 1 {
            return Err(ReflectionProbesError::RelationOffsets(format!(
                "{} offsets for {probe_count} probes",
                self.offsets.len()
            )));
        }
        if self.offsets[0] != 0 {
            return Err(ReflectionProbesError::RelationOffsets(format!(
                "the table starts at {}, not 0",
                self.offsets[0]
            )));
        }
        if let Some(probe) = self.offsets.windows(2).position(|pair| pair[1] < pair[0]) {
            return Err(ReflectionProbesError::RelationOffsets(format!(
                "probe {probe}'s end {} falls below its start {}",
                self.offsets[probe + 1],
                self.offsets[probe]
            )));
        }
        let last = *self.offsets.last().expect("probe count + 1 ≥ 1 offsets");
        if last as usize != entries {
            return Err(ReflectionProbesError::RelationOffsets(format!(
                "the table ends at {last}, not the {entries} entries"
            )));
        }
        for probe in 0..probe_count {
            if let Some(at) = self
                .cells_of(probe)
                .windows(2)
                .position(|pair| pair[1] <= pair[0])
            {
                return Err(ReflectionProbesError::RelationCellOrder {
                    probe,
                    cell: self.cells_of(probe)[at + 1],
                });
            }
        }
        Ok(())
    }

    /// The loader's check against Cells: every listed cell exists, at most
    /// `cell_count` of them.
    pub(super) fn check_cells(&self, cell_count: usize) -> Result<(), ReflectionProbesError> {
        for probe in 0..self.offsets.len().saturating_sub(1) {
            if let Some(&cell) = self
                .cells_of(probe)
                .iter()
                .find(|&&cell| cell as usize >= cell_count)
            {
                return Err(ReflectionProbesError::RelationCellPastCount {
                    probe,
                    cell,
                    cell_count,
                });
            }
        }
        Ok(())
    }
}
