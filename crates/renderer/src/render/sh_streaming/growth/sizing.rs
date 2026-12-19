//! A growth's sizing on the stream thread: today's size, read from the held
//! pool's mirrors through shares, placed on scratch copies of its allocators.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeMap;
use std::sync::Arc;

use postretro_render_cpu::sh_residency::ClusterStorage;

use super::super::allocator::{FirstFitRanges, SparsePool};
use super::super::node_index::{NodeIndex, NodeSlots};
use super::super::pool_demand::{
    DemandTables, PlaceMirrors, PoolDemand, PoolPlacement, mandatory_demand_of, place_on,
    undo_placed,
};
use super::super::storage_refs::StorageRefs;
use super::super::{ShResidencyDrainError, ShResidencyState};

/// What a growth is sized from: the asking install's demand, the mandatory
/// set it grows to, and shares of the held pool's mirrors. None of them may
/// change while the job holds its shares: that is the sizing hold.
pub(in crate::render::sh_streaming) struct SizingJob {
    cluster_storage: Arc<Vec<ClusterStorage>>,
    node_index: Arc<NodeIndex>,
    source_metadata: Arc<postretro_level_loader::ShStreamSourceMetadata>,
    node_slots: Arc<NodeSlots>,
    storage_refs: Arc<StorageRefs>,
    dense_slots: Arc<FirstFitRanges>,
    sparse_pools: Arc<BTreeMap<u32, SparsePool>>,
    demand: PoolDemand,
    mandatory: Vec<u32>,
}

/// A growth's size: each pool's address high-water once the asking demand
/// places (`needed`, what it cannot go without), and once the mandatory set
/// would (`wanted`).
#[derive(Debug, Clone)]
pub(in crate::render::sh_streaming) struct GrowthSize {
    pub(in crate::render::sh_streaming) needed: PoolPlacement,
    pub(in crate::render::sh_streaming) wanted: PoolPlacement,
    /// The thread that sized it (tests).
    #[cfg(test)]
    pub(in crate::render::sh_streaming) sized_on: Option<String>,
}

impl SizingJob {
    /// Size it: one placement of the demand and one of the mandatory union,
    /// each on scratch copies of the allocators, so the shared mirrors stay
    /// untouched. On the stream thread; the copies grow with the pool there,
    /// never on the frame thread.
    pub(in crate::render::sh_streaming) fn size(self) -> Result<GrowthSize, ShResidencyDrainError> {
        let mut dense_slots = (*self.dense_slots).clone();
        let mut sparse_pools = (*self.sparse_pools).clone();
        let mut undo = Vec::new();
        let mut place = |demand: &PoolDemand| {
            let placed = place_on(
                PlaceMirrors {
                    node_slots: &self.node_slots,
                    storage_refs: &self.storage_refs,
                    dense_slots: &mut dense_slots,
                    sparse_pools: &mut sparse_pools,
                },
                demand,
                &mut undo,
            );
            undo_placed(&mut dense_slots, &mut sparse_pools, &mut undo);
            placed
        };
        let needed = place(&self.demand)?;
        let union = mandatory_demand_of(
            DemandTables {
                cluster_storage: &self.cluster_storage,
                node_index: &self.node_index,
                source_metadata: &self.source_metadata,
            },
            &self.mandatory,
        )?;
        let wanted = place(&union)?;
        Ok(GrowthSize {
            needed,
            wanted,
            #[cfg(test)]
            sized_on: std::thread::current().name().map(str::to_owned),
        })
    }
}

impl ShResidencyState {
    /// The job sizing a growth for `demand` against the held pool: shares
    /// of every mirror it reads, a pointer copy each, and the demand and
    /// mandatory set it was asked with, counted in records.
    pub(in crate::render::sh_streaming) fn sizing_job(
        &self,
        demand: PoolDemand,
        mandatory: Vec<u32>,
    ) -> SizingJob {
        SizingJob {
            cluster_storage: Arc::clone(&self.cluster_storage),
            node_index: Arc::clone(&self.node_index),
            source_metadata: Arc::clone(&self.source_metadata),
            node_slots: self.node_slots.share(),
            storage_refs: self.storage_refs.share(),
            dense_slots: self.dense_slots.share(),
            sparse_pools: self.sparse_pools.share(),
            demand,
            mandatory,
        }
    }

    /// Today's size, on the frame thread: the synchronous growth's and the
    /// reference the stream thread's is tested against.
    pub(in crate::render::sh_streaming) fn size_growth_here(
        &mut self,
        demand: &PoolDemand,
        mandatory: &[u32],
    ) -> Result<GrowthSize, ShResidencyDrainError> {
        let needed = self.place(demand)?;
        let union = self.mandatory_demand(mandatory)?;
        let wanted = self.place(&union)?;
        #[cfg(test)]
        {
            self.growth.frame_sizings += 1;
        }
        Ok(GrowthSize {
            needed,
            wanted,
            #[cfg(test)]
            sized_on: std::thread::current().name().map(str::to_owned),
        })
    }
}
