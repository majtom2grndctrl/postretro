// Renderer-owned offscreen capture recording and RGBA8 readback.
// See: context/lib/rendering_pipeline.md §7.8

use std::time::Instant;

use super::*;

impl Renderer {
    /// Plain adapter identity retained for captures and their reports.
    pub fn capture_adapter_identity(&self) -> &CaptureAdapterIdentity {
        &self.capture_adapter_identity
    }

    /// Content this renderer's levels ask for and its device could not take, so
    /// no frame shows it. Each was logged with its reason as it was refused.
    pub fn withheld_content(&self) -> Vec<&'static str> {
        self.device.withheld()
    }

    /// Timestamp-query setup state for a capture measurement report.
    pub fn capture_measurement_timing_state(&self) -> CaptureGpuTimingState {
        self.capture_gpu_timing_state
    }

    /// Whether GPU pass timing runs on this renderer's device. Known once
    /// the adapter exists, so telemetry settles its pending producer here.
    pub fn gpu_timing_support(&self) -> GpuTimingSupport {
        match self.capture_gpu_timing_state {
            CaptureGpuTimingState::NotRequested => GpuTimingSupport::NotRequested,
            CaptureGpuTimingState::Unsupported => GpuTimingSupport::Unsupported,
            CaptureGpuTimingState::PlainBuildUnavailable | CaptureGpuTimingState::Active => {
                GpuTimingSupport::Enabled
            }
        }
    }

    /// Count only completed timestamp readbacks in the unfinished window.
    pub fn capture_measurement_partial_timing_frames(&self) -> u32 {
        self.full()
            .frame_timing
            .as_ref()
            .map_or(0, frame_timing::FrameTiming::partial_window_samples)
    }

    /// Drop timestamp-query accumulation at the warmup/sample boundary.
    ///
    /// Prepared capture calls this only after each warmup submission has
    /// completed, so `FrameTiming` has no pending map to preserve.
    pub fn reset_capture_measurement_timing(&mut self) {
        if let Some(timing) = self.full_mut().frame_timing.as_mut() {
            timing.reset_window_state();
        }
    }

    /// Submit one prepared static capture scene and wait until the GPU has
    /// completed it. This deliberately records no PNG/readback copy; callers
    /// use it for warmup and sample work, then use `capture_frame_indirect`
    /// once to produce the inspectable PNG. Drain the level's streamed SH
    /// first.
    #[allow(clippy::too_many_arguments)]
    pub fn capture_measurement_frame_indirect(
        &mut self,
        cam_vis: CameraCullVisibility<'_>,
        light_reachable_cell_mask: &[bool],
        reachable_cell_aabbs: &[(Vec3, Vec3)],
        fog_reachable: &[u32],
        sh_sample_regions: ShSampleRegionSets<'_>,
        camera_cell: Option<u32>,
        view_proj: Mat4,
        camera_position: Vec3,
        particle_collections: &[SpriteCollectionDraw<'_>],
        capture_promotion_weights: &[CapturePromotionPin],
        animation_time_seconds: f32,
        clear_color: ClearColor,
        scene: FrameScene<'_>,
    ) -> FrameResult<Option<CaptureGpuTimingWindow>> {
        // Capture reports the renderer's CPU stages but no submit: its submit
        // blocks on the device, which is not CPU recording cost.
        self.begin_cpu_frame();
        self.commit_native_capture_extents();
        let mut compose_submitted = false;
        let frame = (|| -> Result<Option<CaptureGpuTimingWindow>> {
            self.write_mover_depth_tiles()?;
            self.update_per_frame_uniforms(view_proj, camera_position, animation_time_seconds);

            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Capture Measurement Encoder"),
                });
            compose_submitted = self.record_scene_passes(
                &mut encoder,
                None,
                None,
                cam_vis,
                light_reachable_cell_mask,
                reachable_cell_aabbs,
                fog_reachable,
                sh_sample_regions,
                camera_cell,
                view_proj,
                particle_collections,
                capture_promotion_weights,
                f64::from(animation_time_seconds),
                clear_color,
                scene,
                FirstPersonPass::Omit,
            )?;
            self.record_held_sh_compose(&mut encoder, self.held_frame(scene));

            if self.capture_gpu_timing_state == CaptureGpuTimingState::Active
                && let Some(timing) = self.full_mut().frame_timing.as_mut()
            {
                timing.encode_resolve(&mut encoder);
            }
            self.queue.submit(std::iter::once(encoder.finish()));
            self.complete_capture_measurement_submission()
        })();
        if frame.is_ok() {
            self.queue.complete_frame();
        }
        FrameResult {
            compose_submitted,
            frame,
            acquire_nanos: None,
        }
    }

    fn complete_capture_measurement_submission(
        &mut self,
    ) -> Result<Option<CaptureGpuTimingWindow>> {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("waiting for capture measurement submission failed")?;

        if self.capture_gpu_timing_state != CaptureGpuTimingState::Active {
            return Ok(None);
        }

        // `FrameTiming::post_submit` starts its async map after a submitted
        // resolve. A second renderer-owned wait then makes that map complete
        // before this method returns, keeping CPU samples completion-based.
        {
            let Self { device, full, .. } = self;
            let full = full
                .as_mut()
                .expect("offscreen capture always has a full renderer");
            if let Some(timing) = full.frame_timing.as_mut() {
                timing.post_submit(device);
            }
        }
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("waiting for capture measurement timing readback failed")?;

        let snapshot = {
            let Self { device, full, .. } = self;
            let full = full
                .as_mut()
                .expect("offscreen capture always has a full renderer");
            full.frame_timing.as_mut().and_then(|timing| {
                timing.post_submit(device);
                timing.take_completed_window()
            })
        };
        Ok(snapshot.map(capture_timing_window))
    }

    /// Render the world scene into the renderer-owned pre-resolve target and
    /// return tight RGBA8 pixels. The supplied camera updates both culling and
    /// forward-pass uniforms at the fixed capture time. This path has no UI,
    /// debug overlay, resolve, swapchain acquisition, or present step, and
    /// draws viewmodel instances only when `first_person` asks for them. Drain
    /// the level's streamed SH first.
    #[allow(clippy::too_many_arguments)]
    pub fn capture_frame_indirect(
        &mut self,
        cam_vis: CameraCullVisibility<'_>,
        light_reachable_cell_mask: &[bool],
        reachable_cell_aabbs: &[(Vec3, Vec3)],
        fog_reachable: &[u32],
        sh_sample_regions: ShSampleRegionSets<'_>,
        camera_cell: Option<u32>,
        view_proj: Mat4,
        camera_position: Vec3,
        particle_collections: &[SpriteCollectionDraw<'_>],
        capture_promotion_weights: &[CapturePromotionPin],
        animation_time_seconds: f32,
        clear_color: ClearColor,
        scene: FrameScene<'_>,
        first_person: FirstPersonPass,
    ) -> FrameResult<Vec<u8>> {
        // The PNG frame is never folded into a CPU window; beginning one keeps
        // a prior sample's stages from reading as its.
        self.begin_cpu_frame();
        let begun = Instant::now();
        self.commit_native_capture_extents();
        let frame = (|| -> Result<(Vec<u8>, bool)> {
            self.write_mover_depth_tiles()?;
            self.update_per_frame_uniforms(view_proj, camera_position, animation_time_seconds);

            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Frame Capture Encoder"),
                });
            let compose_succeeded = self.record_scene_passes(
                &mut encoder,
                None,
                None,
                cam_vis,
                light_reachable_cell_mask,
                reachable_cell_aabbs,
                fog_reachable,
                sh_sample_regions,
                camera_cell,
                view_proj,
                particle_collections,
                capture_promotion_weights,
                f64::from(animation_time_seconds),
                clear_color,
                scene,
                first_person,
            )?;
            self.record_held_sh_compose(&mut encoder, self.held_frame(scene));

            let capture_extent = self.render_extents().surface;
            let (width, height) = (capture_extent.width, capture_extent.height);
            // The PNG path reads tightly packed RGBA8, so resolve HDR scene color to
            // a capture-only LDR target first. Capture shares the window tonemap but
            // uses an at-rest effect uniform instead of transient screen effects.
            let capture_color = self.full().screen_effects.encode_capture_tonemap(
                &self.device,
                &self.queue,
                &mut encoder,
                width,
                height,
            );
            self.queue.submit(std::iter::once(encoder.finish()));
            self.queue.assert_empty("PNG capture scene submit");
            let timed = log::log_enabled!(log::Level::Trace);
            if timed {
                // The readback below would wait for the scene as well.
                self.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .context("waiting for the captured scene failed")?;
            }
            let drawn = begun.elapsed();
            let readback_encoder =
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("PNG Readback Encoder"),
                    });
            let pixels =
                self.read_texture_rgba8(&capture_color, width, height, readback_encoder)?;
            if timed {
                log::trace!(
                    "[Capture] drew for {:.3} ms, read back for {:.3} ms",
                    drawn.as_secs_f64() * 1000.0,
                    (begun.elapsed() - drawn).as_secs_f64() * 1000.0
                );
            }
            Ok((pixels, compose_succeeded))
        })();
        // The readback helper owns submission. A successful return therefore
        // proves compose reached the queue; failures remain conservatively
        // unpublishable even when they occurred during post-submit readback.
        let compose_submitted = frame
            .as_ref()
            .is_ok_and(|(_, compose_succeeded)| *compose_succeeded);
        let frame = frame.map(|(pixels, _)| pixels);
        if frame.is_ok() {
            self.queue.complete_frame();
        }
        FrameResult {
            compose_submitted,
            frame,
            acquire_nanos: None,
        }
    }
}

