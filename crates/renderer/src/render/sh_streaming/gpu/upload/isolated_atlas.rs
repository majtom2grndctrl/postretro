//! Validating and staging id-50 isolated-atlas tile uploads into the live atlas.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::*;

impl StreamingGpuPools {
    /// Upload only the runs a chunk writes first from an id-50 isolated atlas
    /// block. No decoded cluster body survives this call.
    pub(in crate::render::sh_streaming) fn validate_isolated_tiles(
        &self,
        expected_format: wgpu::TextureFormat,
        block: &[u8],
        local_to_live_slot: &[SlotRun],
    ) -> Result<(), ShResidencyDrainError> {
        self.validate_isolated_tiles_for_capacity(
            expected_format,
            block,
            local_to_live_slot,
            self.shape.slots,
        )
    }

    pub(in crate::render::sh_streaming) fn validate_isolated_tiles_for_capacity(
        &self,
        expected_format: wgpu::TextureFormat,
        block: &[u8],
        local_to_live_slot: &[SlotRun],
        slot_capacity: u32,
    ) -> Result<(), ShResidencyDrainError> {
        if block.len() < 20 {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "isolated atlas upload has no header",
            });
        }
        let format = read_u32(block, 0)?;
        let slots = read_u32(block, 4)?;
        let width = read_u32(block, 8)?;
        let height = read_u32(block, 12)?;
        let layers = read_u32(block, 16)?;
        if texture_format(format)? != expected_format
            || width == 0
            || height == 0
            || layers == 0
            || width % PHYSICAL_TILE_DIMENSION != 0
            || height % PHYSICAL_TILE_DIMENSION != 0
        {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "isolated atlas upload shape or format is invalid",
            });
        }
        let local_tiles_per_row = width / PHYSICAL_TILE_DIMENSION;
        let local_tiles_per_layer = local_tiles_per_row
            .checked_mul(height / PHYSICAL_TILE_DIMENSION)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if slots
            > local_tiles_per_layer
                .checked_mul(layers)
                .ok_or(ShResidencyDrainError::SlotOverflow)?
        {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "isolated atlas slot count exceeds its layout",
            });
        }
        let payload_bytes = match expected_format {
            wgpu::TextureFormat::Bc6hRgbUfloat => width
                .checked_div(4)
                .and_then(|blocks| blocks.checked_mul(height / 4))
                .and_then(|blocks| blocks.checked_mul(layers))
                .and_then(|blocks| blocks.checked_mul(16))
                .map(u64::from),
            wgpu::TextureFormat::Rgba16Float => width
                .checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(layers))
                .and_then(|pixels| pixels.checked_mul(8))
                .map(u64::from),
            _ => None,
        }
        .ok_or(ShResidencyDrainError::SlotOverflow)?;
        let actual_payload = u64::try_from(block.len().saturating_sub(20))
            .map_err(|_| ShResidencyDrainError::SlotOverflow)?;
        if actual_payload < payload_bytes {
            return Err(ShResidencyDrainError::MalformedChunk {
                cluster_id: 0,
                reason: "isolated atlas payload is truncated",
            });
        }
        if local_to_live_slot.iter().any(|run| {
            run.local.checked_add(run.len).is_none_or(|end| end > slots)
                || run
                    .live
                    .checked_add(run.len)
                    .is_none_or(|end| end > slot_capacity)
        }) {
            return Err(ShResidencyDrainError::SlotOverflow);
        }
        Ok(())
    }

    pub(in crate::render::sh_streaming) fn upload_isolated_tiles(
        &self,
        uploads: &mut StagedUploads,
        destination: &wgpu::Texture,
        expected_format: wgpu::TextureFormat,
        block: &[u8],
        local_to_live_slot: &[SlotRun],
    ) -> Result<(), ShResidencyDrainError> {
        self.validate_isolated_tiles(expected_format, block, local_to_live_slot)?;
        let format = read_u32(block, 0)?;
        let width = read_u32(block, 8)?;
        let height = read_u32(block, 12)?;
        debug_assert_eq!(texture_format(format)?, expected_format);
        debug_assert!(width > 0 && height > 0);
        debug_assert_eq!(width % PHYSICAL_TILE_DIMENSION, 0);
        debug_assert_eq!(height % PHYSICAL_TILE_DIMENSION, 0);
        let payload = &block[20..];
        let plan = plan_isolated_uploads(local_to_live_slot, self.shape.tiles_per_row);
        let mut scratch = Vec::new();
        for &span in &plan.spans {
            let target_layer = span.live_slot / self.shape.tiles_per_layer;
            let target_in_layer = span.live_slot % self.shape.tiles_per_layer;
            let target_x = (target_in_layer % self.shape.tiles_per_row) * PHYSICAL_TILE_DIMENSION;
            let target_y = (target_in_layer / self.shape.tiles_per_row) * PHYSICAL_TILE_DIMENSION;
            let bytes_per_row = pack_isolated_upload_span(
                payload,
                expected_format,
                width,
                height,
                &plan,
                span,
                &mut scratch,
            )?;
            uploads.write_texture(
                destination,
                wgpu::Origin3d {
                    x: target_x,
                    y: target_y,
                    z: target_layer,
                },
                &scratch,
                bytes_per_row,
                if expected_format == wgpu::TextureFormat::Bc6hRgbUfloat {
                    2
                } else {
                    8
                },
                wgpu::Extent3d {
                    width: PHYSICAL_TILE_DIMENSION * span.tiles,
                    height: PHYSICAL_TILE_DIMENSION,
                    depth_or_array_layers: 1,
                },
            )?;
        }
        Ok(())
    }
}
