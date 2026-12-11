// Fluid reflection pass per frame: the reflection uniform's style and march, the record gate,
// the reflecting draws and the pass the frame records them into.
// See: context/lib/rendering_pipeline.md §7.3a, §10

// The parent's imports included: the pass records the installed level's
// buffers with the fluid pass's vertex streams.
use super::*;

impl FluidSurfacePass {
    /// Forward the mod's reflection style to the reflection pass's uniform.
    pub(in crate::render::fluid_surface) fn set_reflection_pass_style(
        &mut self,
        style: FluidReflectionStyle,
    ) {
        self.reflection.reflection_style = style;
    }

    /// The active preset's march, with any dev override, as the next upload
    /// writes it.
    pub fn reflection_march_tuning(&self) -> FluidReflectionMarchTuning {
        self.reflection.tuning
    }

    /// Override the active preset's march (sanitized: at least one step and
    /// one row per stride pixel, a finite non-negative thickness) until the
    /// next tier change resets it. It reaches
    /// the reflection uniform on the next upload, and only if it changed;
    /// it builds no bind group, target or pipeline.
    pub fn set_reflection_march_tuning(&mut self, tuning: FluidReflectionMarchTuning) {
        self.reflection.tuning = tuning.sanitized(self.reflection.tuning);
    }

    /// Write the reflection uniform if it changed; beside group 5's, so both
    /// passes of a frame draw one style.
    pub(in crate::render::fluid_surface) fn upload_reflection_inputs(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        self.reflection.upload(queue);
    }

    /// Whether this frame records the reflection pass: a live target and a
    /// draw taking the reflecting variant under `light_term_mask` and
    /// `quality`, the frame's group-0 mask and tier, the ones the fluid pass
    /// picks variants by. Off, Low (whose reflecting draws read the
    /// placeholder), a level with no fluid, a frame with no reflecting draw
    /// and an isolating mask each record none; so does a frame whose only
    /// reflecting runs lie on the plane the planar layer covers.
    pub fn has_reflecting_draws(
        &self,
        installed: Option<&InstalledFluidSurfaces>,
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
    ) -> bool {
        quality.runs_screen_space()
            && self.reflection.target.is_some()
            && installed.is_some_and(|installed| {
                let route = self.planar_route(quality);
                installed.reflection_probe_bind_group.is_some()
                    && installed
                        .slots
                        .frame_draws(light_term_mask.bits(), quality)
                        .any(|(slot, variant)| {
                            variant.reflections()
                                && self.slot_reflects_off_route(installed, slot, route)
                        })
            })
    }

    /// Record this frame's reflecting draws into the target. The caller binds
    /// group 0; this binds 1, 2 and 3, with the vertex streams, parameter
    /// windows and materials `record_draws` uses, and skips every
    /// reflection-free draw and the runs on the plane the planar layer covers.
    pub fn record_reflection_draws(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        installed: Option<&InstalledFluidSurfaces>,
        materials: &[GpuMaterial],
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
    ) {
        let Some(installed) = installed else {
            return;
        };
        let Some(probe_bind_group) = installed.reflection_probe_bind_group.as_ref() else {
            return;
        };
        pass.set_pipeline(&self.reflection.pipeline);
        pass.set_bind_group(
            FLUID_REFLECTION_INPUTS_GROUP,
            &self.reflection.inputs_bind_group,
            &[],
        );
        pass.set_vertex_buffer(0, installed.vertex_buffer.slice(..));
        pass.set_vertex_buffer(1, installed.drift_buffer.slice(..));
        pass.set_vertex_buffer(2, installed.probe_index_buffer.slice(..));
        pass.set_index_buffer(installed.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

        let route = self.planar_route(quality);
        let mut bound_window = None;
        let mut bound_material = None;
        for (slot, variant) in installed.slots.frame_draws(light_term_mask.bits(), quality) {
            if !variant.reflections() {
                continue;
            }
            let (window, element) = slot_window(slot);
            if bound_window != Some(window) {
                let offset = u64::from(window) * FLUID_PARAMS_WINDOW_BYTES;
                pass.set_bind_group(
                    FLUID_REFLECTION_PROBE_GROUP,
                    probe_bind_group,
                    &[offset as wgpu::DynamicOffset],
                );
                bound_window = Some(window);
            }
            for range in &installed.volumes[slot as usize].material_ranges {
                if bound_material != Some(range.material_index) {
                    let material = materials
                        .get(range.material_index)
                        .or_else(|| materials.first())
                        .expect("renderer always keeps a placeholder material bind group");
                    pass.set_bind_group(1, &material.bind_group, &[]);
                    bound_material = Some(range.material_index);
                }
                self.draw_ssr_range(pass, installed, range, element, route);
            }
        }
    }

    /// The target and the pass's depth, while a target is live.
    fn reflection_attachments(&self) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        self.reflection
            .target
            .as_ref()
            .map(|target| (&target.view, &target.depth_view))
    }

    /// Reflection passes recorded since full init.
    #[cfg(test)]
    pub(crate) fn reflection_pass_records(&self) -> u32 {
        self.reflection.pass_records.get()
    }

    /// The reflection inputs' scene depth and colour as last built.
    #[cfg(test)]
    pub(crate) fn reflection_inputs_views(&self) -> &(wgpu::TextureView, wgpu::TextureView) {
        &self.reflection.inputs_views
    }

    /// The reflection uniform as the next upload writes it.
    #[cfg(test)]
    pub(crate) fn reflection_pending_uniform(&self) -> FluidReflectionUniform {
        self.reflection.pending()
    }

    /// The reflection uniform as last written, and the writes so far.
    #[cfg(test)]
    pub(crate) fn reflection_uploaded_uniform(&self) -> (FluidReflectionUniform, u32) {
        (self.reflection.uploaded, self.reflection.uploads)
    }
}

impl Renderer {
    /// The reflection pass, between skinned meshes and the fluid pass: the
    /// frame's reflecting fluid draws under `light_term_mask` and `quality`,
    /// the frame's one mask snapshot and one tier value, marched into
    /// the target, cleared to c = 0 first so a texel no draw writes reads as
    /// a miss. The frame records it only when `has_reflecting_draws`.
    pub(in crate::render) fn record_fluid_reflection_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
    ) {
        let full = self.full();
        let Some(level) = full.level.as_ref() else {
            return;
        };
        let fluid = &full.fluid_surface;
        let Some((target, depth)) = fluid.reflection_attachments() else {
            return;
        };
        #[cfg(test)]
        fluid
            .reflection
            .pass_records
            .set(fluid.reflection.pass_records.get() + 1);
        let timestamp_writes = full
            .frame_timing
            .as_ref()
            .map(|t| t.render_pass_writes(TIMING_PAIR_FLUID_REFLECTION));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Fluid Reflection Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            ..Default::default()
        });
        pass.set_bind_group(0, &full.uniform_bind_group, &[]);
        fluid.record_reflection_draws(
            &mut pass,
            level.fluid_surfaces.as_ref(),
            &level.gpu_textures,
            light_term_mask,
            quality,
        );
    }
}
