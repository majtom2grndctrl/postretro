// One drain's placement plan: the ordered GPU work and the outcome lists.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_loader::{LightmapPoolReport, LightmapRefusal};

use super::super::{BlockPlacement, BlockTableEntry};
use super::copy_order::CopyOrderStats;

/// Why a resident block was released this drain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvictionReason {
    /// It left every target.
    Untargeted,
    /// A band block evicted, farthest lead first, to make room for a
    /// mandatory or visible pair, or for a band one with no lead, or dropped
    /// by a repack.
    Pressure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedEviction {
    pub block: u32,
    pub reason: EvictionReason,
}

/// A new pool generation: `to_layers + 1` array layers (the last is the
/// spare). Copy layers `0..from_layers` of the old generation at origin zero,
/// then retire the old one until submitted-work-done. `to_layers` reserves
/// the whole targeted mandatory and visible demand with the shared margin, so
/// it can exceed what the drain's own pairs occupy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolGrowth {
    pub from_layers: u32,
    pub to_layers: u32,
}

/// A same-texture rectangle copy between two distinct array layers. Extents
/// are the block's aligned allocation, so every edge stays BC-aligned and
/// divides by the direction texel scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolCopy {
    pub src: BlockPlacement,
    pub dst: BlockPlacement,
    pub width: u32,
    pub height: u32,
}

/// Which repack a drain ran. Downward runs first; compaction is its
/// escalation, so a drain reports at most one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepackKind {
    /// Blocks moved only to the same or a lower layer.
    Downward,
    /// Every block moved to any layer, in the order the copy planner found.
    Compaction(CopyOrderStats),
}

/// A ready pair to upload at its true extents: its lightmap half at
/// `placement`, and each present plane at its own place in the mask pool, at
/// its own extent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockUpload {
    pub block: u32,
    pub placement: BlockPlacement,
    pub planes: [Option<BlockPlacement>; 2],
    pub width: u32,
    pub height: u32,
    /// Plane A's extent, then plane B's.
    pub plane_extents: [(u32, u32); 2],
}

/// Vertex block-table entry `index` (block id + 1) becomes `entry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableWrite {
    pub index: u32,
    pub entry: BlockTableEntry,
}

/// `fail_install` named a block this drain does not upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAPlannedUpload;

/// What one drain asks of one pool. Nothing here reaches the other pool.
#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Default)]
pub struct PoolPlan {
    /// A growth in this drain: create the generation, copy every live layer
    /// into it and make it live. Only a model whose growth does not spread
    /// plans one.
    pub growth: Option<PoolGrowth>,
    /// A spread growth sized in this drain, once per ask: nothing is created
    /// for it until a drain's `growth_request`, this one's perhaps
    /// ([`LightmapPoolModel::permit_growth`]).
    ///
    /// [`LightmapPoolModel::permit_growth`]: super::LightmapPoolModel::permit_growth
    pub growth_sized: Option<PoolGrowth>,
    /// A spread growth asked for: once nothing can fail this drain, the caller
    /// has the generation created and every layer at or past `from_layers`
    /// zeroed, and offers it back ([`LightmapPoolModel::generation_arrived`]).
    ///
    /// [`LightmapPoolModel::generation_arrived`]: super::LightmapPoolModel::generation_arrived
    pub growth_request: Option<PoolGrowth>,
    /// This drain's slice of a spread growth's live layers, recorded after
    /// the drain's repack copies.
    pub growth_slice: Option<super::GrowthSlice>,
    /// Copies of this drain's uploads into the pool's next generation: into a
    /// growing one for each half whose layer a slice was already asked to
    /// copy, into a shrink's for every half once it has arrived. They run
    /// after the uploads, in the job that makes them. Empty while the level is
    /// held to its swap, which uploads nothing.
    pub second_writes: Vec<super::GenerationCopy>,
    /// The grown generation went live: in this drain, or at a landing since
    /// the last one ([`land_slices_later`](super::LightmapPoolModel::land_slices_later)).
    pub generation_live: bool,
    /// That generation is a planned regrow's: no demand outgrew the pool, so
    /// the report names no growth.
    pub regrew: bool,
    /// A from-empty reset dropped the generation asked for, before its swap:
    /// the caller drops it off the frame thread once nothing can fail this
    /// drain.
    pub growth_dropped: bool,
    /// A shrink whose layout fits: once nothing can fail this drain, the
    /// caller has the generation created and zeroed, and a second block table
    /// with no entry resident, and offers both back
    /// ([`LightmapPoolModel::generation_arrived`]).
    ///
    /// [`LightmapPoolModel::generation_arrived`]: super::LightmapPoolModel::generation_arrived
    pub shrink_request: Option<super::PoolShrink>,
    /// The layout asked for came back, and the mandatory and visible residents
    /// do not fit it: the pool stays as it is, and none is asked for again
    /// until demand falls.
    pub shrink_misfit: bool,
    /// The resize asked for could not begin, and waits for nothing: the pool
    /// stays as it is. Said by every drain that finds the ask still refused.
    pub resize_refused: Option<super::ResizeRefusal>,
    /// This drain's slice of a shrink's blocks: its own job, after the drain's.
    pub shrink_slice: Option<super::ShrinkSlice>,
    /// The smaller generation went live, and the second table with it: in this
    /// drain, or at a landing since the last one.
    pub generation_shrunk: bool,
    /// The shrink was dropped before its swap, by a from-empty reset or its
    /// generation given up: the caller drops the generation and the second
    /// table off the frame thread once nothing can fail this drain.
    pub shrink_dropped: bool,
    /// The repack this drain planned, if any. Its copies are `copies`, or,
    /// past [`repack_copies_per_drain`](crate::streaming_gpu_limits::StreamingGpuLimits::repack_copies_per_drain), their
    /// first slice, the rest recorded a slice a drain by later drains whose
    /// `repack` is `None`.
    pub repack: Option<RepackKind>,
    /// A compaction packed the demand but found no copy order through the
    /// spare: no copies, the layout stands, and the drain falls back to the
    /// downward pass, then growth.
    pub compaction_rolled_back: bool,
    pub copies: Vec<PoolCopy>,
    /// A pair was deferred because this pool holds the device's every usable
    /// layer. Later pairs this drain at least that large skipped the victim
    /// walk; smaller ones still walked.
    pub device_limited: bool,
    /// Items that hold reserved room as of this drain and did not before. A
    /// reservation is pool state, not a table entry: nothing here reaches the
    /// GPU. Sorted.
    pub room_reserved: Vec<u32>,
    /// Items that held reserved room and hold none now: their pair landed,
    /// they left targeted demand, or a repack could not seat them. Sorted.
    pub room_returned: Vec<u32>,
}

