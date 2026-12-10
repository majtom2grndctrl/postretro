// Pinned runtime cells for the probe fit: each pinned cell widened to every member of its cluster, as id 49 pins whole clusters.
// See: context/lib/build_pipeline.md §PRL section IDs (ClusterDirectory) · resource_management.md §5.3

use std::collections::BTreeSet;

use postretro_level_format::cluster_directory::CanonicalCellPartition;

use crate::cluster_directory_bake::{cluster_by_cell, cluster_id_for_cell, cluster_members};

/// The cells every camera cell's fit counts as pinned: each of
/// `pinned_cell_ids` (the resolved streaming hints' pins) widened to its
/// cluster in `partition`, ascending and deduplicated. Id 49 is built after
/// the probe stage, so the pins come from the atlas stage's partition plan,
/// widened the way id 49 flags and the lightmap bound reads them.
pub(crate) fn pinned_cells(
    pinned_cell_ids: &[u32],
    partition: &CanonicalCellPartition,
    cell_count: usize,
) -> anyhow::Result<Vec<u32>> {
    if pinned_cell_ids.is_empty() {
        return Ok(Vec::new());
    }
    let cluster_of = cluster_by_cell(partition, cell_count)?;
    let clusters = pinned_cell_ids
        .iter()
        .map(|&cell| cluster_id_for_cell(cell, &cluster_of))
        .collect::<anyhow::Result<BTreeSet<u32>>>()?;
    let mut cells = Vec::new();
    for cluster in clusters {
        cells.extend_from_slice(cluster_members(partition, cluster)?);
    }
    cells.sort_unstable();
    cells.dedup();
    Ok(cells)
}

#[cfg(test)]
mod tests {
    use postretro_level_format::cluster_directory::ClusterRecord;

    use super::*;

    /// Clusters {0, 2}, {1} and {3, 4, 5} over six cells, members stored in
    /// cluster order.
    fn partition() -> CanonicalCellPartition {
        let cluster = |member_start, member_count| ClusterRecord {
            bounds_min: [0.0; 3],
            bounds_max: [0.0; 3],
            member_start,
            member_count,
            range_start: 0,
            range_count: 0,
            primitive_count: 0,
            flags: 0,
        };
        CanonicalCellPartition {
            clusters: vec![cluster(0, 2), cluster(2, 1), cluster(3, 3)],
            members: vec![0, 2, 1, 3, 4, 5],
        }
    }

    #[test]
    fn a_pinned_cell_pins_every_cell_of_its_cluster() {
        // Cell 4 pins cluster 2; cell 2 pins cluster 0. Cell 5 repeats
        // cluster 2's pin.
        assert_eq!(
            pinned_cells(&[2, 4, 5], &partition(), 6).unwrap(),
            vec![0, 2, 3, 4, 5]
        );
    }

    #[test]
    fn no_pins_pin_no_cell() {
        assert!(pinned_cells(&[], &partition(), 6).unwrap().is_empty());
    }

    #[test]
    fn a_pin_past_the_cells_fails() {
        assert!(pinned_cells(&[6], &partition(), 6).is_err());
    }
}
