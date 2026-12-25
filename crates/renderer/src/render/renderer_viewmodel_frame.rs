// Recording of the first-person pass over a drawn world.
// See: context/lib/rendering_pipeline.md §9

use super::cpu_stages::RenderStage;
use super::glossy_floor::ColourOutputs;
use super::*;

/// Whether a frame records the first-person pass: the viewmodel instances
/// among its mesh draws, and compose of the SH rows they sample.
///
/// A frame that records it draws through the last
/// [`Renderer::update_viewmodel_view_projection`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FirstPersonPass {
    #[default]
    Omit,
    Record,
}

impl Renderer {
    /// Draw `plan`, the frame's viewmodel instances, over `scene_color`. Runs
    /// last among scene geometry and before bloom: it clears the shared depth
    /// attachment so nearby world surfaces cannot clip the weapon, which
    /// leaves no world depth for a later pass.
    pub(super) fn record_viewmodel_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_color: &wgpu::TextureView,
        plan: &mesh_instances::MeshFramePlan,
    ) {
        let _viewmodel_scope = self.cpu_frame.scope(RenderStage::Viewmodel);
        let full = self.full();
        let level = self.level();
        let viewmodel_ts = full
            .frame_timing
            .as_ref()
            .map(|t| t.render_pass_writes(TIMING_PAIR_VIEWMODEL));
        let mut viewmodel_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Skinned Viewmodel Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene_color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &full.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: viewmodel_ts,
            ..Default::default()
        });
        viewmodel_pass.set_bind_group(0, full.mesh_pass.viewmodel_uniform_bind_group(), &[]);
        viewmodel_pass.set_bind_group(4, level.sh_mesh_bind_group(), &[]);
        full.mesh_pass.record_draws(
            &mut viewmodel_pass,
            &level.models,
            &level.mesh_lights,
            plan,
            ColourOutputs::Colour,
        );
    }
}
