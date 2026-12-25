//! Runtime, upload, and retirement helpers for the streamed indirect carrier.

use super::*;
use crate::render::GpuDevice;

use crate::render::sh_compose_dispatch::build_dynamic_compose_grid_upload_for_rows_into;

impl StreamingIndirectCompose {
    #[cfg(test)]
    pub(in crate::render::sh_streaming::gpu) fn affinity_lights_for_test(
        &self,
    ) -> &crate::render::GpuBuffer {
        &self.affinity_lights
    }

    #[cfg(test)]
    pub(in crate::render::sh_streaming::gpu) fn undersize_compaction_for_test(
        &mut self,
        device: &GpuDevice,
    ) {
        self.compaction_metadata = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Broken post-growth SH compaction contract"),
            size: 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
    }

    /// Dense growth changes only the sampled/storage atlas views and the
    /// compact atlas geometry. The renderer-owned CSR backing remains live
    /// in this family; rebuilding it here would transiently duplicate every
    /// resident id-27 row during an unrelated atlas expansion.
    pub(in crate::render::sh_streaming::gpu) fn rebind_dense(
        &mut self,
        device: &GpuDevice,
        shape: AtlasShape,
        base_view: &wgpu::TextureView,
        total_storage_view: &wgpu::TextureView,
        compose_indirection: &wgpu::Buffer,
        sh: &ShVolumeResources,
    ) {
        self.grid.atlas_dimensions = [shape.extent().width, shape.extent().height];
        self.grid.atlas_tiles_per_row = shape.tiles_per_row;
        self.grid.tiles_per_layer = shape.tiles_per_layer;
        self.grid.atlas_layer_count = shape.layers;
        self.grid.compact_atlas_tiles_per_row = shape.tiles_per_row;
        self.grid.compact_atlas_tiles_per_layer = shape.tiles_per_layer;
        let replacement = Self::build_bind_group(
            device,
            &self.bind_group_layout,
            base_view,
            total_storage_view,
            &self.sampler,
            &self.grid_buffer,
            &self.origin_buffer,
            &self.delta_subblocks,
            &self.affinity_offsets,
            &sh.animation.descriptors,
            &sh.animation.anim_samples,
            &self.affinity_lights,
            sh.mover_channel.bounce_buffer(),
            compose_indirection,
            &self.compaction_metadata,
        );
        self.bind_group = replacement;
    }

    /// While a dense growth spreads, bind this pass to the arrived
    /// generation's atlases as well: compose then writes both.
    pub(in crate::render::sh_streaming::gpu) fn set_spread_dense(
        &mut self,
        device: &GpuDevice,
        base_view: &wgpu::TextureView,
        total_storage_view: &wgpu::TextureView,
        compose_indirection: &wgpu::Buffer,
        sh: &ShVolumeResources,
    ) {
        self.spread_bind_group = Some(Self::build_bind_group(
            device,
            &self.bind_group_layout,
            base_view,
            total_storage_view,
            &self.sampler,
            &self.grid_buffer,
            &self.origin_buffer,
            &self.delta_subblocks,
            &self.affinity_offsets,
            &sh.animation.descriptors,
            &sh.animation.anim_samples,
            &self.affinity_lights,
            sh.mover_channel.bounce_buffer(),
            compose_indirection,
            &self.compaction_metadata,
        ));
    }

    /// The spread is over: compose writes the live generation alone.
    pub(in crate::render::sh_streaming::gpu) fn clear_spread(&mut self) {
        self.spread_bind_group = None;
    }

    /// Move a growth's sparse backings in, handing back the displaced ones
    /// to retire. The caller rebinds (`rebind_dense`) before the next
    /// dispatch.
    pub(in crate::render::sh_streaming::gpu) fn replace_sparse(
        &mut self,
        replacement: super::IndirectSparseBuffers,
    ) -> RetiredIndirectSparseResources {
        let capacity_bytes = checked_indirect_sparse_backing_bytes([
            self.affinity_offsets.size(),
            self.affinity_lights.size(),
            self.delta_subblocks.size(),
            self.compaction_metadata.size(),
        ])
        .expect("validated indirect sparse retirement buffers must fit u64");
        self.entry_capacity = replacement.entry_capacity;
        self.tile_f16_capacity = replacement.tile_f16_capacity;
        RetiredIndirectSparseResources {
            affinity_offsets: std::mem::replace(
                &mut self.affinity_offsets,
                replacement.affinity_offsets,
            ),
            affinity_lights: std::mem::replace(
                &mut self.affinity_lights,
                replacement.affinity_lights,
            ),
            delta_subblocks: std::mem::replace(
                &mut self.delta_subblocks,
                replacement.delta_subblocks,
            ),
            compaction_metadata: std::mem::replace(
                &mut self.compaction_metadata,
                replacement.compaction_metadata,
            ),
            capacity_bytes,
        }
    }

