// Per-frame renderer plumbing: surface acquire, per-frame uniform updates, the
// early submit, and debug-line clearing.
// See: context/lib/rendering_pipeline.md §1

use super::*;
use crate::render::gpu_create::{GpuCreate, in_family};
use postretro_memory::Family;

/// First-person weapon projection. Kept renderer-owned because this is a GPU
/// pass contract; game assembly supplies a world-space model transform plus the
/// matching render-camera view and never needs a wgpu type.
const VIEWMODEL_HFOV_RADIANS: f32 = 70.0_f32.to_radians();
const VIEWMODEL_NEAR_CLIP: f32 = 0.01;
const VIEWMODEL_FAR_CLIP: f32 = 2.0;

fn viewmodel_projection(aspect: f32) -> Mat4 {
    let safe_aspect = aspect.max(0.1);
    let vertical_fov = 2.0 * ((VIEWMODEL_HFOV_RADIANS / 2.0).tan() / safe_aspect).atan();
    glam::camera::rh::proj::directx::perspective(
        vertical_fov,
        safe_aspect,
        VIEWMODEL_NEAR_CLIP,
        VIEWMODEL_FAR_CLIP,
    )
}

impl Renderer {
    /// Submit a texture-to-buffer copy, wait for its completion, and return a
    /// tight RGBA8 grid. wgpu requires rows in copies to be 256-byte aligned;
    /// the caller receives the padding-free pixels the capture contract exposes.
    pub(super) fn read_texture_rgba8(
        &self,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
        mut encoder: wgpu::CommandEncoder,
    ) -> Result<Vec<u8>> {
        let unpadded_bytes_per_row = width
            .checked_mul(4)
            .context("capture row byte count overflows u32")?;
        let padded_bytes_per_row = unpadded_bytes_per_row
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .checked_mul(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .context("capture padded row byte count overflows u32")?;
        let buffer_size = u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .context("capture readback buffer size overflows u64")?;

        // Capture is a diagnostic: its readback reads in `debug`.
        let buffer = in_family(Family::Debug, || {
            self.device.new_buffer(&wgpu::BufferDescriptor {
                label: Some("Frame Capture Readback"),
                size: buffer_size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue
            .submit_unbatched(std::iter::once(encoder.finish()), "PNG readback");

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("waiting for capture readback failed")?;
        rx.recv()
            .context("capture readback map callback did not complete")?
            .context("capture readback map failed")?;

        let data = slice
            .get_mapped_range()
            .context("capture readback mapped range")?;
        let tight_len = u64::from(unpadded_bytes_per_row)
            .checked_mul(u64::from(height))
            .context("capture tight byte count overflows u64")?;
        let tight_capacity = usize::try_from(tight_len)
            .context("capture tight byte count exceeds addressable memory")?;
        let mut tight = Vec::with_capacity(tight_capacity);
        for row in 0..height {
            let start = usize::try_from(u64::from(row) * u64::from(padded_bytes_per_row))
                .context("capture row offset exceeds addressable memory")?;
            let end = start
                .checked_add(usize::try_from(unpadded_bytes_per_row)?)
                .context("capture row end exceeds addressable memory")?;
            tight.extend_from_slice(&data[start..end]);
        }
        drop(data);
        buffer.unmap();

        Ok(tight)
    }

    pub(super) fn reconfigure_surface(&mut self) {
        self.is_surface_configured = false;
        self.surface
            .as_ref()
            .expect("surface reconfigure requires a windowed renderer")
            .configure(&self.device, &self.surface_config);
        self.is_surface_configured = true;
        self.swapchain = super::memory_snapshot::swapchain_row(&self.surface_config);
        self.surface_reconfigure_pending = false;
    }

    #[cfg(test)]
    pub(super) fn inject_acquire_failure_for_test(&mut self) {
        self.injected_acquire_failure = true;
    }

    /// Test seam: the next surface acquire is skipped, as an occluded or
    /// timed-out acquire is. An offscreen renderer has no surface, so this is
    /// how the app's tests run the windowed frame entry's skipped-frame path
    /// (pin P13).
    #[cfg(feature = "test-seams")]
    pub fn skip_next_surface_acquire(&mut self) {
        self.injected_acquire_failure = true;
    }

    /// Test seam: the upload thread's write counts, `None` before full init
    /// (pin P13).
    #[cfg(feature = "test-seams")]
    pub fn upload_writes(&self) -> Option<super::upload_writes::UploadWrites> {
        self.full.as_ref().map(|full| full.upload_thread.writes())
    }

    pub(super) fn acquire_present_handle(&mut self, phase: &str) -> Result<Option<PresentHandle>> {
        #[cfg(any(test, feature = "test-seams"))]
        if std::mem::take(&mut self.injected_acquire_failure) {
            return Ok(None);
        }

        if self.surface.is_none() {
            anyhow::bail!("{phase} requires a windowed renderer");
        }
        if self.surface_reconfigure_pending {
            self.reconfigure_surface();
        }

        // Times only the texture request: a pending reconfigure above is
        // renderer work, while the request is where a vsync block lands.
        // A dev build always times it: a windowed run's frame record needs it.
        let timed = cfg!(feature = "dev-tools") || self.cpu_timing.is_enabled();
        let acquire_start = timed.then(std::time::Instant::now);
        let current = self
            .surface
            .as_ref()
            .expect("surface presence checked above")
            .get_current_texture();
        self.last_acquire = acquire_start.map(|start| SurfaceWait {
            start,
            nanos: u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
        });
        let output = match current {
            wgpu::CurrentSurfaceTexture::Success(tex) => tex,
            wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                self.surface_reconfigure_pending = true;
                tex
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.reconfigure_surface();
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                log::warn!("[Renderer] surface lost during {phase}; reconfiguring");
                self.reconfigure_surface();
                return Ok(None);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                anyhow::bail!("surface validation error during {phase}");
            }
        };

        Ok(Some(PresentHandle::new(output)))
    }

    pub fn update_per_frame_uniforms(
        &mut self,
        view_proj: Mat4,
        camera_position: Vec3,
        script_time: f32,
    ) {
        // Animation clock is the level-relative `script_time` (the same clock
        // the light bridge evaluates animation curves against on the CPU). The
        // GPU scripted-light pulse, SH animation, and animated-lightmap compose
        // all wrap this via `fract(time / period + phase)`. Using wall-clock
        // here instead would desync the GPU-rendered brightness from the CPU
        // `effective_brightness` that gates shadow-pool eligibility, so the pool
        // would shadow lights other than the ones actually lit on screen.
        // Full-ready path only (per-frame uniforms feed the scene render).
        let Self {
            queue,
            full,
            specular_style,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("update_per_frame_uniforms requires full-ready renderer");
        // No level: the world-less frame still uploads group 0, with the
        // values the no-level placeholders held (no lights, no SDF atlas, no
        // direct or scatter SH, no shadowmask).
        let mut level = full.level.as_mut();

        #[cfg(not(feature = "dev-tools"))]
        let time = script_time;
        // Dev-tools: hold `time` when frozen (debug aid), else track live time so
        // toggling the freeze on holds the current animation phase.
        //
        // Freeze stops BOTH clocks together. While `freeze_time` is set, `App`
        // reads it (`renderer.freeze_time()`) and stops advancing `script_time`
        // (main.rs), so the CPU light bridge's `effective_brightness` (which
        // gates shadow-pool eligibility) and this GPU `time` uniform hold the
        // same phase. The held `frozen_time` here matches that pinned
        // `script_time`, so CPU and GPU stay aligned under freeze — no
        // animation-phase desync for a shadow debugger to chase.
        #[cfg(feature = "dev-tools")]
        let time = if full.freeze_time {
            full.frozen_time
        } else {
            full.frozen_time = script_time;
            full.frozen_time
        };
        // The per-light SDF visibility multiply is enabled whenever a baked SDF
        // atlas is loaded — the half-res target's four channels then hold valid
        // K = 4 per-light slices. With the flag clear (legacy PRL / no atlas)
        // the forward skips the upsample and treats every light fully lit.
        let mut sdf_shadow_flags: u32 = 0;
        if level
            .as_ref()
            .is_some_and(|level| level.sdf_atlas_resources.present)
        {
            sdf_shadow_flags |= SDF_SHADOW_FLAG_ATLAS_PRESENT;
        }
        // The diagnostics UI runs after this upload. Snapshot once so every
        // consumer of the mask observes a checkbox change together on the
        // following frame rather than mixing group-0's old value with live
        // post-UI state.
        full.frame_light_term_mask = full.light_term_mask;
        full.frame_indirect_scale = full.indirect_scale;
        // The style is boot state a frame-loop commit can change at any time.
        // Snapshot it with the mask so group 0, its planar copy and the mover
        // pipeline choice (main view and mirror) draw one style this frame.
        full.frame_specular_style = *specular_style;
        let data = build_uniform_data(&FrameUniforms {
            view_proj,
            camera_position,
            ambient_floor: full.ambient_floor,
            light_count: level.as_ref().map_or(0, |level| level.light_count),
            total_light_count: level.as_ref().map_or(0, |level| level.total_light_count),
            time,
            light_term_mask: full.frame_light_term_mask,
            indirect_scale: full.frame_indirect_scale,
            sdf_shadow_flags,
            sdf_shadow_mode: full.sdf_shadow_mode,
            sdf_force_visibility_one: full.sdf_force_visibility_one,
            dynamic_direct_scale: full.dynamic_direct_scale,
            has_scatter: level.as_ref().map_or(
                postretro_render_cpu::frame_uniforms::BillboardScatterMode::Unavailable,
                |level| {
                    level
                        .sh_volume_resources
                        .billboard_direct_scatter
                        .has_scatter
                },
            ),
            has_direct: level
                .as_ref()
                .is_some_and(|level| level.sh_volume_resources.direct.has_direct),
            animated_baked_light_count: level
                .as_ref()
                .map_or(0, |level| level.animated_baked_light_count as u32),
            spec_shadowmask_force_one: full.spec_shadowmask_force_one,
            static_spec_mask_present: level.as_ref().is_some_and(|level| level.shadowmask_present),
            specular_style: full.frame_specular_style,
        });
        queue.write_buffer(&full.uniform_buffer, 0, &data);
        full.planar_reflection.upload_camera(queue, &data);
        full.mesh_pass.write_viewmodel_main_uniform(queue, &data);
        full.last_camera_position = camera_position;
        full.last_view_proj = view_proj;
        if let Some(sky) = level.as_mut().and_then(|level| level.sky.as_mut()) {
            let mirror = full.planar_reflection.mirror_eye();
            sky.write_views(queue, camera_position, mirror, f64::from(time));
        }
        // Cache this frame's `time` so the skinned-mesh group-2 params uniform
        // (`MeshLightParams.time`) is written from the SAME render-clock value —
        // the scripted-light curves the mesh dynamic loop evaluates must share the
        // forward pass's animation phase (and the CPU light bridge's, which gates
        // shadow-pool eligibility). Written from this single source, never
        // recomputed at the mesh draw.
        full.mesh_dynamic_time = time;

        // Mesh dynamic-direct uniform (group 4 binding 16). The mesh reads only
        // group 0's camera fields and specular style, so its direct scale and
        // level-fixed `has_direct` flag reach it through this dedicated uniform.
        let Some(level) = level.as_mut() else {
            return;
        };
        level
            .sh_volume_resources
            .direct
            .write_dynamic_direct_params(queue, full.dynamic_direct_scale);

        // Must precede the compose and SH fragment passes (both read the descriptor buffer).
        level
            .sh_volume_resources
            .animation
            .upload_descriptors_if_dirty(queue);
    }

    /// Upload the dedicated first-person weapon view-projection. This never
    /// reads game-side view-feel state: the caller has already folded that into
    /// the world-space `MeshInstanceInput` transform and supplies the matching
    /// render-camera view matrix.
    pub fn update_viewmodel_view_projection(&mut self, aspect: f32, view_matrix: Mat4) {
        let view_projection = viewmodel_projection(aspect) * view_matrix;
        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("update_viewmodel_view_projection requires full-ready renderer");
        full.mesh_pass
            .write_viewmodel_view_projection(queue, view_projection);
    }
}

impl Renderer {
    /// Submit every write queued so far, staged and direct, ahead of the
    /// frame's own submit, and wait for nothing. A frame that follows much new
    /// work (a swap's commit) hands it to the GPU here, so the frame's draw does
    /// not queue behind it.
    ///
    /// It encodes nothing: wgpu sends the writes it holds with any submit, one
    /// of no command buffers included.
    pub fn submit_queued_writes(&self) {
        self.queue.submit(std::iter::empty());
    }

    #[cfg(feature = "dev-tools")]
    pub fn clear_debug_lines(&mut self) {
        self.full_mut().debug_lines.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewmodel_projection_maps_tight_near_and_far_planes_to_depth_range() {
        let projection = viewmodel_projection(16.0 / 9.0);
        for (distance, expected_depth) in [(VIEWMODEL_NEAR_CLIP, 0.0), (VIEWMODEL_FAR_CLIP, 1.0)] {
            let clip = projection * glam::Vec4::new(0.0, 0.0, -distance, 1.0);
            assert!(
                (clip.z / clip.w - expected_depth).abs() < 1e-5,
                "distance {distance} should map to depth {expected_depth}, got {}",
                clip.z / clip.w
            );
        }
    }

    #[test]
    fn viewmodel_world_transform_preserves_camera_space_clip_placement() {
        let projection = viewmodel_projection(16.0 / 9.0);
        let view = glam::camera::rh::view::look_at_mat4(
            Vec3::new(4.0, 2.0, 7.0),
            Vec3::new(3.0, 2.5, 6.0),
            Vec3::Y,
        );
        let camera_space_model = Mat4::from_translation(Vec3::new(0.3, -0.2, -0.6));
        let world_model = view.inverse() * camera_space_model;
        let model_point = Vec3::new(0.1, 0.05, -0.2).extend(1.0);

        let camera_space_clip = projection * camera_space_model * model_point;
        let world_space_clip = projection * view * world_model * model_point;

        assert!(
            camera_space_clip.distance(world_space_clip) < 1.0e-5,
            "world-space shading placement must preserve the dedicated viewmodel clip placement",
        );
    }
}
