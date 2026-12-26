// The sky sweep of forward: every sky face in view, over forward's own targets.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

use postretro_render_cpu::sky::DrawnControls;

use super::pipeline_layout::TIMING_PAIR_SKY;
use super::sky::{SkyEye, SkyTargets};
use super::*;

/// Forward's colour targets this frame.
pub(super) struct ForwardTargets<'a> {
    pub(super) scene_colour: &'a wgpu::TextureView,
    pub(super) static_diffuse: Option<&'a wgpu::TextureView>,
    pub(super) highlight_free: Option<&'a wgpu::TextureView>,
}

impl Renderer {
    /// Draws nothing, and opens no pass, with no sky face in view. A pass of
    /// its own, straight after forward's, so its time can be told from it.
    pub(super) fn record_sky_sweep(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: ForwardTargets<'_>,
    ) {
        let level = self.level();
        let (Some(sky), Some(cull)) = (&level.sky, &level.compute_cull) else {
            return;
        };
        if !cull.draws_bucket(|bucket| level.bucket_is_sky(bucket)) {
            return;
        }
        let form = match (targets.static_diffuse, targets.highlight_free) {
            (None, _) => SkyTargets::One,
            (Some(_), None) => SkyTargets::Two,
            (Some(_), Some(_)) => SkyTargets::Three,
        };
        let full = self.full();
        let Some(pipeline) = full.sky.for_targets(form) else {
            return;
        };
        let loaded = |view| wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        };
        let attachments = [
            Some(loaded(targets.scene_colour)),
            targets.static_diffuse.map(loaded),
            targets.highlight_free.map(loaded),
        ];
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Sky Pass"),
            color_attachments: &attachments[..form as usize + 1],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &full.depth_view,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: full
                .frame_timing
                .as_ref()
                .map(|timing| timing.render_pass_writes(TIMING_PAIR_SKY)),
            ..Default::default()
        });
        render_pass.set_bind_group(0, &full.uniform_bind_group, &[]);
        render_pass.set_vertex_buffer(0, level.vertex_buffer.slice(..));
        render_pass.set_index_buffer(level.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        render_pass.set_pipeline(pipeline);
        for index in 0..sky.count() {
            render_pass.set_bind_group(1, sky.bind_group(index, SkyEye::Main), &[]);
            cull.draw_indirect_subset(&mut render_pass, None, &|bucket| {
                sky.sky_of(bucket) == Some(index)
            });
        }
    }

    /// The level's sky controls, in the order its sky data lists them: they
    /// stand at their start values until this first moves one. Every eye that
    /// looks at the sky, the water mirror's among them, sees them alike.
    pub fn set_sky_controls(&mut self, values: &[f32]) {
        if let Some(sky) = self.active_sky() {
            sky.set_controls(values);
        }
    }

    /// The same controls as this frame draws them, streaks and all.
    pub fn draw_sky_controls(&mut self, drawn: &DrawnControls) {
        if let Some(sky) = self.active_sky() {
            sky.draw_controls(drawn);
        }
    }

    /// Draws every tile of every layer, or skips what cannot show. No setting
    /// reaches this: the picture is the same.
    #[cfg(any(test, feature = "capture"))]
    pub fn set_sky_skipping(&mut self, skipping: bool) {
        if let Some(sky) = self.active_sky() {
            sky.set_skipping(skipping);
        }
    }

    fn active_sky(&mut self) -> Option<&mut super::sky::SkyLevel> {
        self.full_mut().level.as_mut()?.sky.as_mut()
    }
}
