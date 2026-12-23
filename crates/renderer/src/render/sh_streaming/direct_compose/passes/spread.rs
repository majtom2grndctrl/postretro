// A dense growth's spread in the direct passes: each bound to the arrived generation as well, and a sparse growth's backings moved in at its swap.
// See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::super::{
    RetiredDirectSparsePass, StreamingDirectCompose, StreamingDirectViews,
    unsupported_sparse_section,
};
use super::*;
use crate::render::GpuDevice;

impl StreamingPromotionPass {
    /// Bind this pass to the arrived generation's atlases as well: compose
    /// then writes both, over the same rows.
    pub(in crate::render::sh_streaming::direct_compose) fn set_spread_dense(
        &mut self,
        device: &GpuDevice,
        base_view: &wgpu::TextureView,
        outputs: PromotionOutputs<'_>,
        selection_weights: &wgpu::Buffer,
        compose_indirection: &wgpu::Buffer,
    ) {
        self.spread_bind_group = Some(Self::build_bind_group(
            device,
            &self.bind_group_layout,
            base_view,
            &outputs,
            &self.sampler,
            &self.grid_buffer,
            &self.sparse,
            selection_weights,
            &self.debug_override,
            &self.light_term_mask,
            compose_indirection,
            &self.mover_channel,
        ));
    }

    pub(in crate::render::sh_streaming::direct_compose) fn clear_spread(&mut self) {
        self.spread_bind_group = None;
    }

    /// Move a growth's id-41 backings in, handing back the displaced ones to
    /// retire. The caller rebinds before the next dispatch.
    pub(in crate::render::sh_streaming::direct_compose) fn replace_sparse(
        &mut self,
        replacement: StreamingSparseBuffers,
    ) -> RetiredDirectSparseResources {
        self.active_capacity_bytes = replacement.active_capacity_bytes();
        std::mem::replace(&mut self.sparse, replacement).into_retired_sparse_resources()
    }

    pub(in crate::render::sh_streaming::direct_compose) fn family_buffers(
        &self,
    ) -> crate::render::sh_streaming::gpu::SparseFamilyBuffers {
        self.sparse.family_buffers()
    }
}

impl StreamingAnimatedPass {
    /// Bind this pass to the arrived generation's atlases as well.
    pub(in crate::render::sh_streaming::direct_compose) fn set_spread_dense(
        &mut self,
        device: &GpuDevice,
        views: AnimatedViews<'_>,
        compose_indirection: &wgpu::Buffer,
        sh: &ShVolumeResources,
    ) {
        self.spread_bind_group = Some(Self::build_bind_group(
            device,
            &self.bind_group_layout,
            &views,
            &self.sampler,
            &self.grid_buffer,
            &self.sparse,
            &sh.animation.descriptors,
            &sh.animation.anim_samples,
            &self.mover_channel,
            &self.light_scale,
            compose_indirection,
        ));
    }

    pub(in crate::render::sh_streaming::direct_compose) fn clear_spread(&mut self) {
        self.spread_bind_group = None;
    }

    /// Move a growth's id-45 backings in, handing back the displaced ones.
    pub(in crate::render::sh_streaming::direct_compose) fn replace_sparse(
        &mut self,
        replacement: StreamingSparseBuffers,
    ) -> RetiredDirectSparseResources {
        self.active_capacity_bytes = replacement.active_capacity_bytes();
        std::mem::replace(&mut self.sparse, replacement).into_retired_sparse_resources()
    }

    pub(in crate::render::sh_streaming::direct_compose) fn family_buffers(
        &self,
    ) -> crate::render::sh_streaming::gpu::SparseFamilyBuffers {
        self.sparse.family_buffers()
    }
}

impl StreamingDirectCompose {
    /// Both passes' grid records.
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn grid_buffers(&self) -> impl Iterator<Item = &GpuBuffer> {
        let animated = self.animated.iter().map(|pass| &pass.grid_buffer);
        std::iter::once(&self.promotion.grid_buffer).chain(animated)
    }

    /// Zero every backing both passes' creation left unwritten, before
    /// anything writes one.
    pub(in crate::render::sh_streaming) fn zero_new(
        &self,
        writes: &dyn crate::render::queue_writes::QueueWrites,
    ) {
        let promotion = (&self.promotion.sparse, &self.promotion.grid_buffer);
        let animated = self.animated.as_ref();
        for (sparse, grid_buffer) in [promotion]
            .into_iter()
            .chain(animated.map(|pass| (&pass.sparse, &pass.grid_buffer)))
        {
            let sparse = [sparse.row_pairs(), sparse.lights(), sparse.tile_words()];
            for buffer in sparse.into_iter().chain([grid_buffer]) {
                writes.zero_new_buffer(buffer, 0..buffer.size());
            }
        }
    }

    /// Bind both direct passes to the arrived generation's atlases as well.
    pub(in crate::render::sh_streaming) fn set_spread_dense(
        &mut self,
        device: &GpuDevice,
        views: StreamingDirectViews<'_>,
        compose_indirection: &wgpu::Buffer,
        sh: &ShVolumeResources,
    ) -> Result<(), ShResidencyDrainError> {
        self.promotion.set_spread_dense(
            device,
            views.base,
            views.promotion_outputs(self.animated.is_some())?,
            views.selection_weights,
            compose_indirection,
        );
        if let Some(animated) = self.animated.as_mut() {
            animated.set_spread_dense(device, views.animated_views()?, compose_indirection, sh);
        }
        Ok(())
    }

    pub(in crate::render::sh_streaming) fn clear_spread(&mut self) {
        self.promotion.clear_spread();
        if let Some(animated) = self.animated.as_mut() {
            animated.clear_spread();
        }
    }

    /// Move `section_id`'s grown backings in. The caller rebinds
    /// (`rebind_dense`) before the next dispatch.
    pub(in crate::render::sh_streaming) fn replace_sparse(
        &mut self,
        section_id: u32,
        replacement: StreamingSparseBuffers,
    ) -> Result<RetiredDirectSparsePass, ShResidencyDrainError> {
        let resources = match section_id {
            41 => self.promotion.replace_sparse(replacement),
            45 => self
                .animated
                .as_mut()
                .ok_or(ShResidencyDrainError::MalformedChunk {
                    cluster_id: 0,
                    reason: "id-45 growth swapped without an animated direct compose pass",
                })?
                .replace_sparse(replacement),
            _ => return Err(unsupported_sparse_section(section_id)),
        };
        self.refresh_ledger_bytes();
        Ok(RetiredDirectSparsePass { resources })
    }

    /// `section_id`'s live backings as handles, `None` for a family this
    /// level does not compose.
    pub(in crate::render::sh_streaming) fn sparse_family_buffers(
        &self,
        section_id: u32,
    ) -> Option<crate::render::sh_streaming::gpu::SparseFamilyBuffers> {
        match section_id {
            41 => Some(self.promotion.family_buffers()),
            45 => self
                .animated
                .as_ref()
                .map(StreamingAnimatedPass::family_buffers),
            _ => None,
        }
    }
}