fn capture_timing_window(snapshot: frame_timing::FrameTimingSnapshot) -> CaptureGpuTimingWindow {
    CaptureGpuTimingWindow {
        readbacks: snapshot.readbacks,
        passes: snapshot
            .passes
            .into_iter()
            .map(|pass| CaptureGpuTimingPass {
                label: pass.label,
                average_ms: pass.average_ms,
                sampled_readbacks: pass.sampled_readbacks,
                malformed_readbacks: pass.malformed_readbacks,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_entries_write_the_mover_depth_tiles_once_before_scene_composition() {
        let source = include_str!("renderer_capture.rs");
        let measurement = source
            .find("pub fn capture_measurement_frame_indirect(")
            .expect("measurement capture entry must remain present");
        let png = source
            .find("pub fn capture_frame_indirect(")
            .expect("PNG capture entry must remain present");
        let measurement_body = &source[measurement..png];
        let png_end = source[png..]
            .find("\n}\n\nfn capture_timing_window")
            .map(|offset| png + offset)
            .expect("PNG capture entry must end before timing conversion helper");
        let png_body = &source[png..png_end];

        for body in [measurement_body, png_body] {
            let write = body
                .find("self.write_mover_depth_tiles()?")
                .expect("capture entry must write the mover depth tiles");
            let scene = body
                .find("self.record_scene_passes(")
                .expect("capture entry must record scene passes");
            assert_eq!(
                body.matches("write_mover_depth_tiles(").count(),
                1,
                "the mover depth tiles are written once a frame"
            );
            assert!(
                write < scene,
                "the write must precede capture scene composition"
            );
            assert!(!body.contains("drain_sh_residency("), "no frame drains");
        }
    }

    #[test]
    #[ignore = "on-demand GPU coverage"]
    fn offscreen_measurement_exposes_plain_adapter_identity_without_leaking_wgpu() {
        let renderer = match Renderer::new_offscreen(1, 1) {
            Ok(renderer) => renderer,
            Err(error) if error.to_string().contains("requires a GPU adapter") => return,
            Err(error) => panic!("offscreen measurement renderer must initialize: {error:#}"),
        };

        let adapter = renderer.capture_adapter_identity();
        assert!(!adapter.name.trim().is_empty());
        assert!(!adapter.backend.trim().is_empty());
        assert!(!adapter.device_type.trim().is_empty());
    }
}
