//! What an install, or the whole mandatory tier, needs from the pools.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::allocator::AllocationUndo;
use super::*;
use postretro_level_format::sh_pool_size::reserved_tile_f16;
use postretro_render_cpu::sh_residency::sparse_row_demand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowDemand {
    section_id: u32,
    row: u32,
    entries: u32,
    tile_f16: u32,
}

/// Storage named once each, whoever else names it. Cluster bytes do not add
/// up under shared references, so this is a unique union, resident or not.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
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
    /// Where the demand's own new ranges end: below a shrink's cap or not,
    /// whatever else lies above it.
    placed: PoolCap,
}

/// Where a shrink lets a new range end: the sizes its pools go to. Nothing
/// places past it from the drain the shrink begins until its swap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct PoolCap {
    pub(super) dense_slots: u32,
    /// Entries and f16 tiles by family.
    pub(super) sparse: SparseCapacities,
}

impl PoolCap {
    /// `section_id`'s cap; a family it does not name has no room.
    pub(super) fn row_cap(&self, section_id: u32) -> (u32, u32) {
        self.sparse.get(&section_id).copied().unwrap_or((0, 0))
    }

    /// A row's entries and tiles in `section_id` end by the cap.
    pub(super) fn holds_row(
        &self,
        section_id: u32,
        (entries, tiles): (PoolRange, PoolRange),
    ) -> bool {
        let cap = self.row_cap(section_id);
        entries.end() <= cap.0 && tiles.end() <= cap.1
    }

    fn contains(&self, placed: &Self) -> bool {
        placed.dense_slots <= self.dense_slots
            && placed.sparse.iter().all(|(&section_id, ends)| {
                let cap = self.row_cap(section_id);
                ends.0 <= cap.0 && ends.1 <= cap.1
            })
    }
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

/// The mirrors a placement check reads, and writes only to undo before it
/// returns: the frame thread's live ones, or a growth's sizing scratch on
/// the stream thread.
pub(super) struct PlaceMirrors<'a> {
    pub(super) node_slots: &'a NodeSlots,
    pub(super) storage_refs: &'a StorageRefs,
    pub(super) dense_slots: &'a mut FirstFitRanges,
    pub(super) sparse_pools: &'a mut BTreeMap<u32, SparsePool>,
}

/// The level's tables a demand is priced from, none of which play changes.
pub(super) struct DemandTables<'a> {
    pub(super) cluster_storage: &'a [ClusterStorage],
    pub(super) node_index: &'a NodeIndex,
    pub(super) source_metadata: &'a postretro_level_loader::ShStreamSourceMetadata,
}

/// The unique union of what `clusters` name, priced from id 49 alone: a
/// mandatory target usually has no chunk in hand yet. This walks every
/// cluster's probes, so it runs where a growth is sized, on the stream
/// thread, and nowhere hotter.
pub(super) fn mandatory_demand_of(
    tables: DemandTables<'_>,
    clusters: &[u32],
) -> Result<PoolDemand, ShResidencyDrainError> {
    let mut nodes = BTreeSet::new();
    let mut rows = BTreeMap::new();
    for &cluster_id in clusters {
        let storage = tables
            .cluster_storage
            .get(cluster_id as usize)
            .ok_or(ShResidencyDrainError::TargetOutOfRange(cluster_id))?;
        for probes in &storage.dense {
            // Consecutive probes mostly repeat the previous node.
            let mut last = None;
            let ordinals = tables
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
                        tables.source_metadata,
                        cluster_id,
                        *section_id,
                        row,
                    )?);
                }
            }
        }
    }
    Ok(PoolDemand {
        nodes: with_tile_counts(tables.node_index, 0, nodes)?,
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
    node_index: &NodeIndex,
    cluster_id: u32,
    nodes: BTreeSet<u32>,
) -> Result<Vec<(u32, u32)>, ShResidencyDrainError> {
    nodes
        .into_iter()
        .map(|node| {
            if node as usize >= node_index.len() {
                return Err(malformed(cluster_id, "node lacks id-34 prefix metadata"));
            }
            Ok((node, node_index.layout(node).tile_count))
        })
        .collect()
}

/// Where `demand` would land on `mirrors`, each allocation it makes pushed
/// to `undo`: the caller undoes them, newest first ([`undo_placed`]).
/// Storage already live costs nothing, and a free that took shared storage
/// away costs it again.
pub(super) fn place_on(
    mirrors: PlaceMirrors<'_>,
    demand: &PoolDemand,
    undo: &mut Vec<PlaceUndo>,
) -> Result<PoolPlacement, ShResidencyDrainError> {
    let mut placed = PoolCap::default();
    for &(node, tiles) in &demand.nodes {
        if !mirrors.node_slots.contains(node) {
            let (range, step) = mirrors.dense_slots.allocate_undoable(tiles)?;
            placed.dense_slots = placed.dense_slots.max(range.end());
            undo.push(PlaceUndo::Dense(step));
        }
    }
    for row in &demand.rows {
        if mirrors
            .storage_refs
            .holds_sparse_row(&(row.section_id, row.row))
        {
            continue;
        }
        let pool = mirrors.sparse_pools.get_mut(&row.section_id).ok_or(
            ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "sparse source disappeared during placement",
            },
        )?;
        let (entries, step) = pool.entries.allocate_undoable(row.entries)?;
        undo.push(PlaceUndo::Entries(row.section_id, step));
        let (tiles, step) = pool
            .tiles
            .allocate_undoable(reserved_tile_f16(row.tile_f16)?)?;
        undo.push(PlaceUndo::Tiles(row.section_id, step));
        let ends = placed.sparse.entry(row.section_id).or_insert((0, 0));
        *ends = (ends.0.max(entries.end()), ends.1.max(tiles.end()));
    }
    Ok(PoolPlacement {
        dense_slots: mirrors.dense_slots.capacity,
        sparse: mirrors
            .sparse_pools
            .iter()
            .map(|(&section_id, pool)| (section_id, (pool.entries.capacity, pool.tiles.capacity)))
            .collect(),
        placed,
    })
}

