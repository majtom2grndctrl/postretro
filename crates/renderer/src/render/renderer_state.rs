// Renderer state accessors and toggles: lighting/SDF diagnostics, freeze,
// vsync, occluder counters, and the diagnostics slider getters/setters.
// See: context/lib/rendering_pipeline.md

use super::*;

impl Renderer {
    /// Configure the square spot shadow-map resolution used by the next full
    /// renderer construction or level install. This only updates boot state: it
    /// deliberately does not rebuild live GPU resources from the setter.
    pub fn set_spot_shadow_map_resolution(&mut self, resolution: u32) {
        if resolution == 0 {
            log::warn!("[Renderer] Ignoring zero spot shadow-map resolution");
            return;
        }
        self.spot_shadow_map_resolution = resolution;
    }

    /// Spot shadow-map resolution retained for the next full construction.
    pub fn spot_shadow_map_resolution(&self) -> u32 {
        self.spot_shadow_map_resolution
    }

    /// Apply a Surface Depth tier. A bare on or off is that state at the
    /// materials' authored range.
    ///
    /// Live and allocation-free: every installed world/mover material's uniform
    /// BUFFER is rewritten in place with `queue.write_buffer`. Bind groups,
    /// bindings, and the 128-byte group-0 `Uniforms` ABI are all untouched, so
    /// nothing allocates during gameplay (`resource_management.md` §8.2) and
    /// the change needs no level reload.
    ///
    /// Movers are covered by construction: kinematic brushes draw through the
    /// same `gpu_textures` bundle the static world does.
    ///
    /// Also retained in boot state, which covers the two cases a live rewrite
    /// cannot: a change made with no level loaded (or before full init), which
    /// `install_textures` picks up when the next level's materials are built,
    /// and a full-renderer rebuild after surface recreation.
    pub fn set_surface_depth(
        &mut self,
        tier: impl Into<postretro_render_cpu::surface_depth::SurfaceDepthTier>,
    ) {
        let tier = tier.into();
        if self.surface_depth == tier {
            return;
        }
        self.surface_depth = tier;
        let Self { queue, full, .. } = self;
        // No full renderer yet (boot splash phase): there are no material
        // buffers to rewrite, and `build_full_renderer` reads the retained
        // value when it builds them.
        let Some(full) = full.as_mut() else {
            return;
        };
        // The active level's materials and any staged for the next install;
        // with neither, there is nothing to rewrite.
        let materials = full
            .level
            .iter()
            .flat_map(|level| level.gpu_textures.iter())
            .chain(
                full.pending_textures
                    .iter()
                    .flat_map(|textures| textures.gpu_textures.iter()),
            );
        let mut rewritten = 0usize;
        for gpu_texture in materials {
            rewrite_material_surface_depth(
                queue,
                &gpu_texture.uniform_buffer,
                gpu_texture.uniform_plan,
                tier,
            );
            rewritten += 1;
        }
        log::info!(
            "[Renderer] Surface Depth: {:?} at {}x range ({rewritten} materials)",
            tier.quality,
            tier.range,
        );
    }

    /// The Surface Depth tier currently applied to every installed material.
    pub fn surface_depth(&self) -> postretro_render_cpu::surface_depth::SurfaceDepthTier {
        self.surface_depth
    }

    /// Update the static bloom style used by the next scene frame. The value is
    /// retained in boot state so a later full-renderer rebuild keeps the active
    /// profile rather than silently returning to the default.
    pub fn set_bloom_render_profile(&mut self, profile: BloomRenderProfile) {
        self.queue.assert_empty("hot-reload render-profile commit");
        if self.bloom_render_profile == profile {
            return;
        }

        self.bloom_render_profile = profile;
        let Self { device, full, .. } = self;
        if let Some(full) = full.as_mut() {
            let (bloom, screen_effects) = (&mut full.bloom, &full.screen_effects);
            bloom.set_profile(device, screen_effects.scene_color_texture(), profile);
        }
    }

    /// Current static bloom style. This is CPU-only state and is valid during
    /// both the boot-splash and full-renderer phases.
    pub fn bloom_render_profile(&self) -> BloomRenderProfile {
        self.bloom_render_profile
    }

    /// Commit the mod's ghost transparency (`render.ghosts`). CPU-only boot
    /// state, so it is safe before full init and survives a full-renderer
    /// rebuild; the ghost passes read it each frame to pick a pipeline per
    /// batch, so a change needs no rebuild. A renderer never told blends.
    pub fn set_ghost_transparency(
        &mut self,
        mode: postretro_render_cpu::ghost_transparency::GhostTransparency,
    ) {
        self.ghost_transparency = mode;
    }

