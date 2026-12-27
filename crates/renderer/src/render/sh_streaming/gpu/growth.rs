//! Per-family growth and retirement of the streamed SH pools.
//!
//! Dense id-34/id-35 atlases and each sparse CSR family own independent
//! active-plus-one-retiring lifetimes. A growth either runs whole in one
//! drain (capture's synchronous path, `whole.rs`), or lands in slices
//! across drains on the stream thread and the upload thread. A shrink first
//! moves live records below its new size inside the live generation
//! (`move_job.rs`), then lands as a growth does.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

mod capacity_bytes;
mod first_generation;
mod generation;
mod move_job;
mod retirement;
mod slice_job;
mod spread;
mod step_bytes;
mod swap;
mod whole;

pub(in crate::render::sh_streaming::gpu) use move_job::write_moves;
pub(in crate::render::sh_streaming) use move_job::{
    MoveRequest, MoveScratch, MoveTargets, move_copies, row_move_copies,
};
pub(in crate::render::sh_streaming) use slice_job::{
    GrowthSliceRequest, GrowthSliceTargets, SliceRow, row_copies, slot_region_count,
    write_growth_slice,
};

pub(in crate::render::sh_streaming) use generation::{
    DenseGeneration, GenerationSpec, GrowthPlan, ShGeneration, ZeroItem,
};
pub(in crate::render::sh_streaming) use swap::arm_retirement;

use crate::render::GpuBuffer;

/// One sparse family's four backings, as handles: what a growth slice
/// copies a live row between, and what an install's or eviction's second
/// write reaches the arrived generation through.
#[derive(Clone)]
pub(in crate::render::sh_streaming) struct SparseFamilyBuffers {
    pub(in crate::render::sh_streaming) row_pairs: GpuBuffer,
    pub(in crate::render::sh_streaming) lights: GpuBuffer,
    pub(in crate::render::sh_streaming) tiles: GpuBuffer,
    pub(in crate::render::sh_streaming) compaction_metadata: GpuBuffer,
    /// Where the compaction table's per-entry words start: after its three
    /// words a cell.
    pub(in crate::render::sh_streaming) compaction_entry_offset_words: u32,
}
