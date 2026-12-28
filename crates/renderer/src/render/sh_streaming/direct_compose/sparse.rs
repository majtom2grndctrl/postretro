//! Existing-binding sparse pools for streamed direct composition.

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice};
use postretro_level_loader::ShStreamBaseMetadata;
use postretro_render_cpu::sh_compose::{ComposeGridParams, DYNAMIC_COMPOSE_GRID_DIMS_SIZE};

use super::super::gpu::{
    BufferWrite, StagedUploads, coalesce_buffer_writes, stage_buffer_writes,
    validate_storage_buffer_size, would_close_record,
};
use super::super::{
    AtlasShape, ShResidencyDrainError, SparseComposeLayout, buffer_with_zeroes, checked_cell_count,
    u32_bytes,
};

/// One row after the residency allocator has assigned its entry and f16 ranges.
#[derive(Debug)]
pub(in super::super) struct DirectSparseRowUpload<'a> {
    pub(in super::super) row: u32,
    pub(in super::super) entry_start: u32,
    pub(in super::super) entry_end: u32,
    /// Row starts are word-aligned; entries may still have odd f16 offsets.
    pub(in super::super) tile_f16_start: u32,
    /// The row header's counts: what placement's checks read. A header row
    /// carries no `lights` or `tile_f16`; the build's parsed row does.
    pub(in super::super) entry_count: u32,
    pub(in super::super) tile_f16_count: u32,
    pub(in super::super) lights: &'a [u32],
    pub(in super::super) entry_tile_f16_offsets: Vec<u32>,
    pub(in super::super) tile_f16: &'a [u16],
}

/// A row's allocation as placement checks it: its header's counts and the
/// ranges the allocator gave it. Its entries' tile offsets are absent: the
/// header reader proved them canonical (`SparseHeaderReader`), so they start
/// at the row's first tile, never fall and end inside its tiles.
#[derive(Debug, Clone, Copy)]
pub(in super::super) struct DirectRowPlacement {
    pub(in super::super) row: u32,
    pub(in super::super) entry_start: u32,
    pub(in super::super) entry_end: u32,
    pub(in super::super) tile_f16_start: u32,
    pub(in super::super) entry_count: u32,
    pub(in super::super) tile_f16_count: u32,
}

/// The buffers a direct family's row writes target, taken when an install is
/// sent: the stream thread stages its rows into them.
#[derive(Clone)]
pub(in super::super) struct DirectSparseTargets {
    row_pairs: GpuBuffer,
    lights: GpuBuffer,
    tile_words: GpuBuffer,
    compaction_metadata: GpuBuffer,
    compaction_entry_offset_words: u32,
}

impl From<crate::render::sh_streaming::gpu::SparseFamilyBuffers> for DirectSparseTargets {
    /// A growth's arrived direct backings: an install's second write.
    fn from(family: crate::render::sh_streaming::gpu::SparseFamilyBuffers) -> Self {
        Self {
            row_pairs: family.row_pairs,
            lights: family.lights,
            tile_words: family.tiles,
            compaction_metadata: family.compaction_metadata,
            compaction_entry_offset_words: family.compaction_entry_offset_words,
        }
    }
}

