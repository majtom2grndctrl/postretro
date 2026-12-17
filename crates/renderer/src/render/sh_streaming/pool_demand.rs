//! What an install, or the whole mandatory tier, needs from the pools.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::allocator::{AllocationUndo, reserved_tile_f16};
use super::*;
use postretro_render_cpu::sh_residency::sparse_row_demand;

#[derive(Debug, Clone, Copy)]
struct RowDemand {
    section_id: u32,
    row: u32,
    entries: u32,
    tile_f16: u32,
}

/// Storage named once each, whoever else names it. Cluster bytes do not add
/// up under shared references, so this is a unique union, resident or not.
#[derive(Debug, Default)]
pub(super) struct PoolDemand {
    /// `(node ordinal, tiles)`.
    nodes: Vec<(u32, u32)>,
    rows: Vec<RowDemand>,
}

/// One allocation `place` made, undone before it returns.
#[derive(Debug, Clone, Copy)]
pub(super) enum PlaceUndo {
    Dense(AllocationUndo),
    Entries(u32, AllocationUndo),
    Tiles(u32, AllocationUndo),
}

/// Each pool's address high-water once a demand has placed: first-fit against
/// the free ranges held right now, so fragmentation is already in the figure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PoolPlacement {
    pub(super) dense_slots: u32,
    pub(super) sparse: SparseCapacities,
}

impl PoolDemand {
    /// A demand of `nodes` (ordinals) with their tile counts and `rows` as
    /// `(family, row, entries, f16 tiles)`: what a placement's survey found.
    pub(super) fn from_parts(
        nodes: Vec<(u32, u32)>,
        rows: impl Iterator<Item = (u32, u32, u32, u32)>,
    ) -> Self {
        Self {
            nodes,
            rows: rows
                .map(|(section_id, row, entries, tile_f16)| RowDemand {
                    section_id,
                    row,
                    entries,
                    tile_f16,
                })
                .collect(),
        }
    }

    /// Nodes and rows demanded: what a placement check's work is bounded by.
    #[cfg(test)]
    pub(super) fn items(&self) -> usize {
        self.nodes.len() + self.rows.len()
    }

    /// Dense slots the demand names, each node once.
    pub(super) fn dense_slots(&self) -> u64 {
        self.nodes.iter().map(|&(_, tiles)| u64::from(tiles)).sum()
    }

    /// Entries and reserved f16 the demand names in `section_id`: what its
    /// rows allocate there, each row once.
    pub(super) fn sparse_units(
        &self,
        section_id: u32,
    ) -> Result<(u64, u64), ShResidencyDrainError> {
        self.rows
            .iter()
            .filter(|row| row.section_id == section_id)
            .try_fold((0u64, 0u64), |(entries, tile_f16), row| {
                Ok((
                    entries + u64::from(row.entries),
                    tile_f16 + u64::from(reserved_tile_f16(row.tile_f16)?),
                ))
            })
    }
}

impl ShResidencyState {
    /// The unique union of what `clusters` name, priced from id 49 alone: a
    /// mandatory target usually has no chunk in hand yet. This walks every
    /// cluster's probes, so it belongs on the growth path and nowhere hotter.
    pub(super) fn mandatory_demand(
        &self,
        clusters: &[u32],
    ) -> Result<PoolDemand, ShResidencyDrainError> {
        let mut nodes = BTreeSet::new();
        let mut rows = BTreeMap::new();
        for &cluster_id in clusters {
            let storage = self
                .cluster_storage
                .get(cluster_id as usize)
                .ok_or(ShResidencyDrainError::TargetOutOfRange(cluster_id))?;
            for probes in &storage.dense {
                // Consecutive probes mostly repeat the previous node.
                let mut last = None;
                let ordinals = self
                    .node_index
                    .dense()
                    .get(probes.start as usize..probes.end as usize)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?;
                for &node in ordinals {
                    if node != node_index::NO_NODE && last != Some(node) {
                        nodes.insert(node);
                        last = Some(node);
                    }
                }
            }
            for (section_id, section_rows) in &storage.sparse {
                for row in section_rows.clone() {
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        rows.entry((*section_id, row))
                    {
                        entry.insert(sparse_row_demand(
                            &self.source_metadata,
                            cluster_id,
                            *section_id,
                            row,
                        )?);
                    }
                }
            }
        }
        Ok(PoolDemand {
            nodes: self.with_tile_counts(0, nodes)?,
            rows: rows
                .into_iter()
                .map(|((section_id, row), (entries, tile_f16))| RowDemand {
                    section_id,
                    row,
                    entries,
                    tile_f16,
                })
                .collect(),
        })
    }

