// The lightmap stream's jobs: one drain's repack moves, pair uploads and table writes as a batch, and one slice of a pool's size change.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_format::lightmap::LightmapBlockPayload;
use postretro_render_cpu::lightmap_pool::{
    BLOCK_TABLE_ENTRY_BYTES, BlockUpload, GenerationCopy, GrowthSlice, PerPool, PoolCopy, PoolKind,
    TableWrite,
};

use super::super::pool::{PoolFormat, block_region_writes};
use super::textures::PoolTextures;
use crate::render::stream_thread::{BuiltBatch, PayloadHold, StreamJob};
use crate::render::{GpuBuffer, StagedUploads};

/// A drain's plan as plain data and shared handles, staged and recorded on
/// the stream thread in the plan's own order: moves, uploads, table writes.
pub(super) struct PlanJob {
    pub(super) format: PoolFormat,
    pub(super) copies: PerPool<Vec<PoolCopy>>,
    pub(super) uploads: Vec<(BlockUpload, LightmapBlockPayload)>,
    /// The uploads' payload bytes in all.
    pub(super) payload_bytes: usize,
    pub(super) table_writes: Vec<TableWrite>,
    /// A reset's old entries cleared this drain, in clear order: written
    /// before `table_writes`, which win for one index.
    pub(super) clears: Vec<TableWrite>,
    /// The level's count of table write runs, added to as this builds.
    pub(super) runs: Arc<AtomicU64>,
    /// Each pool's live generation.
    pub(super) live: PerPool<Option<PoolTextures>>,
    pub(super) table: GpuBuffer,
    /// The payloads' bytes on the memory ledger until they drop.
    pub(super) _held: PayloadHold,
}

impl StreamJob for PlanJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        let entries = self.table_writes.len() + self.clears.len();
        let reserve = self.payload_bytes + entries * BLOCK_TABLE_ENTRY_BYTES;
        let mut uploads = StagedUploads::from_scratch(scratch, reserve);
        let live = |kind: PoolKind| {
            self.live[kind]
                .as_ref()
                .ok_or_else(|| format!("the {} pool has no generation", kind.name()))
        };
        for kind in PoolKind::ALL {
            for &copy in &self.copies[kind] {
                live(kind)?.stage_block_copy(&mut uploads, self.format, copy);
            }
        }
        // After the moves: a new block may land where a moved one was.
        for (upload, payload) in &self.uploads {
            let writes = block_region_writes(
                self.format,
                upload.placement,
                upload.planes,
                (upload.width, upload.height),
                upload.plane_extents,
                payload,
            );
            for write in writes {
                uploads
                    .write_texture(
                        live(write.plane.pool())?.plane(write.plane),
                        write.origin,
                        write.data,
                        write.bytes_per_row,
                        write.rows,
                        write.extent,
                    )
                    .map_err(|error| format!("lightmap block {}: {error:?}", upload.block))?;
            }
        }
        // Whole entries, both words in each: a block evicted and its places
        // re-tenanted in one drain never shows a lightmap word beside a stale
        // mask word. Contiguous entries write as one run.
        let writes = merged_table_writes(self.clears, &self.table_writes);
        stage_table_writes(&mut uploads, &self.table, &writes, &self.runs)?;
        Ok(BuiltBatch {
            uploads,
            return_scratch: false,
        })
    }
}

/// A slice of live layers into a growing generation: a batch of its own, so
/// a reset that drops the generation drops the copies unsubmitted.
pub(super) struct GrowthJob {
    pub(super) slice: GrowthSlice,
    pub(super) live: PoolTextures,
    pub(super) next: PoolTextures,
}

impl StreamJob for GrowthJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        let mut uploads = StagedUploads::from_scratch(scratch, 0);
        self.live
            .stage_layers_into(&mut uploads, &self.next, self.slice.first, self.slice.count);
        Ok(BuiltBatch {
            uploads,
            return_scratch: false,
        })
    }
}

/// A slice of blocks into a shrinking pool's next generation, with their
/// entries in the second table: a batch of its own, as a growth's slice is.
/// The live table and textures are only read.
pub(super) struct ShrinkJob {
    pub(super) format: PoolFormat,
    pub(super) copies: Vec<GenerationCopy>,
    /// In the order the blocks were laid out.
    pub(super) entries: Vec<TableWrite>,
    pub(super) runs: Arc<AtomicU64>,
    pub(super) live: PoolTextures,
    pub(super) next: PoolTextures,
    pub(super) next_table: GpuBuffer,
}

impl StreamJob for ShrinkJob {
    fn build(mut self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        let reserve = self.entries.len() * BLOCK_TABLE_ENTRY_BYTES;
        let mut uploads = StagedUploads::from_scratch(scratch, reserve);
        for &copy in &self.copies {
            self.live
                .stage_block_into(&mut uploads, self.format, &self.next, copy);
        }
        self.entries.sort_unstable_by_key(|write| write.index);
        stage_table_writes(&mut uploads, &self.next_table, &self.entries, &self.runs)?;
        Ok(BuiltBatch {
            uploads,
            return_scratch: false,
        })
    }
}

/// Stage `writes`, sorted by index, into `table`: one buffer write a run of
/// contiguous entries, counted in `runs`.
fn stage_table_writes(
    uploads: &mut StagedUploads,
    table: &GpuBuffer,
    writes: &[TableWrite],
    runs: &AtomicU64,
) -> Result<(), String> {
    for run in table_runs(writes) {
        runs.fetch_add(1, Ordering::Relaxed);
        let first = run[0].index;
        let mut bytes = Vec::with_capacity(run.len() * BLOCK_TABLE_ENTRY_BYTES);
        for write in run {
            bytes.extend_from_slice(&table_entry_bytes(write));
        }
        let offset = u64::from(first) * BLOCK_TABLE_ENTRY_BYTES as u64;
        uploads
            .write_buffer(table, offset, &bytes)
            .map_err(|error| format!("lightmap table entries from {first}: {error:?}"))?;
    }
    Ok(())
}

/// A drain's clears and table writes as one list sorted by index, a table
/// write winning over a clear of its index. Built on the stream thread.
pub(super) fn merged_table_writes(
    mut clears: Vec<TableWrite>,
    writes: &[TableWrite],
) -> Vec<TableWrite> {
    clears.extend_from_slice(writes);
    // Stable: for one index the clear comes first and the write, after it,
    // is the one kept.
    clears.sort_by_key(|write| write.index);
    let mut merged: Vec<TableWrite> = Vec::with_capacity(clears.len());
    for write in clears {
        match merged.last_mut() {
            Some(last) if last.index == write.index => *last = write,
            _ => merged.push(write),
        }
    }
    merged
}

/// Runs of contiguous indices in a sorted, deduplicated write list: one
/// buffer write each.
pub(super) fn table_runs(writes: &[TableWrite]) -> impl Iterator<Item = &[TableWrite]> {
    writes.chunk_by(|a, b| b.index == a.index + 1)
}

/// A table write's bytes: both words of one entry.
fn table_entry_bytes(write: &TableWrite) -> [u8; BLOCK_TABLE_ENTRY_BYTES] {
    let mut entry = [0u8; BLOCK_TABLE_ENTRY_BYTES];
    for (bytes, word) in entry
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(write.entry.to_words())
    {
        bytes.copy_from_slice(&word.to_ne_bytes());
    }
    entry
}

pub(super) fn payload_bytes(payload: &LightmapBlockPayload) -> usize {
    payload.irradiance.len()
        + payload.direction.len()
        + payload
            .shadowmask
            .as_ref()
            .map_or(0, |[a, b]| a.len() + b.len())
}