    /// The ghost transparency the next ghost draws use.
    pub fn ghost_transparency(
        &self,
    ) -> postretro_render_cpu::ghost_transparency::GhostTransparency {
        self.ghost_transparency
    }

    /// Commit the mod's specular style (`render.specular.style`). CPU-only
    /// boot state, so it is safe before full init and with no level loaded,
    /// survives a full-renderer rebuild, and never enters a level build's
    /// snapshot. The next group-0 upload snapshots it; forward's uniform
    /// and the mover's beauty-pipeline choice (main view and planar mirror)
    /// both read that snapshot, so a change reaches the next frame with no
    /// pipeline build or bind-group rebuild: both mover pipelines exist from
    /// full init. A renderer never told draws pixel, as frame capture does.
    pub fn set_specular_style(
        &mut self,
        style: postretro_render_cpu::frame_uniforms::SpecularStyle,
    ) {
        self.specular_style = style;
    }

    /// Commit how many sprite pixels a metre of the world holds
    /// (`render.particles.pixelsPerMeter`): the grid every sprite with the pixel
    /// look is drawn on. CPU-only boot state, so it is safe before full init and
    /// survives a full-renderer rebuild; the next frame uploads it. A renderer
    /// never told draws at the default.
    pub fn set_sprite_pixels_per_meter(&mut self, pixels_per_meter: f32) {
        self.sprite_pixels_per_meter = pixels_per_meter;
    }

    /// The specular style the next frame draws.
    pub fn specular_style(&self) -> postretro_render_cpu::frame_uniforms::SpecularStyle {
        self.specular_style
    }

