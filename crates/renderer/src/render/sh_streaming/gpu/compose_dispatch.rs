//! Streamed SH compose dispatch: indirect, direct promotion and animated direct.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use super::*;
use crate::render::animated_direct_sh_compose::AnimatedDirectShDebugOverride;
use crate::render::direct_sh_compose::DirectShDebugOverride;
use crate::render::renderer_types::PromotedBakedLightState;

impl StreamingGpuPools {
    pub(in crate::render::sh_streaming) fn dispatch_indirect_compose<'a>(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        uniform_bind_group: &wgpu::BindGroup,
        rows: &[u32],
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'a>>,
    ) -> Result<usize, ShResidencyDrainError> {
        self.indirect_compose
            .dispatch(queue, encoder, uniform_bind_group, rows, timestamp_writes)
    }

    pub(in crate::render::sh_streaming) fn indirect_has_active_animation(
        &self,
        animation: &crate::render::sh_volume::AnimatedLightBuffers,
    ) -> bool {
        self.indirect_compose.has_active_animation(animation)
    }

    pub(in crate::render::sh_streaming) fn dispatch_direct_promotion<'a>(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        light_term_mask: postretro_render_cpu::frame_uniforms::LightTermMask,
        promotion_override: DirectShDebugOverride,
        rows: &[u32],
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'a>>,
    ) -> Result<usize, ShResidencyDrainError> {
        self.direct_compose
            .as_mut()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed direct compose requested without a compose pool",
            })?
            .dispatch_promotion(
                queue,
                encoder,
                light_term_mask,
                promotion_override,
                rows,
                timestamp_writes,
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::render::sh_streaming) fn dispatch_direct_animated<'a>(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        uniform_bind_group: &wgpu::BindGroup,
        animated_override: AnimatedDirectShDebugOverride,
        promoted_animated_states: &[PromotedBakedLightState],
        rows: &[u32],
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'a>>,
    ) -> Result<usize, ShResidencyDrainError> {
        self.direct_compose
            .as_mut()
            .ok_or(ShResidencyDrainError::GpuCapacity {
                reason: "streamed animated direct compose requested without a compose pool",
            })?
            .dispatch_animated(
                queue,
                encoder,
                uniform_bind_group,
                animated_override,
                promoted_animated_states,
                rows,
                timestamp_writes,
            )
    }
}