/// Stage `rows`, each checked at its install's placement, into `targets`:
/// per record its tiles, lights and entry offsets, then every row pair among
/// the batch's naming writes, after the data it names. Runs on the stream
/// thread; a parsed body that disagrees with its header fails the build.
pub(in super::super) fn write_direct_sparse_rows(
    uploads: &mut StagedUploads,
    targets: &DirectSparseTargets,
    rows: &[DirectSparseRowUpload<'_>],
) -> Result<(), ShResidencyDrainError> {
    let mut lights = Vec::new();
    let mut offsets = Vec::new();
    // The open record's lights and entry offsets, staged only as it closes.
    let mut pending_bytes = 0u64;
    let mut pairs = Vec::new();
    for row in rows {
        if row.lights.len() != row.entry_count as usize
            || row.tile_f16.len() != row.tile_f16_count as usize
        {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed direct sparse body disagrees with its header",
            });
        }
        if row.entry_count == 0 {
            continue;
        }
        // A record holds whole rows: tiles, lights and entry offsets. The
        // open record's metadata counts before it is staged.
        let metadata_bytes = (row.lights.len() + row.entry_tile_f16_offsets.len()) as u64 * 4;
        let row_bytes = (row.tile_f16.len() as u64).div_ceil(2) * 4 + metadata_bytes;
        if would_close_record(uploads, row_bytes + pending_bytes, 3) {
            stage_direct_row_metadata(uploads, targets, &mut lights, &mut offsets)?;
            pending_bytes = 0;
        }
        pending_bytes += metadata_bytes;
        // Tile payloads stage straight into the batch, ahead of every
        // entry table and CSR pair below.
        uploads.write_buffer_f16(
            &targets.tile_words,
            u64::from(row.tile_f16_start / 2) * 4,
            row.tile_f16,
        )?;
        lights.push(BufferWrite {
            offset: u64::from(row.entry_start) * 4,
            bytes: u32_bytes(row.lights),
        });
        let compaction_byte_offset = targets
            .compaction_entry_offset_words
            .checked_add(row.entry_start)
            .and_then(|offset| offset.checked_mul(4))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        offsets.push(BufferWrite {
            offset: u64::from(compaction_byte_offset),
            bytes: u32_bytes(&row.entry_tile_f16_offsets),
        });
        pairs.push(BufferWrite {
            offset: u64::from(row.row) * 8,
            bytes: u32_bytes(&[row.entry_start, row.entry_end]),
        });
    }
    stage_direct_row_metadata(uploads, targets, &mut lights, &mut offsets)?;
    let pairs = coalesce_buffer_writes(pairs)?;
    // The pairs name the rows: they land last, after the entry/tile data.
    stage_buffer_writes(uploads.naming(), &targets.row_pairs, &pairs)
}

/// Stage the open record's rows' lights and entry offsets and close it.
fn stage_direct_row_metadata(
    uploads: &mut StagedUploads,
    targets: &DirectSparseTargets,
    lights: &mut Vec<BufferWrite>,
    offsets: &mut Vec<BufferWrite>,
) -> Result<(), ShResidencyDrainError> {
    let staged_lights = coalesce_buffer_writes(std::mem::take(lights))?;
    let staged_offsets = coalesce_buffer_writes(std::mem::take(offsets))?;
    stage_buffer_writes(uploads, &targets.lights, &staged_lights)?;
    stage_buffer_writes(uploads, &targets.compaction_metadata, &staged_offsets)?;
    uploads.end_record();
    Ok(())
}

pub(in crate::render::sh_streaming) struct StreamingSparseBuffers {
    row_pairs: GpuBuffer,
    lights: GpuBuffer,
    tile_words: GpuBuffer,
    compaction_metadata: GpuBuffer,
    entry_capacity: u32,
    tile_f16_capacity: u32,
    compaction_entry_offset_words: u32,
    row_count: u32,
    fixed_metadata_bytes: u64,
    active_capacity_bytes: u64,
}

/// The four independently grown storage backings of one direct sparse
/// family. A retirement ticket never retains a bind group, pipeline, dynamic
/// grid, or dense texture through this type.
#[cfg(test)]
impl RetiredDirectSparseResources {
    pub(super) fn family(
        &self,
        compaction_entry_offset_words: u32,
    ) -> crate::render::sh_streaming::gpu::SparseFamilyBuffers {
        crate::render::sh_streaming::gpu::SparseFamilyBuffers {
            row_pairs: self.row_pairs.clone(),
            lights: self.lights.clone(),
            tiles: self.tile_words.clone(),
            compaction_metadata: self.compaction_metadata.clone(),
            compaction_entry_offset_words,
        }
    }
}

pub(super) struct RetiredDirectSparseResources {
    #[allow(dead_code)]
    row_pairs: GpuBuffer,
    #[allow(dead_code)]
    lights: GpuBuffer,
    #[allow(dead_code)]
    tile_words: GpuBuffer,
    #[allow(dead_code)]
    compaction_metadata: GpuBuffer,
    capacity_bytes: u64,
}

