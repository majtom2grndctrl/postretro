//! What a generation of a given shape and sparse backing allocates.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::super::*;

impl StreamingGpuPools {
    pub(in crate::render::sh_streaming::gpu) fn active_capacity_for(
        &self,
        shape: AtlasShape,
        indirect_active: u64,
        direct_active: u64,
    ) -> Result<u64, ShResidencyDrainError> {
        let extent = shape.extent();
        let mut bytes = texture_bytes(self.base_format, extent)
            .checked_add(texture_bytes(wgpu::TextureFormat::Rgba16Float, extent))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        if let Some(format) = self.direct_format {
            bytes = bytes
                .checked_add(texture_bytes(format, extent))
                .ok_or(ShResidencyDrainError::SlotOverflow)?;
        }
        bytes = self
            .direct_pools()
            .composed_bytes(extent)
            .and_then(|pools| bytes.checked_add(pools))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        bytes = bytes
            .checked_add(indirect_active)
            .and_then(|bytes| bytes.checked_add(direct_active))
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        Ok(bytes)
    }

    /// This generation's direct pools: the live counterpart of
    /// [`DenseTextures::direct_pools`].
    pub(in crate::render::sh_streaming::gpu) fn direct_pools(&self) -> DirectPools<'_> {
        DirectPools {
            base_view: self.direct_base_view.as_ref(),
            promotion_free: self.direct_atlas.as_ref(),
            handoff: self.direct_handoff.as_ref(),
            intermediate: self.direct_intermediate.as_ref(),
        }
    }
}