impl PoolPlan {
    fn clear(&mut self) {
        self.growth = None;
        self.growth_sized = None;
        self.growth_request = None;
        self.growth_slice = None;
        self.second_writes.clear();
        self.generation_live = false;
        self.regrew = false;
        self.growth_dropped = false;
        self.shrink_request = None;
        self.shrink_misfit = false;
        self.resize_refused = None;
        self.shrink_slice = None;
        self.generation_shrunk = false;
        self.shrink_dropped = false;
        self.repack = None;
        self.compaction_rolled_back = false;
        self.copies.clear();
        self.device_limited = false;
        self.room_reserved.clear();
        self.room_returned.clear();
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 4] {
        [
            self.copies.capacity(),
            self.second_writes.capacity(),
            self.room_reserved.capacity(),
            self.room_returned.capacity(),
        ]
    }
}

/// One drain, already applied to the model. The GPU layer executes it in
/// this order. The renderer's stream thread stages and records it, and a
/// later drain submits it, batches in request order; a caller that executes
/// each plan in its own drain submits it there.
///
/// 1. each pool's `growth`: allocate the new generation and copy the live
///    layers.
/// 2. each pool's `copies`: the repack's moves, or this drain's slice of a
///    spread repack's, in order (never within one layer). A repack's order
///    depends on running exactly as listed: a later copy may overwrite an
///    earlier one's source. Each pool's `growth_slice` also runs after them:
///    live layers into its growing generation, which goes live once the
///    slice that swaps is submitted.
/// 3. `uploads`: each pair's texels, after the copies, since a new block may
///    land where a moved one used to be; then each pool's `second_writes`,
///    which copy them into its growing generation in the same job.
/// 4. `table_writes`: only changed entries, one per block whatever moved. A
///    freed block's entry turns non-resident in the same batch that writes
///    texels into its old region. While a pool shrinks, `next_table_writes`
///    go to the second table with them.
/// 5. a `shrink_slice`, a job of its own.
///
/// The outcome lists map onto `LightmapDrainOutcome`: `installed`, `refused`,
/// `deferred` (payloads owned back), `evicted`, and each pool's `room_reserved`
/// and `room_returned`. The renderer reports `installed` as placed, then as
/// installed in the drain that lands it. Once nothing can fail the drain the
/// caller sends each `growth_request` and `shrink_request`, and drops each
/// `growth_dropped` and `shrink_dropped` generation.
#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Default)]
pub struct DrainPlan {
    pub pools: PerPool<PoolPlan>,
    pub uploads: Vec<BlockUpload>,
    pub table_writes: Vec<TableWrite>,
    /// Entries of the second table while a pool shrinks into a generation that
    /// has arrived: the drain's installs, at their second writes, and its
    /// evictions. Sorted. They go to that table even should its swap land
    /// first. The live table's writes go to the one live when the drain
    /// planned.
    pub next_table_writes: Vec<TableWrite>,
    /// Pairs placed, sampleable once this plan is submitted: every upload,
    /// plus any ready pair whose block was already resident (no upload).
    pub installed: Vec<u32>,
    /// Band pairs with no room clear of reserved room, turned away whole, and
    /// pairs no longer targeted.
    pub refused: Vec<LightmapRefusal>,
    /// Pairs deferred whole, a counted miss: any pair while a repack spreads
    /// across drains, from the drain that plans it to the one that records its
    /// last slice; otherwise mandatory or visible pairs that needed growth of
    /// a pool whose generation was still retiring, or a layer past the device
    /// limit. Transient while retiring, and only once demand or pool
    /// fragmentation outgrew the last growth's reserve (a second growth in one
    /// drain lands exactly at need, and the all-resident clamp can remove
    /// headroom); at the device limit it lasts while that pair stays wanted and
    /// the resident set leaves it no room.
    pub deferred: Vec<u32>,
    /// Those of `deferred` that wait for a pool's size change to swap, in a
    /// drain that did not find the level held for it. Sorted.
    pub awaiting_swap: Vec<u32>,
    /// Uploads the GPU layer failed and the model rolled back.
    pub failed: Vec<u32>,
    pub evicted: Vec<PlannedEviction>,
    /// Mandatory and visible pairs the time budget did not reach, in the
    /// order the drain would have placed them. Not deferred: owned back, they
    /// place ahead of newly admitted pairs in a later drain, never offered or
    /// charged again.
    pub cut: Vec<u32>,
    /// Band pairs the time budget did not reach, sorted: released, to be
    /// read again.
    pub band_cut: Vec<u32>,
    /// Old entries a from-empty reset's clearing turned non-resident this
    /// drain, in clear order; the mirror of the GPU table already holds
    /// them. Written before `table_writes`, which win for one index.
    pub clears: Vec<TableWrite>,
    pub report: LightmapPoolReport,
}

