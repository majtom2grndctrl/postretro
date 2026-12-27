// The frame's sprites: their one instance upload, and the cutout ones' pass
// among the opaque passes.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleBlend;

use super::cpu_stages::RenderStage;
use super::glossy_floor::ColourOutputs;
use super::renderer_dynamic_frame::load_and_store;
use super::smoke::{CollectionPlacement, SpriteCollectionDraw};
use super::*;

impl Renderer {
    /// Upload every sprite the frame draws, ahead of the first pass that draws
    /// any. Empty when the frame draws none.
    pub(super) fn upload_sprites<'c>(
        &mut self,
        render_world: bool,
        draws: &[SpriteCollectionDraw<'c>],
    ) -> Vec<CollectionPlacement<'c>> {
        if !render_world || !self.level().smoke.has_any_sheet() {
            return Vec::new();
        }
        let cpu = std::rc::Rc::clone(&self.cpu_frame);
        let Self {
            device,
            queue,
            full,
            sprite_pixels_per_meter,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        // Before looking for any to draw: the mirror may hold some of its own.
        full.smoke_pass.upload_grid(queue, *sprite_pixels_per_meter);
        if draws.is_empty() {
            return Vec::new();
        }
        let _smoke_scope = cpu.scope(RenderStage::Smoke);
        // Its instance buffer grows here, with no other scope open.
        let _particles = postretro_memory::family(postretro_memory::Family::Particles);
        full.smoke_pass.upload_instances(device, queue, draws)
    }

    /// Cutout sprites: opaque, so they draw after world, movers and meshes and
    /// before anything that reads scene depth or colour. Water, fog and the
    /// screen-space reflections then treat them as part of the scene. On a
    /// frame that runs the glossy floor layer (`floor_layer`) they also write
    /// the highlight-free colour, overwriting what earlier passes left there.
    pub(super) fn record_cutout_sprite_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_color: &wgpu::TextureView,
        sprites: &[CollectionPlacement<'_>],
        floor_layer: bool,
    ) {
        if !sprites
            .iter()
            .any(|sprites| sprites.blend == ParticleBlend::Cutout)
        {
            return;
        }
        let cpu = std::rc::Rc::clone(&self.cpu_frame);
        let _smoke_scope = cpu.scope(RenderStage::Smoke);
        let highlight_free = self.glossy_highlight_free_view(floor_layer);
        let attachments = [Some(scene_color), highlight_free].map(load_and_store);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cutout Sprite Pass"),
            color_attachments: &attachments[..1 + usize::from(highlight_free.is_some())],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.full().depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: self
                .full()
                .frame_timing
                .as_ref()
                .map(|timing| timing.render_pass_writes(TIMING_PAIR_CUTOUT_SPRITES)),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.full().uniform_bind_group, &[]);
        pass.set_bind_group(2, &self.level().lighting_bind_group, &[]);
        pass.set_bind_group(3, self.level().sh_bind_group(), &[]);
        self.full().smoke_pass.record_cutout(
            &self.level().smoke,
            &mut pass,
            sprites,
            ColourOutputs::of(highlight_free.is_some()),
        );
    }
}