impl RetiredDirectSparseResources {
    pub(super) const fn capacity_bytes(&self) -> u64 {
        self.capacity_bytes
    }

    /// Move the generation's rows to the `retiring` lifetime.
    pub(super) fn retire_rows(&self) {
        for buffer in [
            &self.row_pairs,
            &self.lights,
            &self.tile_words,
            &self.compaction_metadata,
        ] {
            buffer.set_lifetime(postretro_memory::Lifetime::Retiring);
        }
    }
}

impl StreamingSparseBuffers {
    /// The entries and f16 tiles its backings hold.
    pub(in crate::render::sh_streaming) fn capacity(&self) -> (u32, u32) {
        (self.entry_capacity, self.tile_f16_capacity)
    }

    /// One direct family's backings: `layout` raised to `sparse_capacity`,
    /// the compaction table's per-cell prefix written at creation. What a
    /// growth's generation creates on the upload thread. Every limit is
    /// checked before the first buffer is created.
    pub(in crate::render::sh_streaming) fn new(
        device: &GpuDevice,
        limits: &wgpu::Limits,
        layout: &SparseComposeLayout,
        sparse_capacity: Option<(u32, u32)>,
    ) -> Result<Self, ShResidencyDrainError> {
        let affinity_dims = layout.affinity_dims;
        let entry_capacity = layout.entry_capacity(sparse_capacity);
        let tile_f16_capacity = layout.tile_f16_capacity(sparse_capacity);
        let cells = checked_cell_count(affinity_dims)?;
        let cells_usize =
            usize::try_from(cells).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        let entry_len =
            usize::try_from(entry_capacity).map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        let mut compaction = Vec::with_capacity(
            cells_usize
                .checked_mul(3)
                .and_then(|count| count.checked_add(entry_len))
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
        );
        for &mask in &layout.valid_probe_masks {
            compaction.push(mask as u32);
            compaction.push((mask >> 32) as u32);
        }
        compaction.extend(layout.cell_levels.iter().copied().map(u32::from));
        compaction.resize(
            compaction
                .len()
                .checked_add(entry_len)
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
            0,
        );
        for (byte_len, reason) in [
            (
                u64::from(cells)
                    .checked_mul(8)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?,
                "streamed direct CSR row-pair table exceeds adapter storage limits",
            ),
            (
                u64::from(entry_capacity)
                    .checked_mul(4)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?,
                "streamed direct entry pool exceeds adapter storage limits",
            ),
            (
                u64::from(tile_f16_capacity.div_ceil(2))
                    .checked_mul(4)
                    .ok_or(ShResidencyDrainError::SlotOverflow)?,
                "streamed direct delta tile pool exceeds adapter storage limits",
            ),
            (
                u64::try_from(compaction.len())
                    .ok()
                    .and_then(|words| words.checked_mul(4))
                    .ok_or(ShResidencyDrainError::SlotOverflow)?,
                "streamed direct compaction table exceeds adapter storage limits",
            ),
        ] {
            validate_storage_buffer_size(limits, byte_len, reason)?;
        }
        let row_pairs = buffer_with_zeroes(
            device,
            "Streamed Direct SH CSR Row Pairs",
            usize::try_from(cells)
                .ok()
                .and_then(|count| count.checked_mul(8))
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
        );
        let lights = buffer_with_zeroes(
            device,
            "Streamed Direct SH Entry Pool",
            entry_len
                .checked_mul(4)
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
        );
        let tile_words = buffer_with_zeroes(
            device,
            "Streamed Direct SH Delta Tile Pool",
            usize::try_from(tile_f16_capacity.div_ceil(2))
                .ok()
                .and_then(|count| count.checked_mul(4))
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
        );
        let compaction_metadata = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Streamed Direct SH Compaction Metadata"),
            contents: &u32_bytes(&compaction),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
        });
        let (fixed_metadata_bytes, active_capacity_bytes) = sparse_ledger_bytes(
            row_pairs.size(),
            lights.size(),
            tile_words.size(),
            compaction_metadata.size(),
            entry_capacity,
            layout.source_present,
        )?;
        Ok(Self {
            row_pairs,
            lights,
            tile_words,
            compaction_metadata,
            entry_capacity,
            tile_f16_capacity,
            compaction_entry_offset_words: cells
                .checked_mul(3)
                .ok_or(ShResidencyDrainError::SlotOverflow)?,
            row_count: cells,
            fixed_metadata_bytes,
            active_capacity_bytes,
        })
    }

    /// The backings a growth slice copies, and an install's or eviction's
    /// second write reaches the arrived generation through.
    pub(in crate::render::sh_streaming) fn family_buffers(
        &self,
    ) -> crate::render::sh_streaming::gpu::SparseFamilyBuffers {
        crate::render::sh_streaming::gpu::SparseFamilyBuffers {
            row_pairs: self.row_pairs.clone(),
            lights: self.lights.clone(),
            tiles: self.tile_words.clone(),
            compaction_metadata: self.compaction_metadata.clone(),
            compaction_entry_offset_words: self.compaction_entry_offset_words,
        }
    }

    pub(super) fn row_pairs(&self) -> &GpuBuffer {
        &self.row_pairs
    }

    pub(super) fn lights(&self) -> &GpuBuffer {
        &self.lights
    }

    pub(super) fn tile_words(&self) -> &GpuBuffer {
        &self.tile_words
    }

    pub(super) fn compaction_metadata(&self) -> &GpuBuffer {
        &self.compaction_metadata
    }

    /// The buffers this family's row writes target.
    pub(super) fn stream_targets(&self) -> DirectSparseTargets {
        DirectSparseTargets {
            row_pairs: self.row_pairs.clone(),
            lights: self.lights.clone(),
            tile_words: self.tile_words.clone(),
            compaction_metadata: self.compaction_metadata.clone(),
            compaction_entry_offset_words: self.compaction_entry_offset_words,
        }
    }

    pub(super) fn validate_rows(
        &self,
        rows: &[DirectRowPlacement],
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        let compaction_words = self
            .compaction_entry_offset_words
            .checked_add(self.entry_capacity)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if u64::from(self.entry_capacity) * 4 > self.lights.size()
            || u64::from(self.tile_f16_capacity.div_ceil(2)) * 4 > self.tile_words.size()
            || u64::from(compaction_words) * 4 > self.compaction_metadata.size()
            || u64::from(self.row_count) * 8 > self.row_pairs.size()
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse row exceeds its GPU pool capacity",
            });
        }
        for row in rows {
            self.validate_row(row, capacity)?;
        }
        Ok(())
    }

    /// The row-pair buffer a clear of `row` writes, once the row is checked.
    pub(super) fn row_pair_target(&self, row: u32) -> Result<&GpuBuffer, ShResidencyDrainError> {
        if row >= self.row_count {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed direct sparse row clear exceeds metadata",
            });
        }
        Ok(&self.row_pairs)
    }

    #[cfg(test)]
    pub(super) fn clear_all_row_pairs(
        &self,
        queue: &crate::render::uploads::UploadQueue,
    ) -> Result<(), ShResidencyDrainError> {
        let byte_len = usize::try_from(self.row_pairs.size())
            .map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        queue.direct_write_buffer(&self.row_pairs, 0, &vec![0; byte_len]);
        Ok(())
    }

    pub(super) fn fixed_metadata_bytes(&self) -> u64 {
        self.fixed_metadata_bytes
    }

    pub(super) fn active_capacity_bytes(&self) -> u64 {
        self.active_capacity_bytes
    }

    /// The tile buffer's share of [`Self::active_capacity_bytes`]: none when
    /// the family's source is absent and its buffers are fixed metadata.
    pub(super) fn active_tile_bytes(&self) -> u64 {
        if self.active_capacity_bytes == 0 {
            0
        } else {
            self.tile_words.size()
        }
    }

    pub(in crate::render::sh_streaming) const fn entry_capacity(&self) -> u32 {
        self.entry_capacity
    }

    pub(in crate::render::sh_streaming) const fn tile_f16_capacity(&self) -> u32 {
        self.tile_f16_capacity
    }

    pub(super) fn retired_sparse_capacity_bytes(&self) -> Result<u64, ShResidencyDrainError> {
        checked_sparse_backing_bytes([
            self.row_pairs.size(),
            self.lights.size(),
            self.tile_words.size(),
            self.compaction_metadata.size(),
        ])
    }

    pub(super) fn into_retired_sparse_resources(self) -> RetiredDirectSparseResources {
        let capacity_bytes = checked_sparse_backing_bytes([
            self.row_pairs.size(),
            self.lights.size(),
            self.tile_words.size(),
            self.compaction_metadata.size(),
        ])
        .expect("validated direct sparse retirement buffers must fit u64");
        RetiredDirectSparseResources {
            row_pairs: self.row_pairs,
            lights: self.lights,
            tile_words: self.tile_words,
            compaction_metadata: self.compaction_metadata,
            capacity_bytes,
        }
    }

    pub(super) fn copy_retained_to(&self, destination: &Self, encoder: &mut wgpu::CommandEncoder) {
        copy_buffer(encoder, &self.row_pairs, &destination.row_pairs);
        copy_buffer(encoder, &self.lights, &destination.lights);
        copy_buffer(encoder, &self.tile_words, &destination.tile_words);
        copy_buffer(
            encoder,
            &self.compaction_metadata,
            &destination.compaction_metadata,
        );
    }

    fn validate_row(
        &self,
        row: &DirectRowPlacement,
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        if row.row >= self.row_count {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed direct sparse row exceeds metadata",
            });
        }
        // A zero-entry row has no delta; its missing pair stays zero but
        // the caller still includes its row in base copy-through dispatches.
        if row.entry_count == 0 {
            if !is_zero_entry_row(row) {
                return Err(ShResidencyDrainError::MalformedChunk {
                    cluster_id: 0,
                    reason: "streamed direct zero-entry row carries payload",
                });
            }
            return Ok(());
        }
        if row.entry_start == 0
            || row.entry_end <= row.entry_start
            || row.entry_end - row.entry_start != row.entry_count
        {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed direct sparse row entry allocation is inconsistent",
            });
        }
        // A queue write targets whole u32 words. Individual entry starts can
        // be odd, but allocator-owned row data must be even-length/aligned.
        if !is_word_aligned_tile_row(row.tile_f16_start) {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed direct sparse row is not word aligned",
            });
        }
        let tile_end = row
            .tile_f16_start
            .checked_add(row.tile_f16_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if row.entry_end > capacity.0 || tile_end > capacity.1 {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct sparse row exceeds its GPU pool capacity",
            });
        }
        Ok(())
    }
}

