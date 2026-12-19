// The lightmap stream's jobs: one drain's repack moves, pair uploads and table writes as a batch, and one growth slice's layer copies.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use postretro_level_format::lightmap::LightmapBlockPayload;
use postretro_render_cpu::lightmap_pool::{
    BLOCK_TABLE_ENTRY_BYTES, BlockUpload, GrowthSlice, PerPool, PoolCopy, PoolKind, TableWrite,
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
    pub(super) table_writes: Vec<TableWrite>,
    /// Each pool's live generation.
    pub(super) live: PerPool<Option<PoolTextures>>,
    pub(super) table: GpuBuffer,
    /// The payloads' bytes on the memory ledger until they drop.
    pub(super) _held: PayloadHold,
}

impl StreamJob for PlanJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        let reserve = self
            .uploads
            .iter()
            .map(|(_, payload)| payload_bytes(payload))
            .sum::<usize>()
            + self.table_writes.len() * BLOCK_TABLE_ENTRY_BYTES;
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
        // One write per entry, both words in it: a block evicted and its
        // places re-tenanted in one drain never shows a lightmap word beside
        // a stale mask word.
        for write in &self.table_writes {
            let offset = u64::from(write.index) * BLOCK_TABLE_ENTRY_BYTES as u64;
            uploads
                .write_buffer(&self.table, offset, &table_entry_bytes(write))
                .map_err(|error| format!("lightmap table entry {}: {error:?}", write.index))?;
        }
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
