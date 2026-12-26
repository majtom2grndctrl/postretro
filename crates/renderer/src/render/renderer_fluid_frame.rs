// The frame's see-through passes: the sort of its glass and fluid units, then
// fluid's scene-input upload and screen-space reflection pass, then the one
// pass that draws them all. The sums fluid reads dispatch earlier
// (`renderer_probe_sums_frame.rs`).
// See: context/lib/rendering_pipeline.md §7.3a

use super::cpu_stages::RenderStage;
use super::sorted_stage::StageRun;
use super::*;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;

impl Renderer {
    /// Sort this frame's glass faces and fluid planes as the camera sees
    /// them. Whether any is in view: false opens no pass.
    pub(super) fn sort_see_through_units(
        &mut self,
        visible: &VisibleCells,
        view_proj: Mat4,
    ) -> bool {
        let cpu = std::rc::Rc::clone(&self.cpu_frame);
        let full = self.full_mut();
        let level = full
            .level
            .as_ref()
            .expect("a world frame requires an active level set");
        let fluids = level.fluid_surfaces.as_ref();
        let _sort_scope = (level.has_translucent_texture || full.fluid_surface.has_draws(fluids))
            .then(|| cpu.scope(RenderStage::SeeThroughSort));
        // The eye `view_proj` was built from, stored with it this frame.
        full.sorted_stage.sort(
            fluids,
            &level.panes,
            full.kinematic_brush.posed_panes(&level.kinematic),
            visible,
            view_proj,
            full.last_camera_position,
        );
        full.sorted_stage.has_draws()
    }

    /// Record the pass that draws the sorted units, and the reflection work
    /// its fluid reads this frame. The caller gates on
    /// [`Self::sort_see_through_units`]; `frame_light_term_mask` and
    /// `frame_reflection_quality` are the frame's one mask snapshot and tier,
    /// which pick every fluid draw's shader variant.
    pub(super) fn record_fluid_surface_passes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        scene_color: &wgpu::TextureView,
        frame_light_term_mask: LightTermMask,
        frame_reflection_quality: FluidReflectionQuality,
    ) {
        #[cfg(test)]
        {
            self.full_mut().sorted_stage.passes += 1;
        }
        // Fluid's own work runs for fluid in view alone: a pane changes none
        // of it.
        if self.full().sorted_stage.draws_fluid() {
            // Only a drawing frame reads the scene inputs (fog weight,
            // reflection style, target scale). The weight is stored every
            // frame; all upload here lazily, only when changed, before the
            // reflection pass, so both passes draw this frame's style; the
            // batched write copies ahead of this frame's submission.
            {
                let Self { queue, full, .. } = self;
                let full = full
                    .as_mut()
                    .expect("renderer full-init must complete before full-ready paths run");
                full.fluid_surface.upload_scene_inputs(queue);
            }
            // The screen-space reflection layer, resolved into its own target
            // before the fluid draws sample it: the frame's reflecting draws,
            // by the same mask snapshot and tier the fluid draws pick variants
            // by. Off, Low and a frame with no reflecting draw record none.
            if self.full().fluid_surface.has_reflecting_draws(
                self.fluid_surfaces(),
                frame_light_term_mask,
                frame_reflection_quality,
            ) {
                self.record_fluid_reflection_pass(
                    encoder,
                    frame_light_term_mask,
                    frame_reflection_quality,
                );
            }
        }
        let fluid_ts = self
            .full()
            .frame_timing
            .as_ref()
            .map(|t| t.render_pass_writes(TIMING_PAIR_FLUID_SURFACE));
        let mut fluid_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Fluid Surface Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene_color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            // Read-only: the pass tests depth without writing it, and fluid's
            // group 5 loads the same texture for depth fog.
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.full().depth_view,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: fluid_ts,
            ..Default::default()
        });
        fluid_pass.set_bind_group(0, &self.full().uniform_bind_group, &[]);
        // Farthest first. Glass and fluid fill groups 1, 4 and 5 their own
        // way, so each run binds its own. A mover's pane fills 2 and 3 its own
        // way too, so they go back after it.
        let mut world_groups_bound = false;
        for run in self.full().sorted_stage.runs() {
            let mover_run = matches!(run, StageRun::MoverPanes { .. });
            if !mover_run && !world_groups_bound {
                fluid_pass.set_bind_group(2, &self.level().lighting_bind_group, &[]);
                fluid_pass.set_bind_group(3, self.level().sh_bind_group(), &[]);
            }
            world_groups_bound = !mover_run;
            match run {
                StageRun::MoverPanes { ids, first } => self.full().kinematic_brush.record_panes(
                    &mut fluid_pass,
                    &self.level().kinematic,
                    &self.level().gpu_textures,
                    self.level().sh_mesh_bind_group(),
                    self.full().frame_specular_style,
                    ids,
                    first,
                ),
                StageRun::Panes { ids, first } => self.level().panes.record(
                    &mut fluid_pass,
                    &self.full().glass_pipeline,
                    self.level(),
                    ids,
                    first,
                ),
                // The frame's group-0 mask and tier pick each draw's shader
                // variant.
                StageRun::Fluid(planes) => self.full().fluid_surface.record_draws(
                    &mut fluid_pass,
                    self.fluid_surfaces(),
                    &self.level().gpu_textures,
                    frame_light_term_mask,
                    frame_reflection_quality,
                    planes,
                ),
            }
        }
    }
}