/// A header with no entry has no offsets either.
fn is_zero_entry_row(row: &DirectRowPlacement) -> bool {
    row.entry_start == 0 && row.entry_end == 0 && row.tile_f16_count == 0
}

fn is_word_aligned_tile_row(tile_f16_start: u32) -> bool {
    tile_f16_start & 1 == 0
}

/// The grid records and sparse buffers of one direct compose family, sized
/// from the residency plan's `layout` raised to `sparse_capacity`.
pub(super) fn build_grid_and_sparse(
    device: &GpuDevice,
    limits: &wgpu::Limits,
    base: &ShStreamBaseMetadata,
    layout: &SparseComposeLayout,
    shape: AtlasShape,
    label: &'static str,
    sparse_capacity: Option<(u32, u32)>,
) -> Result<(ComposeGridParams, StreamingSparseBuffers, GpuBuffer, u64), ShResidencyDrainError> {
    let affinity_dims = layout.affinity_dims;
    let cells = checked_cell_count(affinity_dims)?;
    let sparse = StreamingSparseBuffers::new(device, limits, layout, sparse_capacity)?;
    let width = shape
        .tiles_per_row
        .checked_mul(8)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let height = shape
        .tiles_per_layer
        .checked_div(shape.tiles_per_row)
        .and_then(|rows| rows.checked_mul(8))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let grid = ComposeGridParams {
        grid_dimensions: base.grid_dimensions,
        atlas_dimensions: [width, height],
        tile_dimension: base.tile_dimension,
        tile_border: base.tile_border,
        atlas_tiles_per_row: shape.tiles_per_row,
        tiles_per_layer: shape.tiles_per_layer,
        atlas_layer_count: shape.layers,
        affinity_dims,
        compact_atlas_tiles_per_row: shape.tiles_per_row,
        compact_atlas_tiles_per_layer: shape.tiles_per_layer,
    };
    let record_size = u64::try_from(DYNAMIC_COMPOSE_GRID_DIMS_SIZE)
        .map_err(|_| ShResidencyDrainError::SlotOverflow)?;
    if record_size > limits.max_uniform_buffer_binding_size {
        return Err(ShResidencyDrainError::GpuCapacity {
            reason: "streamed direct compose gather record exceeds uniform binding limit",
        });
    }
    let alignment = u64::from(limits.min_uniform_buffer_offset_alignment.max(1));
    let stride = record_size
        .checked_add(alignment - 1)
        .and_then(|value| value.checked_div(alignment))
        .and_then(|value| value.checked_mul(alignment))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let chunk_capacity = crate::render::sh_compose_dispatch::gather_chunk_capacity(
        limits.max_compute_workgroups_per_dimension,
    )
    .ok_or(ShResidencyDrainError::GpuCapacity {
        reason: "streamed direct compose gather has zero row capacity",
    })?;
    let chunk_count = cells.max(1).div_ceil(chunk_capacity);
    let grid_capacity = stride
        .checked_mul(u64::from(chunk_count))
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    if grid_capacity > limits.max_buffer_size {
        return Err(ShResidencyDrainError::GpuCapacity {
            reason: "streamed direct dirty compose records exceed adapter buffer limit",
        });
    }
    let grid_buffer = device.new_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: grid_capacity.max(record_size),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    Ok((grid, sparse, grid_buffer, grid_capacity))
}