    /// Runtime bloom state. `POSTRETRO_BLOOM=0` seeds this false for the
    /// manual no-bloom observation; dev-tools can then change it live.
    #[cfg(feature = "dev-tools")]
    pub fn bloom_enabled(&self) -> bool {
        self.full().bloom.enabled()
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_bloom_enabled(&mut self, enabled: bool) {
        if self.full().bloom.enabled() != enabled {
            self.full_mut().bloom.set_enabled(enabled);
            log::info!("[Renderer] Bloom: {enabled}");
        }
    }

    /// Direct setter for the `SdfShadowMode`; used by the debug-panel dropdown.
    /// Logs only on transition so spam clicks on the current mode stay quiet.
    #[cfg(feature = "dev-tools")]
    pub fn set_sdf_shadow_mode(&mut self, mode: SdfShadowMode) {
        if self.full().sdf_shadow_mode != mode {
            self.full_mut().sdf_shadow_mode = mode;
            log::info!("[Renderer] SDF shadow mode: {}", mode.label());
        }
    }

    #[cfg(feature = "dev-tools")]
    pub fn sdf_shadow_mode(&self) -> SdfShadowMode {
        self.full().sdf_shadow_mode
    }

    /// Dev toggle (panel checkbox): force per-light SDF visibility to 1.0 so
    /// the forward sdf-tag diffuse term lands unshadowed. The no-double-count
    /// A/B: forced-1.0 must reproduce the pre-change render.
    #[cfg(feature = "dev-tools")]
    pub fn set_sdf_force_visibility_one(&mut self, force: bool) {
        if self.full().sdf_force_visibility_one != force {
            self.full_mut().sdf_force_visibility_one = force;
            log::info!("[Renderer] SDF force visibility 1.0: {force}");
        }
    }

    #[cfg(feature = "dev-tools")]
    pub fn sdf_force_visibility_one(&self) -> bool {
        self.full().sdf_force_visibility_one
    }

    /// Dev toggle (panel checkbox): force static-light shadowmask visibility
    /// to 1.0 in the forward world-specular path for a pre-change visual A/B.
    #[cfg(feature = "dev-tools")]
    pub fn set_spec_shadowmask_force_one(&mut self, force: bool) {
        if self.full().spec_shadowmask_force_one != force {
            self.full_mut().spec_shadowmask_force_one = force;
            log::info!("[Renderer] Specular shadowmask force visibility 1.0: {force}");
        }
    }

    #[cfg(feature = "dev-tools")]
    pub fn spec_shadowmask_force_one(&self) -> bool {
        self.full().spec_shadowmask_force_one
    }

    #[cfg(feature = "dev-tools")]
    pub fn freeze_time(&self) -> bool {
        self.full().freeze_time
    }

    /// Pin/unpin `uniforms.time`. Used by the debug panel to freeze all
    /// curve-driven animation while diagnosing time-dependent artifacts.
    #[cfg(feature = "dev-tools")]
    pub fn set_freeze_time(&mut self, freeze: bool) {
        self.full_mut().freeze_time = freeze;
    }

    /// Most recent averaged GPU-timing window, or `None` when GPU timing is
    /// disabled / no window has elapsed yet. The debug panel reads this each
    /// frame; the underlying snapshot is overwritten every
    /// `AVG_WINDOW_SAMPLES` completed readbacks.
    #[cfg(feature = "dev-tools")]
    pub fn frame_timing_snapshot(&self) -> Option<&frame_timing::FrameTimingSnapshot> {
        self.full()
            .frame_timing
            .as_ref()
            .and_then(|t| t.last_window())
    }

    /// The GPU timing window that closed since the last call, once; `None`
    /// without GPU timing or before a full renderer.
    pub fn take_gpu_timing_window(&mut self) -> Option<frame_timing::FrameTimingSnapshot> {
        self.full
            .as_mut()?
            .frame_timing
            .as_mut()?
            .take_telemetry_window()
    }

    /// Rebuilds the swapchain via surface.configure (Alt+Shift+V diagnostic chord).
    /// `vsync_enabled` is full-phase state; the surface reconfigure is boot-phase
    /// — destructure so the boot fields and the full flag borrow disjointly.
    pub fn toggle_vsync(&mut self) -> bool {
        let Self {
            device,
            surface,
            surface_config,
            surface_reconfigure_pending,
            swapchain,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("toggle_vsync is a full-ready diagnostic path");
        full.vsync_enabled = !full.vsync_enabled;
        surface_config.present_mode =
            PresentChoice::from_vsync(full.vsync_enabled).wgpu_present_mode();
        surface
            .as_ref()
            .expect("toggle_vsync requires a windowed renderer")
            .configure(device, surface_config);
        *swapchain = super::memory_snapshot::swapchain_row(surface_config);
        *surface_reconfigure_pending = false;
        full.vsync_enabled
    }

    pub fn vsync_enabled(&self) -> bool {
        self.full().vsync_enabled
    }

    /// Camera-route playback's frame index for the frame about to record:
    /// while `Some(k)`, the lightmap drain, SH upload-copies and frame
    /// encoders each carry a `pr-frame <k> <site>` debug group (`<site>` is
    /// `lightmap`, `sh` or `frame`), so a GPU trace attributes their work to
    /// that frame and site. `None` marks nothing and leaves every encoder
    /// label as it is. Set before the frame's streaming step.
    #[cfg(feature = "dev-tools")]
    pub fn set_frame_mark(&mut self, frame: Option<u64>) {
        self.queue.set_frame_mark(frame);
    }

    /// Enables CPU stage timing for this renderer. Read once at startup by the
    /// binary; see context/lib/rendering_pipeline.md §12.
    pub fn set_cpu_timing(&mut self, gate: postretro_stage_timing::TimingGate) {
        self.cpu_timing = gate;
        self.cpu_frame = std::rc::Rc::new(postretro_stage_timing::StageFrame::new(gate));
        self.drain_cpu = std::rc::Rc::new(postretro_stage_timing::StageFrame::new(gate));
    }

    /// A frame entry's first step: its CPU stages start from the SH drains
    /// that ran for it.
    pub(super) fn begin_cpu_frame(&mut self) {
        self.cpu_frame.clear();
        self.cpu_frame.absorb(&self.drain_cpu);
        self.drain_cpu.clear();
    }

    /// CPU stage values for the frame most recently recorded (windowed or
    /// capture), including the debug-UI overlay when it ran.
    pub fn cpu_stages(
        &self,
    ) -> &postretro_stage_timing::StageFrame<super::cpu_stages::RenderStage> {
        &self.cpu_frame
    }
}

impl Renderer {
    /// Count of skinned and rigid entity occluders submitted into spot shadow
    /// slots last frame (summed across slots). The CPU-side verification for the
    /// out-of-cone acceptance criterion — an occluder the per-light cone cull
    /// rejects is never tallied here. No GPU readback.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn spot_entity_occluders_submitted(&self) -> u32 {
        self.full().spot_entity_occluders_submitted
    }

    /// Count of skinned and rigid entity occluders submitted into CUBE point-light
    /// shadow faces last frame (summed across occupied slots × 6 faces). The
    /// CPU-side verification that entity occluders render only for eligible point
    /// lights and only inside a face frustum. No GPU readback.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn cube_entity_occluders_submitted(&self) -> u32 {
        self.full().cube_entity_occluders_submitted
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn promoted_depth_cache_promoted_count(&self) -> u32 {
        self.full().promoted_depth_cache_promoted_count
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn promoted_depth_cache_world_render_skips(&self) -> u32 {
        self.full().promoted_depth_cache_world_render_skips
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn promoted_entity_occluders_submitted(&self) -> u32 {
        self.full().promoted_entity_occluders_submitted
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn ambient_floor(&self) -> f32 {
        self.full().ambient_floor
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_ambient_floor(&mut self, value: f32) {
        self.full_mut().ambient_floor = value.clamp(0.0, 1.0);
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn indirect_scale(&self) -> f32 {
        self.full().indirect_scale
    }

    /// Takes effect on the next `update_per_frame_uniforms` upload.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_indirect_scale(&mut self, value: f32) {
        self.full_mut().indirect_scale = value.clamp(0.0, 1.0);
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn dynamic_direct_scale(&self) -> f32 {
        self.full().dynamic_direct_scale
    }

    /// Takes effect on the next `update_per_frame_uniforms` upload.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_dynamic_direct_scale(&mut self, value: f32) {
        self.full_mut().dynamic_direct_scale = value.clamp(0.0, 1.0);
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn direct_sh_debug_override(&self) -> DirectShDebugOverride {
        self.full().direct_sh_debug_override
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn set_direct_sh_debug_override(&mut self, value: DirectShDebugOverride) {
        let value = DirectShDebugOverride {
            enabled: value.enabled,
            selection_index: value.selection_index,
            weight: value.weight.clamp(0.0, 1.0),
        };
        self.full_mut().direct_sh_debug_override = value;
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn animated_direct_sh_debug_override(&self) -> AnimatedDirectShDebugOverride {
        self.full().animated_direct_sh_debug_override
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn set_animated_direct_sh_debug_override(
        &mut self,
        value: AnimatedDirectShDebugOverride,
    ) {
        let value = AnimatedDirectShDebugOverride {
            enabled: value.enabled,
            light_index: value.light_index,
        };
        self.full_mut().animated_direct_sh_debug_override = value;
    }

    /// Exactness/debug oracle: bypass sampled-row gating and compose every
    /// resident row in all streamed passes on every recorded frame.
    pub fn force_full_resident_sh_compose(&self) -> bool {
        self.full().force_full_resident_sh_compose
    }

    pub fn set_force_full_resident_sh_compose(&mut self, enabled: bool) {
        self.full_mut().force_full_resident_sh_compose = enabled;
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn probe_occlusion_enabled(&self) -> bool {
        self.full().probe_occlusion_enabled
    }

    /// Takes effect immediately for the SH grid uniform and persists across
    /// level reloads because `install_level_geometry` seeds rebuilt resources
    /// from this renderer state.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_probe_occlusion_enabled(&mut self, enabled: bool) {
        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("set_probe_occlusion_enabled is a full-ready path");
        let Some(level) = full.level.as_mut() else {
            return;
        };
        if full.probe_occlusion_enabled != enabled {
            full.probe_occlusion_enabled = enabled;
            level
                .sh_volume_resources
                .set_probe_occlusion_enabled(queue, enabled);
            log::info!("[Renderer] Probe Occlusion: {enabled}");
        }
    }

    // --- Task 7: SDF / Fog quality-slider seams ---
    //
    // The SDF knobs live on `SdfShadowPass.tuning` — pure uniform scalars
    // packed each frame in `pack_params_bytes` (no resource rebuild). The fog
    // knobs split: `step_size` is a per-frame uniform repacked in
    // `upload_params`; `fog_pixel_scale` is a resource-rebuild knob already
    // owned by `set_fog_pixel_scale` above.

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn sdf_max_march_steps(&self) -> u32 {
        self.full().sdf_shadow_pass.tuning().max_march_steps
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_sdf_max_march_steps(&mut self, steps: u32) {
        self.full_mut().sdf_shadow_pass.set_max_march_steps(steps);
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn sdf_open_space_skip_threshold(&self) -> f32 {
        self.full()
            .sdf_shadow_pass
            .tuning()
            .open_space_skip_threshold
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_sdf_open_space_skip_threshold(&mut self, threshold: f32) {
        self.full_mut()
            .sdf_shadow_pass
            .set_open_space_skip_threshold(threshold);
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn sdf_penumbra_k(&self) -> f32 {
        self.full().sdf_shadow_pass.tuning().penumbra_k
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_sdf_penumbra_k(&mut self, k: f32) {
        self.full_mut().sdf_shadow_pass.set_penumbra_k(k);
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn sdf_surface_bias(&self) -> f32 {
        self.full().sdf_shadow_pass.tuning().surface_bias
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_sdf_surface_bias(&mut self, bias: f32) {
        self.full_mut().sdf_shadow_pass.set_surface_bias(bias);
    }

    /// Current per-frame fog raymarch step size (world units). Read by the
    /// debug-UI slider on first draw so it shows the live value rather than
    /// the construction default.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn fog_step_size(&self) -> f32 {
        self.full().fog.step_size
    }

    /// Update the fog raymarch step size in place. `FogPass.step_size` is
    /// read by `upload_params` on the next frame, so this is a pure uniform
    /// write — no resource rebuild. Clamped to a positive minimum to guard
    /// against a runaway slider stalling the raymarch.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_fog_step_size(&mut self, step_size: f32) {
        self.full_mut().fog.step_size = step_size.max(0.01);
    }

    // Fluid reflection march tuning: dev-only, never player-facing. Each
    // setter replaces one knob of the reflection pass's uniform, which
    // uploads on the next frame only if it changed; none rebuilds a bind
    // group or the reflection target, or compiles anything.

    /// Steps per screen-space reflection ray.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn reflection_march_step_budget(&self) -> u32 {
        self.full()
            .fluid_surface
            .reflection_march_tuning()
            .step_budget
    }

    /// Set the steps per reflection ray (at least 1).
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_reflection_march_step_budget(&mut self, step_budget: u32) {
        let fluid = &mut self.full_mut().fluid_surface;
        fluid.set_reflection_march_tuning(super::fluid_surface::FluidReflectionMarchTuning {
            step_budget,
            ..fluid.reflection_march_tuning()
        });
    }

    /// Metres of view depth a reflection hit may lie behind the depth buffer.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn reflection_march_thickness(&self) -> f32 {
        self.full()
            .fluid_surface
            .reflection_march_tuning()
            .thickness
    }

    /// Set the reflection march thickness (finite, at least 0).
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_reflection_march_thickness(&mut self, thickness: f32) {
        let fluid = &mut self.full_mut().fluid_surface;
        fluid.set_reflection_march_tuning(super::fluid_surface::FluidReflectionMarchTuning {
            thickness,
            ..fluid.reflection_march_tuning()
        });
    }

    /// Scene rows per full-resolution pixel of reflection march stride.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn reflection_march_rows_per_stride_pixel(&self) -> u32 {
        self.full()
            .fluid_surface
            .reflection_march_tuning()
            .rows_per_stride_pixel
    }

    /// Set the scene rows per pixel of reflection march stride (at least 1).
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn set_reflection_march_rows_per_stride_pixel(&mut self, rows: u32) {
        let fluid = &mut self.full_mut().fluid_surface;
        fluid.set_reflection_march_tuning(super::fluid_surface::FluidReflectionMarchTuning {
            rows_per_stride_pixel: rows,
            ..fluid.reflection_march_tuning()
        });
    }

    /// The active level's `fog_pixel_scale` — read by the debug-UI slider on
    /// first draw; with no active set, the scale a new set starts at. The
    /// setter (`set_fog_pixel_scale` above) drives a scatter-target rebuild
    /// rather than a per-frame uniform write.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn fog_pixel_scale(&self) -> u32 {
        self.full().level.as_ref().map_or_else(
            || postretro_render_cpu::fog_volume::clamp_fog_pixel_scale(0),
            |level| level.extent.fog.pixel_scale(),
        )
    }

    /// Boot-ready: the surface/device/queue/boot-splash exist and the surface is
    /// configured. The boot splash path requires only this. True immediately
    /// after `Renderer::new`, and re-true after an extent commit reconfigures the surface.
    pub fn is_boot_ready(&self) -> bool {
        self.is_surface_configured
    }

    /// Full-ready: the full renderer (pipelines, passes, resources) is built.
    /// Required by Frontend, Loading completion, Running, the UI pass, and the
    /// scene render path. Becomes true after `finish_full_init` / `ensure_full_ready`.
    pub fn is_full_ready(&self) -> bool {
        self.full.is_some()
    }

    #[allow(dead_code)]
    pub fn has_compute_cull(&self) -> bool {
        self.full()
            .level
            .as_ref()
            .is_some_and(|level| level.compute_cull.is_some())
    }
}