    /// The live backings a growth slice copies from, and an install's or
    /// eviction's second write goes to the arrived generation through.
    pub(in crate::render::sh_streaming::gpu) fn sparse_family_buffers(
        &self,
    ) -> super::super::growth::SparseFamilyBuffers {
        super::super::growth::SparseFamilyBuffers {
            row_pairs: self.affinity_offsets.clone(),
            lights: self.affinity_lights.clone(),
            tiles: self.delta_subblocks.clone(),
            compaction_metadata: self.compaction_metadata.clone(),
            compaction_entry_offset_words: checked_cell_count(self.grid.affinity_dims)
                .ok()
                .and_then(|cells| cells.checked_mul(3))
                .expect("validated streamed affinity dimensions fit the compaction prefix"),
        }
    }

    /// Validate planned addresses against the capacity growth must provide.
    /// Existing buffers must still back their declared current capacity.
    /// The entries' tile offsets are not checked here: the header reader
    /// proved them canonical (`SparseHeaderReader`).
    pub(in crate::render::sh_streaming::gpu) fn validate_sparse_row_for_capacity(
        &self,
        entry_start: u32,
        tile_f16_start: u32,
        row: SparseRowHeader,
        capacity: (u32, u32),
    ) -> Result<(), ShResidencyDrainError> {
        if u64::from(self.entry_capacity) * 4 > self.affinity_lights.size()
            || u64::from(self.tile_f16_capacity.div_ceil(2)) * 4 > self.delta_subblocks.size()
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed indirect sparse pool needs growth",
            });
        }
        let cell_count = checked_cell_count(self.grid.affinity_dims)?;
        let current_compaction_words = cell_count
            .checked_mul(3)
            .and_then(|base| base.checked_add(self.entry_capacity))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if u64::from(current_compaction_words) * 4 > self.compaction_metadata.size() {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed indirect compaction metadata needs growth",
            });
        }
        let entry_end = entry_start
            .checked_add(row.entry_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let tile_end = tile_f16_start
            .checked_add(row.tile_f16_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if entry_end > capacity.0 || tile_end > capacity.1 {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed indirect sparse pool needs growth",
            });
        }
        if !tile_f16_start.is_multiple_of(2) {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed sparse tile allocation is not word aligned",
            });
        }
        let entry_offset_base = cell_count
            .checked_mul(3)
            .and_then(|base| base.checked_add(entry_start))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let compaction_end = entry_offset_base
            .checked_add(row.entry_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let compaction_capacity = cell_count
            .checked_mul(3)
            .and_then(|base| base.checked_add(capacity.0))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if compaction_end > compaction_capacity {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed indirect compaction metadata needs growth",
            });
        }
        let pair_offset = u64::from(row.row)
            .checked_mul(8)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if pair_offset
            .checked_add(8)
            .is_none_or(|end| end > self.affinity_offsets.size())
        {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed indirect sparse row exceeds metadata",
            });
        }
        Ok(())
    }

    /// The buffers this family's row writes target, for an install's
    /// stream-thread build.
    pub(in crate::render::sh_streaming::gpu) fn sparse_targets(
        &self,
    ) -> Result<IndirectSparseTargets, ShResidencyDrainError> {
        Ok(IndirectSparseTargets {
            tiles: self.delta_subblocks.clone(),
            lights: self.affinity_lights.clone(),
            compaction_metadata: self.compaction_metadata.clone(),
            row_pairs: self.affinity_offsets.clone(),
            cell_count: checked_cell_count(self.grid.affinity_dims)?,
        })
    }

    pub(in crate::render::sh_streaming::gpu) fn dispatch<'a>(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        uniform_bind_group: &wgpu::BindGroup,
        rows: &[u32],
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'a>>,
    ) -> Result<usize, ShResidencyDrainError> {
        build_dynamic_compose_grid_upload_for_rows_into(
            &mut self.grid_upload,
            self.grid,
            STREAMED_SH_PHYSICAL_TILE_STRIDE,
            rows,
            self.max_workgroups_x,
            self.dynamic_alignment,
            self.max_buffer_size,
        )
        .ok_or(ShResidencyDrainError::GpuCapacity {
            reason: "streamed dirty compose range exceeds adapter limits",
        })?;
        let upload = &self.grid_upload;
        if upload.dispatches.is_empty() {
            return Ok(0);
        }
        if u64::try_from(upload.bytes.len()).map_err(|_| ShResidencyDrainError::SlotOverflow)?
            > self.grid_capacity
        {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed dirty compose record count exceeds pool capacity",
            });
        }
        queue.write_buffer(&self.grid_buffer, 0, &upload.bytes);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Streamed SH Compose"),
            timestamp_writes,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, uniform_bind_group, &[]);
        // A spread's generation after the live one: the same rows, the same
        // records (growth keeps every slot's address), its own atlases.
        for bind_group in std::iter::once(&self.bind_group).chain(&self.spread_bind_group) {
            for dispatch in &upload.dispatches {
                pass.set_bind_group(1, bind_group, &[dispatch.dynamic_offset]);
                pass.dispatch_workgroups(dispatch.workgroup_count, 1, 1);
            }
        }
        Ok(upload.dispatches.len())
    }

    /// The row-pair buffer a clear of `row` writes, once the row is checked.
    pub(in crate::render::sh_streaming::gpu) fn row_pair_target(
        &self,
        row: u32,
    ) -> Result<&GpuBuffer, ShResidencyDrainError> {
        let offset = u64::from(row)
            .checked_mul(8)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if offset
            .checked_add(8)
            .is_none_or(|end| end > self.affinity_offsets.size())
        {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        Ok(&self.affinity_offsets)
    }

    #[cfg(test)]
    pub(in crate::render::sh_streaming::gpu) fn clear_all_row_pairs(
        &self,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        let zeroes = vec![0; usize::try_from(self.affinity_offsets.size()).unwrap_or(0)];
        if !zeroes.is_empty() {
            queue.direct_write_buffer(&self.affinity_offsets, 0, &zeroes);
        }
    }

    pub(in crate::render::sh_streaming::gpu) fn fixed_metadata_bytes(&self) -> u64 {
        let cell_words = checked_cell_count(self.grid.affinity_dims)
            .and_then(|count| {
                u64::from(count)
                    .checked_mul(3)
                    .ok_or(ShResidencyDrainError::SlotOverflow)
            })
            .expect("validated streamed affinity dimensions must fit fixed metadata");
        let sparse_dummy_bytes = (!self.source_present).then_some(
            self.affinity_lights
                .size()
                .checked_add(self.delta_subblocks.size())
                .and_then(|bytes| {
                    u64::from(self.entry_capacity)
                        .checked_mul(4)
                        .and_then(|entries| bytes.checked_add(entries))
                })
                .expect("validated streamed sparse dummy buffers must fit fixed metadata"),
        );
        [
            self.grid_capacity,
            self.affinity_offsets.size(),
            cell_words
                .checked_mul(4)
                .expect("validated streamed CSR prefix must fit fixed metadata"),
            self.origin_buffer.size(),
            // Id 27's descriptor map rides id 57's bounce table, which the
            // level's ledger rows price.
            sparse_dummy_bytes.unwrap_or(0),
        ]
        .into_iter()
        .try_fold(0u64, u64::checked_add)
        .expect("validated streamed fixed metadata must fit u64")
    }

    pub(in crate::render::sh_streaming::gpu) fn active_pool_bytes(&self) -> u64 {
        if !self.source_present {
            return 0;
        }
        let cell_words = checked_cell_count(self.grid.affinity_dims)
            .and_then(|count| {
                u64::from(count)
                    .checked_mul(3)
                    .ok_or(ShResidencyDrainError::SlotOverflow)
            })
            .expect("validated streamed affinity dimensions must fit active capacity");
        self.affinity_lights
            .size()
            .checked_add(self.delta_subblocks.size())
            .and_then(|bytes| {
                cell_words
                    .checked_mul(4)
                    .and_then(|prefix| self.compaction_metadata.size().checked_sub(prefix))
                    .and_then(|tail| bytes.checked_add(tail))
            })
            .expect("validated streamed active sparse capacity must fit u64")
    }

    /// The delta tile buffer's share of [`Self::active_pool_bytes`].
    pub(in crate::render::sh_streaming::gpu) fn active_tile_bytes(&self) -> u64 {
        if self.source_present {
            self.delta_subblocks.size()
        } else {
            0
        }
    }

    pub(in crate::render::sh_streaming::gpu) fn retired_sparse_capacity_bytes(
        &self,
    ) -> Result<u64, ShResidencyDrainError> {
        checked_indirect_sparse_backing_bytes([
            self.affinity_offsets.size(),
            self.affinity_lights.size(),
            self.delta_subblocks.size(),
            self.compaction_metadata.size(),
        ])
    }

    /// Consume a displaced carrier after its replacement has been published.
    /// Only the independently grown id-27 storage backings survive the
    /// submission fence; all compose state and binding references drop here.
    pub(in crate::render::sh_streaming::gpu) fn into_retired_sparse_resources(
        self,
    ) -> RetiredIndirectSparseResources {
        let capacity_bytes = checked_indirect_sparse_backing_bytes([
            self.affinity_offsets.size(),
            self.affinity_lights.size(),
            self.delta_subblocks.size(),
            self.compaction_metadata.size(),
        ])
        .expect("validated indirect sparse retirement buffers must fit u64");
        RetiredIndirectSparseResources {
            affinity_offsets: self.affinity_offsets,
            affinity_lights: self.affinity_lights,
            delta_subblocks: self.delta_subblocks,
            compaction_metadata: self.compaction_metadata,
            capacity_bytes,
        }
    }

    pub(in crate::render::sh_streaming::gpu) const fn entry_capacity(&self) -> u32 {
        self.entry_capacity
    }

    pub(in crate::render::sh_streaming::gpu) const fn tile_f16_capacity(&self) -> u32 {
        self.tile_f16_capacity
    }

    pub(in crate::render::sh_streaming::gpu) fn has_active_animation(
        &self,
        animation: &crate::render::sh_volume::AnimatedLightBuffers,
    ) -> bool {
        animation.any_active_for_descriptor_indices(&self.animation_descriptor_indices)
    }

    pub(in crate::render::sh_streaming::gpu) fn copy_retained_to(
        &self,
        destination: &Self,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        copy_buffer(
            encoder,
            &self.affinity_offsets,
            &destination.affinity_offsets,
        );
        copy_buffer(encoder, &self.affinity_lights, &destination.affinity_lights);
        copy_buffer(encoder, &self.delta_subblocks, &destination.delta_subblocks);
        copy_buffer(
            encoder,
            &self.compaction_metadata,
            &destination.compaction_metadata,
        );
    }
}