impl DrainPlan {
    /// Whether this drain asks the GPU layer for a new pool texture, now or
    /// on its upload thread.
    pub fn allocates_texture(&self) -> bool {
        PoolKind::ALL.iter().any(|&kind| {
            let pool = &self.pools[kind];
            pool.growth.is_some() || pool.growth_request.is_some() || pool.shrink_request.is_some()
        })
    }

    /// Every write the drain makes to the second table while a pool shrinks:
    /// its own, then its slice's.
    pub(super) fn next_writes(&self) -> impl Iterator<Item = &TableWrite> {
        let slices = PoolKind::ALL
            .into_iter()
            .filter_map(|kind| self.pools[kind].shrink_slice.as_ref());
        self.next_table_writes
            .iter()
            .chain(slices.flat_map(|slice| &slice.entries))
    }

    /// Whether `kind` ran a repack this drain.
    pub fn repacked(&self) -> PerPool<bool> {
        PerPool {
            lightmap: self.pools.lightmap.repack.is_some(),
            mask: self.pools.mask.repack.is_some(),
        }
    }

    /// Whether `kind`'s grown generation went live this drain, or at a
    /// landing since the last: a growth in one drain, or a spread growth's
    /// swap.
    pub fn grew(&self) -> PerPool<bool> {
        PerPool::from_fn(|kind| {
            let pool = &self.pools[kind];
            pool.growth.is_some() || pool.generation_live
        })
    }

    /// Every table write the drain asks for, as the GPU applies them: a
    /// reset's clears, then the writes, which win for one index; sorted.
    #[cfg(test)]
    pub(super) fn writes(&self) -> Vec<TableWrite> {
        let mut writes: Vec<TableWrite> = self
            .clears
            .iter()
            .filter(|clear| {
                self.table_writes
                    .binary_search_by_key(&clear.index, |w| w.index)
                    .is_err()
            })
            .chain(&self.table_writes)
            .copied()
            .collect();
        writes.sort_unstable_by_key(|write| write.index);
        writes
    }

    /// Whether `block`'s pair goes back to the controller owned: deferred,
    /// or cut by the time budget. Work: a search of each list.
    pub fn owned_back(&self, block: u32) -> bool {
        self.deferred.binary_search(&block).is_ok() || self.cut.contains(&block)
    }

    pub(super) fn clear(&mut self) {
        self.cut.clear();
        self.band_cut.clear();
        self.clears.clear();
        self.pools.lightmap.clear();
        self.pools.mask.clear();
        self.uploads.clear();
        self.table_writes.clear();
        self.next_table_writes.clear();
        self.installed.clear();
        self.refused.clear();
        self.deferred.clear();
        self.awaiting_swap.clear();
        self.failed.clear();
        self.evicted.clear();
        self.report = LightmapPoolReport::default();
    }
}