fn sparse_ledger_bytes(
    row_pair_bytes: u64,
    entry_pool_bytes: u64,
    tile_pool_bytes: u64,
    compaction_bytes: u64,
    entry_capacity: u32,
    source_present: bool,
) -> Result<(u64, u64), ShResidencyDrainError> {
    let compaction_entry_bytes = u64::from(entry_capacity)
        .checked_mul(4)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let compaction_fixed_bytes = compaction_bytes
        .checked_sub(compaction_entry_bytes)
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
    let fixed_prefix = checked_ledger_sum(&[row_pair_bytes, compaction_fixed_bytes])?;
    let active_capacity_bytes = source_present
        .then(|| checked_ledger_sum(&[entry_pool_bytes, tile_pool_bytes, compaction_entry_bytes]))
        .transpose()?
        .unwrap_or(0);
    let fixed_metadata_bytes = if source_present {
        fixed_prefix
    } else {
        checked_ledger_sum(&[
            fixed_prefix,
            entry_pool_bytes,
            tile_pool_bytes,
            compaction_entry_bytes,
        ])?
    };
    Ok((fixed_metadata_bytes, active_capacity_bytes))
}

pub(super) fn checked_ledger_sum(parts: &[u64]) -> Result<u64, ShResidencyDrainError> {
    parts.iter().try_fold(0_u64, |total, &part| {
        total
            .checked_add(part)
            .ok_or(ShResidencyDrainError::SlotOverflow)
    })
}

