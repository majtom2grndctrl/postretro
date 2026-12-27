// The world forward pass: the opaque world's one shaded draw over the
// frame's visible spans, into the HDR scene colour.
// See: context/lib/rendering_pipeline.md §7.3

use super::cpu_stages::RenderStage;
use super::*;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;

impl Renderer {
    /// Record world forward into `scene_color`, cleared to `clear_color`, over
    /// the depth the pre-pass wrote. A frame that draws no world still clears.
    /// On a level whose glossy faces are ready at `frame_reflection_quality`
    /// above off, forward also writes D_static, cleared to 0, as a second
    /// output: glossy buckets through the static-diffuse entry, every other
    /// bucket with that output masked. Otherwise it keeps one output. On a
    /// frame that runs the glossy floor layer (`floor_layer`), every bucket
    /// also writes the colour with its highlight left out, a third output
    /// cleared to `clear_color` like the colour, so pixels no draw covers
    /// match the scene colour there. A cutout with relief draws after the rest,
    /// through its own copy of the same forms. Sky faces follow in a sweep of
    /// their own ([`Self::record_sky_sweep`]).
    pub(super) fn record_world_forward_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene_color: &wgpu::TextureView,
        clear_color: ClearColor,
        render_world: bool,
        frame_reflection_quality: FluidReflectionQuality,
        floor_layer: bool,
    ) {
        let cpu = std::rc::Rc::clone(&self.cpu_frame);
        let _forward_scope = cpu.scope(RenderStage::Forward);
        let static_diffuse =
            self.forward_static_diffuse_view(render_world, frame_reflection_quality);
        let static_diffuse_attachment =
            static_diffuse.map(|view| wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            });
        // The floor layer's frames write D_static too: the overlay draws on
        // every one of them.
        let highlight_free = self
            .glossy_highlight_free_view(floor_layer)
            .filter(|_| static_diffuse.is_some());
        let highlight_free_attachment =
            highlight_free.map(|view| wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color.into()),
                    store: wgpu::StoreOp::Store,
                },
            });
        let color_attachments =
            usize::from(static_diffuse.is_some()) + usize::from(highlight_free.is_some()) + 1;
        let forward_ts = self
            .full()
            .frame_timing
            .as_ref()
            .map(|t| t.render_pass_writes(TIMING_PAIR_FORWARD));
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Textured Pass"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: scene_color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color.into()),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                static_diffuse_attachment,
                highlight_free_attachment,
            ][..color_attachments],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.full().depth_view,
                // Forward pass uses `depth_compare: Equal` with depth
                // writes disabled — the depth buffer is read-only here.
                // Task 5 of sdf-static-occluder-shadows samples this
                // same depth texture via group 5 binding 4 (the
                // bilateral upsample's depth-aware weights); wgpu
                // requires `depth_ops: None` so the attachment doesn't
                // alias a writable resource with a sampled-texture
                // binding. The depth contents the pre-pass wrote
                // persist for the wireframe pass that follows.
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: forward_ts,
            ..Default::default()
        });

        if render_world && self.level().has_geometry && self.level().index_count > 0 {
            render_pass.set_bind_group(0, &self.full().uniform_bind_group, &[]);
            render_pass.set_bind_group(2, &self.level().lighting_bind_group, &[]);
            render_pass.set_bind_group(3, self.level().sh_bind_group(), &[]);
            render_pass.set_bind_group(4, &self.level().lightmap_resources.bind_group, &[]);
            render_pass.set_bind_group(5, &self.level().extent.spot_shadow, &[]);
            render_pass.set_bind_group(
                LIGHTMAP_BLOCK_TABLE_GROUP,
                &self.level().lightmap_resources.block_table_bind_group,
                &[],
            );
            render_pass.set_vertex_buffer(0, self.level().vertex_buffer.slice(..));
            render_pass.set_vertex_buffer(1, self.level().spec_owner_buffer.slice(..));
            render_pass.set_vertex_buffer(2, self.level().emissive_volumes.vertex.slice(..));
            render_pass.set_index_buffer(
                self.level().index_buffer.slice(..),
                wgpu::IndexFormat::Uint32,
            );

            if let Some(cull) = &self.level().compute_cull {
                let level = self.level();
                // A pane has no depth to match: the sorted stage draws it.
                let translucent = |bucket: u32| level.bucket_is_translucent(bucket);
                // Sky faces draw in the sweep after this pass.
                let sky = |bucket: u32| level.bucket_is_sky(bucket);
                let bind_material = |pass: &mut wgpu::RenderPass<'_>, bucket: u32| {
                    pass.set_bind_group(1, level.material_bind_group(bucket), &[]);
                };
                let cutout_fill = &self.full().cutout_fill;
                if static_diffuse.is_some() {
                    // Two sweeps, each binding its materials once per bucket
                    // as the one-output draw does: two pipeline switches, and
                    // one more for each sort of carved cutout in view.
                    let forms = self
                        .full()
                        .glossy_overlay
                        .forward_forms()
                        .sweeps(highlight_free.is_some());
                    let glossy = |bucket: u32| self.level().bucket_is_glossy(bucket);
                    let filled_masked = cutout_fill.masked(highlight_free.is_some());
                    let filled_written = cutout_fill.written(highlight_free.is_some());
                    let carved_masked = |bucket: u32| {
                        filled_masked.is_some()
                            && !glossy(bucket)
                            && !sky(bucket)
                            && level.bucket_is_carved_cutout(bucket)
                    };
                    let carved_written = |bucket: u32| {
                        filled_written.is_some()
                            && glossy(bucket)
                            && level.bucket_is_carved_cutout(bucket)
                    };
                    render_pass.set_pipeline(&forms.masked);
                    cull.draw_indirect_subset(&mut render_pass, Some(&bind_material), &|bucket| {
                        !glossy(bucket)
                            && !translucent(bucket)
                            && !sky(bucket)
                            && !carved_masked(bucket)
                    });
                    render_pass.set_pipeline(&forms.written);
                    cull.draw_indirect_subset(&mut render_pass, Some(&bind_material), &|bucket| {
                        glossy(bucket) && !carved_written(bucket)
                    });
                    if let Some(filled_masked) = filled_masked
                        && cull.draws_bucket(carved_masked)
                    {
                        render_pass.set_pipeline(filled_masked);
                        cull.draw_indirect_subset(
                            &mut render_pass,
                            Some(&bind_material),
                            &carved_masked,
                        );
                    }
                    if let Some(filled_written) = filled_written
                        && cull.draws_bucket(carved_written)
                    {
                        render_pass.set_pipeline(filled_written);
                        cull.draw_indirect_subset(
                            &mut render_pass,
                            Some(&bind_material),
                            &carved_written,
                        );
                    }
                } else {
                    let filled = cutout_fill.one_output();
                    let carved = |bucket: u32| {
                        filled.is_some() && level.bucket_is_carved_cutout(bucket) && !sky(bucket)
                    };
                    let apart = |bucket: u32| translucent(bucket) || carved(bucket) || sky(bucket);
                    render_pass.set_pipeline(&self.full().pipeline);
                    if (level.has_translucent_texture
                        || level.has_cutout_texture
                        || level.sky.is_some())
                        && cull.draws_bucket(apart)
                    {
                        cull.draw_indirect_subset(
                            &mut render_pass,
                            Some(&bind_material),
                            &|bucket| !apart(bucket),
                        );
                    } else {
                        cull.draw_indirect(&mut render_pass, Some(&bind_material));
                    }
                    if let Some(filled) = filled
                        && cull.draws_bucket(carved)
                    {
                        render_pass.set_pipeline(filled);
                        cull.draw_indirect_subset(&mut render_pass, Some(&bind_material), &carved);
                    }
                }
            }
            drop(render_pass);
            self.record_sky_sweep(
                encoder,
                super::renderer_sky_frame::ForwardTargets {
                    scene_colour: scene_color,
                    static_diffuse,
                    highlight_free,
                },
            );
        }
    }

    /// Forward's D_static attachment this frame: the active level's target
    /// when its glossy faces are ready at a tier above off, else `None` and
    /// forward keeps its one output.
    fn forward_static_diffuse_view(
        &self,
        render_world: bool,
        frame_reflection_quality: FluidReflectionQuality,
    ) -> Option<&wgpu::TextureView> {
        if !render_world || frame_reflection_quality == FluidReflectionQuality::Off {
            return None;
        }
        self.full()
            .level
            .as_ref()?
            .glossy
            .as_ref()
            .filter(|glossy| glossy.ready())?
            .static_diffuse_view()
    }
}