    fn with_tile_counts(
        &self,
        cluster_id: u32,
        nodes: BTreeSet<u32>,
    ) -> Result<Vec<(u32, u32)>, ShResidencyDrainError> {
        nodes
            .into_iter()
            .map(|node| {
                if node as usize >= self.node_index.len() {
                    return Err(malformed(cluster_id, "node lacks id-34 prefix metadata"));
                }
                Ok((node, self.node_index.layout(node).tile_count))
            })
            .collect()
    }

    /// Where `demand` would land, read against the mirrors as they stand.
    /// Storage already live costs nothing, and a free that took shared
    /// storage away costs it again, so this stays exact across evictions.
    ///
    /// The live allocators place it and then undo it exactly, newest first:
    /// no allocator is cloned, and the work is one first-fit descent and one
    /// undo per demanded node and row, however fragmented the pools are.
    pub(super) fn place(
        &mut self,
        demand: &PoolDemand,
    ) -> Result<PoolPlacement, ShResidencyDrainError> {
        let mut undo = std::mem::take(&mut self.place_undo);
        undo.clear();
        let placed = self.place_with_undo(demand, &mut undo);
        for step in undo.drain(..).rev() {
            match step {
                PlaceUndo::Dense(step) => self.dense_slots.undo_allocation(step),
                PlaceUndo::Entries(section_id, step) => {
                    if let Some(pool) = self.sparse_pools.get_mut(&section_id) {
                        pool.entries.undo_allocation(step);
                    }
                }
                PlaceUndo::Tiles(section_id, step) => {
                    if let Some(pool) = self.sparse_pools.get_mut(&section_id) {
                        pool.tiles.undo_allocation(step);
                    }
                }
            }
        }
        self.place_undo = undo;
        placed
    }

    fn place_with_undo(
        &mut self,
        demand: &PoolDemand,
        undo: &mut Vec<PlaceUndo>,
    ) -> Result<PoolPlacement, ShResidencyDrainError> {
        #[cfg(test)]
        {
            self.place_items += (demand.nodes.len() + demand.rows.len()) as u64;
        }
        for &(node, tiles) in &demand.nodes {
            if !self.node_slots.contains(node) {
                let (_, step) = self.dense_slots.allocate_undoable(tiles)?;
                undo.push(PlaceUndo::Dense(step));
            }
        }
        for row in &demand.rows {
            if self
                .storage_refs
                .holds_sparse_row(&(row.section_id, row.row))
            {
                continue;
            }
            let pool = self.sparse_pools.get_mut(&row.section_id).ok_or(
                ShResidencyDrainError::MalformedChunk {
                    cluster_id: 0,
                    reason: "sparse source disappeared during placement",
                },
            )?;
            let (_, step) = pool.entries.allocate_undoable(row.entries)?;
            undo.push(PlaceUndo::Entries(row.section_id, step));
            let (_, step) = pool
                .tiles
                .allocate_undoable(reserved_tile_f16(row.tile_f16)?)?;
            undo.push(PlaceUndo::Tiles(row.section_id, step));
        }
        Ok(PoolPlacement {
            dense_slots: self.dense_slots.capacity,
            sparse: self
                .sparse_pools
                .iter()
                .map(|(&section_id, pool)| {
                    (section_id, (pool.entries.capacity, pool.tiles.capacity))
                })
                .collect(),
        })
    }

    /// Whether the pools as allocated now hold `placement`. A state with no
    /// GPU pools has no physical capacity to run out of.
    pub(super) fn holds(&self, placement: &PoolPlacement) -> bool {
        let Some(gpu) = self.gpu.as_ref() else {
            return true;
        };
        placement.dense_slots <= gpu.shape.slots
            && placement
                .sparse
                .iter()
                .all(|(&section_id, &(entries, tiles))| {
                    entries <= gpu.sparse_entry_capacity(section_id)
                        && tiles <= gpu.sparse_tile_f16_capacity(section_id)
                })
    }

    /// Refuse a staged install whose provisional ranges ran past the pools.
    /// `FirstFitRanges::capacity` is only an address high-water and may exceed
    /// the GPU shape after fragmentation, so no upload may address it unchecked.
    pub(super) fn check_pool_room(&self) -> Result<(), ShResidencyDrainError> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Ok(());
        };
        let room = self.dense_slots.capacity <= gpu.shape.slots
            && self.sparse_pools.iter().all(|(&section_id, pool)| {
                pool.entries.capacity <= gpu.sparse_entry_capacity(section_id)
                    && pool.tiles.capacity <= gpu.sparse_tile_f16_capacity(section_id)
            });
        if room {
            Ok(())
        } else {
            Err(ShResidencyDrainError::PoolShortfall)
        }
    }
}