/// Undo `undo`'s allocations, newest first: the pools end as they began.
pub(super) fn undo_placed(
    dense_slots: &mut FirstFitRanges,
    sparse_pools: &mut BTreeMap<u32, SparsePool>,
    undo: &mut Vec<PlaceUndo>,
) {
    for step in undo.drain(..).rev() {
        match step {
            PlaceUndo::Dense(step) => dense_slots.undo_allocation(step),
            PlaceUndo::Entries(section_id, step) => {
                if let Some(pool) = sparse_pools.get_mut(&section_id) {
                    pool.entries.undo_allocation(step);
                }
            }
            PlaceUndo::Tiles(section_id, step) => {
                if let Some(pool) = sparse_pools.get_mut(&section_id) {
                    pool.tiles.undo_allocation(step);
                }
            }
        }
    }
}

impl ShResidencyState {
    /// [`mandatory_demand_of`] over this level's tables: the synchronous
    /// growth's sizing (capture), and the reference the stream thread's is
    /// tested against.
    pub(super) fn mandatory_demand(
        &self,
        clusters: &[u32],
    ) -> Result<PoolDemand, ShResidencyDrainError> {
        mandatory_demand_of(self.demand_tables(), clusters)
    }

    pub(super) fn demand_tables(&self) -> DemandTables<'_> {
        DemandTables {
            cluster_storage: &self.cluster_storage,
            node_index: &self.node_index,
            source_metadata: &self.source_metadata,
        }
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
        #[cfg(test)]
        {
            self.place_items += (demand.nodes.len() + demand.rows.len()) as u64;
        }
        let placed = place_on(
            PlaceMirrors {
                node_slots: &self.node_slots,
                storage_refs: &self.storage_refs,
                dense_slots: &mut self.dense_slots,
                sparse_pools: &mut self.sparse_pools,
            },
            demand,
            &mut undo,
        );
        undo_placed(&mut self.dense_slots, &mut self.sparse_pools, &mut undo);
        self.place_undo = undo;
        placed
    }

    /// Whether the pools as allocated now hold `placement`, its new ranges
    /// inside a shrink's cap while one is open. A state with no GPU pools has
    /// no physical capacity to run out of.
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
            && self
                .growth
                .cap()
                .is_none_or(|cap| cap.contains(&placement.placed))
    }

    /// Refuse a staged install whose provisional ranges ran past the pools,
    /// or past the cap of a shrink that began while it was open.
    /// `FirstFitRanges::capacity` is only an address high-water and may exceed
    /// the GPU shape after fragmentation, so no upload may address it unchecked.
    pub(super) fn check_pool_room(
        &self,
        journal: &InstallJournal,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Ok(());
        };
        let room = self.dense_slots.capacity <= gpu.shape.slots
            && self.sparse_pools.iter().all(|(&section_id, pool)| {
                pool.entries.capacity <= gpu.sparse_entry_capacity(section_id)
                    && pool.tiles.capacity <= gpu.sparse_tile_f16_capacity(section_id)
            })
            && self.growth.cap().is_none_or(|cap| journal.ends_within(cap));
        if room {
            Ok(())
        } else {
            Err(ShResidencyDrainError::PoolShortfall)
        }
    }
}