fn checked_sparse_backing_bytes(buffers: [u64; 4]) -> Result<u64, ShResidencyDrainError> {
    checked_ledger_sum(&buffers)
}

fn copy_buffer(
    encoder: &mut wgpu::CommandEncoder,
    source: &wgpu::Buffer,
    destination: &wgpu::Buffer,
) {
    let size = source.size().min(destination.size());
    if size != 0 {
        encoder.copy_buffer_to_buffer(source, 0, destination, 0, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_entry_offset_keeps_row_upload_word_aligned() {
        let lights = [7];
        let tile_f16 = [1, 2, 3, 4];
        let row = DirectSparseRowUpload {
            row: 4,
            entry_start: 1,
            entry_end: 2,
            tile_f16_start: 8,
            entry_count: 1,
            tile_f16_count: 4,
            lights: &lights,
            entry_tile_f16_offsets: vec![9],
            tile_f16: &tile_f16,
        };
        assert_eq!(row.entry_tile_f16_offsets[0] & 1, 1);
        assert!(is_word_aligned_tile_row(row.tile_f16_start));
        let mut packed = Vec::new();
        super::super::super::gpu::append_f16_words(&mut packed, row.tile_f16);
        assert_eq!(packed, vec![1, 0, 2, 0, 3, 0, 4, 0]);
    }

    #[test]
    fn zero_entry_row_has_no_reachable_payload() {
        let row = DirectRowPlacement {
            row: 4,
            entry_start: 0,
            entry_end: 0,
            tile_f16_start: 0,
            entry_count: 0,
            tile_f16_count: 0,
        };
        assert!(is_zero_entry_row(&row));
        assert!(is_word_aligned_tile_row(row.tile_f16_start));
    }

    #[test]
    fn sparse_ledger_separates_present_active_capacity_from_fixed_metadata() {
        assert_eq!(sparse_ledger_bytes(8, 4, 4, 20, 1, true), Ok((24, 12)));
        assert_eq!(sparse_ledger_bytes(8, 4, 4, 20, 1, false), Ok((36, 0)));
    }

    #[test]
    fn sparse_ledger_rejects_an_impossible_compaction_tail() {
        assert_eq!(
            sparse_ledger_bytes(8, 4, 4, 3, 1, true),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }

    #[test]
    fn checked_ledger_sum_rejects_overflow() {
        assert_eq!(
            checked_ledger_sum(&[u64::MAX, 1]),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }

    #[test]
    fn retired_sparse_backing_counts_only_its_four_storage_buffers() {
        assert_eq!(checked_sparse_backing_bytes([8, 12, 16, 20]), Ok(56));
    }

    #[test]
    fn retired_sparse_backing_rejects_overflow() {
        assert_eq!(
            checked_sparse_backing_bytes([u64::MAX, 1, 0, 0]),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }

    /// A record stages its rows' lights and entry offsets only as it
    /// closes, so the record cap counts them before: no slice of rows passes
    /// the cap, a row smaller than it never standing alone past it.
    #[test]
    fn a_sparse_row_record_counts_its_pending_metadata_under_the_cap() {
        use crate::render::gpu_create::GpuCreate;
        use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
        use crate::render::uploads::SliceBound;
        let Some(GpuCtx { device, .. }) =
            gpu_or_skip("a_sparse_row_record_counts_its_pending_metadata_under_the_cap")
        else {
            return;
        };
        let buffer = |label: &'static str| {
            device.new_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 1 << 20,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let targets = DirectSparseTargets {
            row_pairs: buffer("row pairs"),
            lights: buffer("lights"),
            tile_words: buffer("tiles"),
            compaction_metadata: buffer("compaction"),
            compaction_entry_offset_words: 0,
        };
        // Each row: 512 B of tiles and 1,600 B of lights and offsets, so its
        // metadata is most of it.
        const ENTRIES: u32 = 200;
        const TILES: u32 = 256;
        let lights = vec![7u32; ENTRIES as usize];
        let tiles = vec![1u16; TILES as usize];
        let rows: Vec<DirectSparseRowUpload<'_>> = (0..8u32)
            .map(|row| DirectSparseRowUpload {
                row,
                entry_start: row * ENTRIES,
                entry_end: (row + 1) * ENTRIES,
                tile_f16_start: row * TILES,
                entry_count: ENTRIES,
                tile_f16_count: TILES,
                lights: &lights,
                entry_tile_f16_offsets: (0..ENTRIES).collect(),
                tile_f16: &tiles,
            })
            .collect();
        let cap = SliceBound {
            bytes: 4096,
            copies: 512,
        };
        let mut uploads = StagedUploads::from_scratch(Vec::new(), 0);
        uploads.set_record_cap(cap);
        write_direct_sparse_rows(&mut uploads, &targets, &rows).expect("the rows stage");
        let slices = uploads.plan_slices(cap);
        assert!(slices.len() > 2, "the rows span records: {}", slices.len());
        for slice in &slices {
            let (bytes, _) = uploads.slice_size(slice);
            assert!(
                bytes <= cap.bytes,
                "{bytes} bytes in records {:?}",
                slice.records
            );
        }
    }
}