fn checked_indirect_sparse_backing_bytes(buffers: [u64; 4]) -> Result<u64, ShResidencyDrainError> {
    buffers.into_iter().try_fold(0u64, |total, bytes| {
        total
            .checked_add(bytes)
            .ok_or(ShResidencyDrainError::SlotOverflow)
    })
}

/// The buffers an id-27 row's writes target, taken when an install is sent.
#[derive(Clone)]
pub(in crate::render::sh_streaming) struct IndirectSparseTargets {
    tiles: GpuBuffer,
    lights: GpuBuffer,
    compaction_metadata: GpuBuffer,
    row_pairs: GpuBuffer,
    cell_count: u32,
}

impl From<super::super::SparseFamilyBuffers> for IndirectSparseTargets {
    /// A growth's arrived id-27 backings: an install's second write.
    fn from(family: super::super::SparseFamilyBuffers) -> Self {
        Self {
            tiles: family.tiles,
            lights: family.lights,
            compaction_metadata: family.compaction_metadata,
            row_pairs: family.row_pairs,
            cell_count: family.compaction_entry_offset_words / 3,
        }
    }
}

/// Stage id-27 `rows`, each checked at its install's placement, with their
/// parsed bodies (`bodies[i]` is `rows[i]`'s): per record its tiles, lights
/// and entry offsets, then every row pair among the batch's naming writes.
/// Runs on the stream thread; a body that disagrees with its header fails the
/// build.
pub(in crate::render::sh_streaming) fn write_indirect_sparse_rows(
    uploads: &mut StagedUploads,
    targets: &IndirectSparseTargets,
    rows: &[(&SparseInstallPlan, &ParsedSparseRow)],
) -> Result<(), ShResidencyDrainError> {
    let mut lights = Vec::new();
    let mut offsets = Vec::new();
    // The open record's lights and entry offsets, staged only as it closes.
    let mut pending_bytes = 0u64;
    let mut pairs = Vec::new();
    for &(plan, row) in rows {
        if row.lights.len() != row.entry_count as usize
            || row.tile_f16.len() != row.tile_f16_count as usize
            || row.entry_count != plan.header.entry_count
            || row.tile_f16_count != plan.header.tile_f16_count
        {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "streamed indirect sparse body disagrees with its header",
            });
        }
        let entry_start = plan.entries.start;
        let tile_f16_start = plan.tiles.start;
        // A record holds whole rows: tiles, lights and entry offsets. The
        // open record's metadata counts before it is staged.
        let metadata_bytes = (row.lights.len() + row.entry_tile_f16_offsets.len()) as u64 * 4;
        let row_bytes = (row.tile_f16.len() as u64).div_ceil(2) * 4 + metadata_bytes;
        if would_close_record(uploads, row_bytes + pending_bytes, 3) {
            stage_indirect_row_metadata(uploads, targets, &mut lights, &mut offsets)?;
            pending_bytes = 0;
        }
        pending_bytes += metadata_bytes;
        if !row.lights.is_empty() {
            lights.push(BufferWrite {
                offset: u64::from(entry_start) * 4,
                bytes: u32_bytes(&row.lights),
            });
        }
        // Tile payloads stage straight into the batch, ahead of every
        // entry table and CSR pair below.
        uploads.write_buffer_f16(
            &targets.tiles,
            u64::from(tile_f16_start / 2) * 4,
            &row.tile_f16,
        )?;
        let entry_offset_base = targets
            .cell_count
            .checked_mul(3)
            .and_then(|base| base.checked_add(entry_start))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let absolute_offsets: Vec<u32> = row
            .entry_tile_f16_offsets
            .iter()
            .map(|offset| {
                tile_f16_start
                    .checked_add(*offset)
                    .ok_or(ShResidencyDrainError::SlotOverflow)
            })
            .collect::<Result<_, _>>()?;
        if !absolute_offsets.is_empty() {
            offsets.push(BufferWrite {
                offset: u64::from(entry_offset_base) * 4,
                bytes: u32_bytes(&absolute_offsets),
            });
        }
        let entry_end = entry_start
            .checked_add(row.entry_count)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        pairs.push(BufferWrite {
            offset: u64::from(row.row) * 8,
            bytes: u32_bytes(&[entry_start, entry_end]),
        });
    }
    stage_indirect_row_metadata(uploads, targets, &mut lights, &mut offsets)?;
    let pairs = coalesce_buffer_writes(pairs)?;
    // The pairs name the rows: they land last, after the sparse data.
    stage_buffer_writes(uploads.naming(), &targets.row_pairs, &pairs)
}

/// Stage the open record's rows' lights and entry offsets and close it.
fn stage_indirect_row_metadata(
    uploads: &mut StagedUploads,
    targets: &IndirectSparseTargets,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_sparse_backing_uses_only_the_four_storage_buffers() {
        assert_eq!(
            checked_indirect_sparse_backing_bytes([8, 12, 16, 20]),
            Ok(56)
        );
    }

    #[test]
    fn retired_sparse_backing_rejects_overflow() {
        assert_eq!(
            checked_indirect_sparse_backing_bytes([u64::MAX, 1, 0, 0]),
            Err(ShResidencyDrainError::SlotOverflow)
        );
    }
}
