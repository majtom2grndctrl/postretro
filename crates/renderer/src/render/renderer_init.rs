// Renderer boot-phase construction and GPU init: instance/adapter/device setup,
// surface configuration, and the boot splash. Full-phase build: `renderer_full_init.rs`.
// See: context/lib/rendering_pipeline.md

use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_create::in_family;
use postretro_memory::Family;

const MAX_OFFSCREEN_CAPTURE_DIMENSION: u32 = 8192;

/// Select the wgpu backends for this renderer instance. `WGPU_BACKEND` is an
/// opt-in diagnostic override (for example, `vulkan` or `dx12` on Windows);
/// without it the engine keeps wgpu's normal primary-backend selection.
fn renderer_backends(configured: Option<wgpu::Backends>) -> Result<wgpu::Backends> {
    match configured {
        Some(backends) if backends.is_empty() => anyhow::bail!(
            "WGPU_BACKEND did not select a valid backend; supported native diagnostic \
             choices are: vulkan (vk), dx12 (d3d12), metal (mtl), or opengl (gl)"
        ),
        Some(backends) => Ok(backends),
        None => Ok(wgpu::Backends::PRIMARY),
    }
}

fn renderer_backends_from_env() -> Result<wgpu::Backends> {
    renderer_backends(wgpu::Backends::from_env())
}

/// Release safety relies on the checked baked leaf/index mapping (§5).
/// Preserve every other wgpu build-default flag, regardless of diagnostic features.
fn renderer_instance_flags(
    debug_assertions: bool,
    override_value: Option<&std::ffi::OsStr>,
) -> wgpu::InstanceFlags {
    let mut flags = wgpu::InstanceFlags::from_build_config();
    flags.set(
        wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL,
        override_value.map_or(debug_assertions, |value| value != "0"),
    );
    flags
}

fn renderer_instance_flags_from_env() -> wgpu::InstanceFlags {
    let override_value = std::env::var_os("WGPU_VALIDATION_INDIRECT_CALL");
    let flags = renderer_instance_flags(cfg!(debug_assertions), override_value.as_deref());
    let state = if flags.contains(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL) {
        "on"
    } else {
        "off"
    };
    let source = if override_value.is_some() {
        "WGPU_VALIDATION_INDIRECT_CALL override"
    } else {
        "build default"
    };
    log::info!("[Renderer] indirect-call validation: {state} ({source})");
    flags
}

impl Renderer {
    /// Boot phase: build only the minimal GPU state needed to present the boot
    /// splash — instance, surface, adapter, device, queue, surface configuration,
    /// and the direct `BootSplashPass`. The full renderer (pipelines, lighting,
    /// shadow pools, screen effects, mesh/UI/fog passes, debug lines) is built
    /// later by `finish_full_init`, so first pixels reach the window before that
    /// heavier setup runs. See: context/lib/boot_sequence.md §1.
    ///
    /// Device creation STILL requests the full feature/limit set that eventual
    /// full init needs (`request_renderer_device`) — wgpu features can't be added
    /// after the device exists, so the request happens once, here, up front. The
    /// adapter fail-fast checks that protect hard renderer requirements (and the
    /// ones the boot splash itself relies on, e.g. an srgb-capable surface format)
    /// run here too, before the first splash draw.
    ///
    /// Geometry and textures install later via `install_level_geometry` /
    /// `install_textures`.
    ///
    /// `present` is the swapchain's present mode from the first frame: the
    /// launch choice, which only the vsync chord changes later.
    pub fn new(window: &Arc<Window>, present: PresentChoice) -> Result<Self> {
        let size = window.inner_size();
        // macOS sends no scale-factor event at launch, so read it here.
        let scale_factor = window.scale_factor();
        let backends = renderer_backends_from_env()?;
        log::info!("[Renderer] wgpu backend selection: {backends:?}");

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: renderer_instance_flags_from_env(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let surface = instance
            .create_surface(window.clone())
            .context("failed to create wgpu surface")?;

        let adapter =
            request_adapter(&instance, Some(&surface)).context("no suitable GPU adapter found")?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            log::error!(
                "[Renderer] No GPU found: drawing in software on {}, far slower than on a GPU",
                info.name
            );
        }

        let (
            device,
            queue,
            has_multi_draw_indirect,
            cube_array_supported,
            capture_adapter_identity,
            capture_gpu_timing_state,
        ) = request_renderer_device_with_capabilities(&adapter)?;
        let surface_caps = surface.get_capabilities(&adapter);
        let surface_format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(surface_caps.formats[0]);

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: present.wgpu_present_mode(),
            alpha_mode: surface_caps.alpha_modes[0],
            desired_maximum_frame_latency: 2,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &surface_config);
        log::info!(
            "[Renderer] vsync {}",
            if present.vsync() { "on" } else { "off" }
        );

        // Renderer-owned boot splash pass (clear + logo quad). Built here so the
        // splash path can present before the full renderer is exercised.
        let boot_splash = in_family(Family::Ui, || {
            splash_pass::BootSplashPass::new(&device, surface_format)
        });

        Ok(Self {
            device: device.clone(),
            queue: in_family(Family::Staging, || UploadQueue::new(&device, queue, false)),
            load_errors: in_family(Family::Debug, || {
                super::load_error_capture::LoadErrorCapture::install(&device)
            }),
            #[cfg(any(test, feature = "test-seams"))]
            injected_acquire_failure: false,
            surface: Some(surface),
            extent_state: postretro_render_cpu::render_extent::ExtentState::new(
                postretro_render_cpu::render_extent::Extent::new(size.width, size.height),
                scale_factor,
                // Native until the app applies the player's render resolution,
                // which it does before full init builds any scene target.
                postretro_render_cpu::render_extent::RenderResolutionPolicy::default(),
            ),
            swapchain: super::memory_snapshot::swapchain_row(&surface_config),
            surface_config,
            is_surface_configured: true,
            surface_reconfigure_pending: false,
            cpu_timing: postretro_stage_timing::TimingGate::OFF,
            last_acquire_nanos: None,
            sh_withdrawn: Vec::new(),
            streaming_spend: super::streaming_spend::StreamingSpend::default(),
            fit_guard: super::fit_guard::FitGuard::default(),
            cpu_frame: std::rc::Rc::default(),
            drain_cpu: std::rc::Rc::default(),
            has_multi_draw_indirect,
            cube_array_supported,
            capture_adapter_identity,
            capture_gpu_timing_state,
            bloom_render_profile: BloomRenderProfile::default(),
            fluid_reflection_style: Default::default(),
            ghost_transparency: Default::default(),
            specular_style: Default::default(),
            sprite_pixels_per_meter: postretro_render_cpu::smoke::DEFAULT_PIXELS_PER_METER,
            // High until the app applies the player's option, which it does
            // before full init.
            reflection_quality: Default::default(),
            spot_shadow_map_resolution:
                crate::lighting::spot_shadow::DEFAULT_SPOT_SHADOW_MAP_RESOLUTION,
            // The feature ships on; the switch is an escape hatch. The app
            // overwrites this from `PlayerOptions` during boot.
            surface_depth: postretro_render_cpu::surface_depth::SurfaceDepthTier::default(),
            boot_splash: Some(boot_splash),
            // Full renderer is built on the first `finish_full_init` /
            // `ensure_full_ready`, after the boot splash has presented.
            full: None,
        })
    }

    /// Build a full-ready renderer for deterministic offscreen capture. This
    /// path deliberately creates neither a window nor a `wgpu::Surface`; the
    /// scene target is the capture output and no present path is available.
    pub fn new_offscreen(capture_width: u32, capture_height: u32) -> Result<Self> {
        Self::new_offscreen_on(
            &offscreen_instance_from_env()?,
            capture_width,
            capture_height,
        )
    }

    /// `new_offscreen` on [`test_instance_from_env`].
    #[cfg(any(test, feature = "test-seams"))]
    pub fn new_offscreen_for_test(capture_width: u32, capture_height: u32) -> Result<Self> {
        Self::new_offscreen_on(&test_instance_from_env()?, capture_width, capture_height)
    }

    /// `new_offscreen_for_test` whose install-pipeline build waits, on the
    /// upload thread, until the returned handle is released or dropped. Tests hold
    /// it to observe the renderer while the build is in flight.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn new_offscreen_holding_pipeline_build(
        capture_width: u32,
        capture_height: u32,
    ) -> Result<(Self, super::install_pipelines::PipelineBuildRelease)> {
        let gate = super::install_pipelines::PipelineBuildGate::default();
        let release = gate.release_handle();
        let renderer = Self::new_offscreen_with_gate(
            &test_instance_from_env()?,
            capture_width,
            capture_height,
            Some(gate),
        )?;
        Ok((renderer, release))
    }

    /// `new_offscreen` against a caller-built instance. Tests use it to pin a
    /// backend and its options without touching process environment.
    pub(in crate::render) fn new_offscreen_on(
        instance: &wgpu::Instance,
        capture_width: u32,
        capture_height: u32,
    ) -> Result<Self> {
        Self::new_offscreen_with_gate(instance, capture_width, capture_height, None)
    }

    fn new_offscreen_with_gate(
        instance: &wgpu::Instance,
        capture_width: u32,
        capture_height: u32,
        pipeline_build_gate: Option<super::install_pipelines::PipelineBuildGate>,
    ) -> Result<Self> {
        validate_offscreen_capture_dimensions(capture_width, capture_height)?;
        let adapter = request_adapter(instance, None).context(NO_CAPTURE_ADAPTER)?;
        let (
            device,
            queue,
            has_multi_draw_indirect,
            cube_array_supported,
            capture_adapter_identity,
            capture_gpu_timing_state,
        ) = request_renderer_device_with_capabilities(&adapter)?;

        // This fixed target format makes capture bytes independent of whichever
        // swapchain formats a windowed surface happens to advertise.
        let capture_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let bloom_render_profile = BloomRenderProfile::default();
        let spot_shadow_map_resolution =
            crate::lighting::spot_shadow::DEFAULT_SPOT_SHADOW_MAP_RESOLUTION;
        // Offscreen capture is deterministic and has no player: it renders on,
        // at the materials' authored range, unless its scene says otherwise.
        let surface_depth = postretro_render_cpu::surface_depth::SurfaceDepthTier::default();
        // Capture renders at its requested resolution, divisor 1, with no
        // window scale factor.
        let extent_state = postretro_render_cpu::render_extent::ExtentState::new(
            postretro_render_cpu::render_extent::Extent::new(capture_width, capture_height),
            1.0,
            postretro_render_cpu::render_extent::RenderResolutionPolicy::default(),
        );
        let full = build_full_renderer(
            &device,
            &queue,
            capture_format,
            extent_state.committed(),
            cube_array_supported,
            bloom_render_profile,
            spot_shadow_map_resolution,
            pipeline_build_gate,
        )?;
        Ok(Self {
            device: device.clone(),
            queue: in_family(Family::Staging, || UploadQueue::new(&device, queue, true)),
            load_errors: in_family(Family::Debug, || {
                super::load_error_capture::LoadErrorCapture::install(&device)
            }),
            #[cfg(any(test, feature = "test-seams"))]
            injected_acquire_failure: false,
            surface: None,
            extent_state,
            // Retained as the renderer's common target dimensions/format store.
            // Offscreen construction never configures or accesses a surface.
            surface_config: wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: capture_format,
                width: capture_width,
                height: capture_height,
                present_mode: wgpu::PresentMode::AutoVsync,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                desired_maximum_frame_latency: 2,
                view_formats: vec![],
                color_space: wgpu::SurfaceColorSpace::Auto,
            },
            is_surface_configured: false,
            swapchain: postretro_memory::SwapchainRow::absent(
                super::memory_snapshot::OFFSCREEN_SWAPCHAIN_ABSENT,
            ),
            surface_reconfigure_pending: false,
            cpu_timing: postretro_stage_timing::TimingGate::OFF,
            last_acquire_nanos: None,
            sh_withdrawn: Vec::new(),
            streaming_spend: super::streaming_spend::StreamingSpend::default(),
            fit_guard: super::fit_guard::FitGuard::default(),
            cpu_frame: std::rc::Rc::default(),
            drain_cpu: std::rc::Rc::default(),
            has_multi_draw_indirect,
            cube_array_supported,
            capture_adapter_identity,
            capture_gpu_timing_state,
            bloom_render_profile,
            // Capture loads no manifest: pixel-style reflections.
            fluid_reflection_style: Default::default(),
            // Capture loads no manifest: blended ghosts.
            ghost_transparency: Default::default(),
            // Capture loads no manifest: pixel-style highlights until its
            // scene's `specular_style` says otherwise.
            specular_style: Default::default(),
            sprite_pixels_per_meter: postretro_render_cpu::smoke::DEFAULT_PIXELS_PER_METER,
            // Capture has no player: the default tier, high, which the fluid
            // pass was built at.
            reflection_quality: Default::default(),
            spot_shadow_map_resolution,
            surface_depth,
            boot_splash: None,
            full: Some(Box::new(full)),
        })
    }

    /// Build (or rebuild) the full renderer from current boot state. Idempotent
    /// across surface recreation: any existing `FullRenderer` is dropped (its GPU
    /// resources released) and a fresh one built at the committed extents,
    /// so a suspend→resume that recreates the surface can re-run completion
    /// without re-running app-side deferred session init. Builds with no level
    /// loaded; level data installs later via `install_level_geometry`.
    ///
    /// No raw wgpu handles cross the app boundary — the app calls this; the
    /// renderer stays the sole GPU owner.
    pub fn finish_full_init(&mut self) -> Result<()> {
        // Take any recorded resize, scale or render-resolution change first, so
        // the full renderer builds once at the final extents.
        self.commit_extents();
        let full = build_full_renderer(
            &self.device,
            self.queue.raw(),
            self.surface_config.format,
            self.extent_state.committed(),
            self.cube_array_supported,
            self.bloom_render_profile,
            self.spot_shadow_map_resolution,
            None,
        )?;
        self.full = Some(Box::new(full));
        // Full init keeps the launch present mode the surface was built with.
        self.full_mut().vsync_enabled =
            self.surface_config.present_mode == PresentChoice::Vsync.wgpu_present_mode();
        // The rebuilt fluid pass starts at the default style; hand it the
        // committed one, which uploads before its first pass.
        self.set_fluid_reflection_style(self.fluid_reflection_style);
        // And at the default tier; hand it the kept one. No level is
        // installed yet, so this allocates no target: the first fluid
        // install consults the tier, and at Off or Low keeps the
        // placeholder. The pass starts at the default tier's preset, so a
        // kept default tier keeps its march; any other resets it to its own.
        let quality = self.reflection_quality;
        let Self { device, full, .. } = self;
        // A freshly built full renderer holds no level set, so no fluid.
        full.as_mut()
            .expect("full renderer was just built")
            .fluid_surface
            .set_reflection_quality(None, device, quality);
        self.queue.enable();
        self.log_render_extents();
        log::info!("[Renderer] Full renderer initialization complete");
        Ok(())
    }

    /// Hand off the full renderer's upload thread for a poll-and-join
    /// retirement, before the renderer is torn down (suspend). Its queue
    /// closes: jobs already queued (an unfinished install-pipeline build
    /// included) finish on this device into dropped receivers, so nothing
    /// from it reaches a resumed renderer, which builds its own set.
    /// `None` without a full renderer or once taken.
    pub fn take_upload_retirement(&mut self) -> Option<UploadRetirement> {
        self.full.as_mut()?.upload_thread.take_retirement()
    }

    /// Ensure the full renderer exists. No-op when already full-ready, so callers
    /// on full-ready-gated paths can call it unconditionally. The boot→content
    /// handoff calls this before clearing the splash and before any Frontend /
    /// Loading-completion / Running / UI / scene path runs.
    pub fn ensure_full_ready(&mut self) -> Result<()> {
        if self.full.is_none() {
            self.finish_full_init()?;
        }
        Ok(())
    }
}

/// Callers match its first clause to tell a machine without an adapter apart.
const NO_CAPTURE_ADAPTER: &str = if cfg!(target_os = "linux") {
    "frame capture requires a GPU adapter; on a machine with no GPU, install Mesa's \
     software Vulkan driver (`mesa-vulkan-drivers` on Debian and Ubuntu)"
} else {
    "frame capture requires a GPU adapter"
};

/// The platform's first adapter, unless that one draws in software and the
/// machine also has a GPU: drivers enumerate in no promised order.
fn request_adapter(
    instance: &wgpu::Instance,
    compatible_surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, wgpu::RequestAdapterError> {
    let request = |power_preference| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface,
            force_fallback_adapter: false,
            // Bucketing is browser anti-fingerprinting; it would clamp the
            // adapter limits the device request relies on. False is wgpu's
            // default, spelled out because the struct literal needs it.
            apply_limit_buckets: false,
        }))
    };
    let first = request(wgpu::PowerPreference::default())?;
    if first.get_info().device_type != wgpu::DeviceType::Cpu {
        return Ok(first);
    }
    // This preference ranks every GPU above a software adapter.
    Ok(request(wgpu::PowerPreference::HighPerformance).unwrap_or(first))
}

fn offscreen_instance_from_env() -> Result<wgpu::Instance> {
    let backends = renderer_backends_from_env()?;
    log::info!("[Renderer] wgpu backend selection: {backends:?}");
    Ok(wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: renderer_instance_flags_from_env(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    }))
}

/// [`offscreen_instance_from_env`] without shader debug info, which no test
/// reads. Writing it counts each shader statement's line from the top of its
/// source, about a third of the time a debug build takes to make a renderer. On
/// Vulkan the flag also routes the driver layers' messages to the log; wgpu's own
/// validation stays on.
#[cfg(any(test, feature = "test-seams"))]
fn test_instance_from_env() -> Result<wgpu::Instance> {
    Ok(wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: renderer_backends_from_env()?,
        flags: renderer_instance_flags_from_env() - wgpu::InstanceFlags::DEBUG,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    }))
}

fn validate_offscreen_capture_dimensions(capture_width: u32, capture_height: u32) -> Result<()> {
    if capture_width == 0 || capture_height == 0 {
        anyhow::bail!("offscreen capture dimensions must be non-zero");
    }
    if capture_width > MAX_OFFSCREEN_CAPTURE_DIMENSION
        || capture_height > MAX_OFFSCREEN_CAPTURE_DIMENSION
    {
        anyhow::bail!(
            "offscreen capture dimensions must not exceed {MAX_OFFSCREEN_CAPTURE_DIMENSION}"
        );
    }
    Ok(())
}

/// Request the renderer's complete device feature/limit set and derive the
/// adapter capabilities that full initialization needs. Both windowed and
/// surfaceless construction use this path so capture cannot accidentally get a
/// reduced device contract.
fn request_renderer_device_with_capabilities(
    adapter: &wgpu::Adapter,
) -> Result<(
    GpuDevice,
    wgpu::Queue,
    bool,
    bool,
    CaptureAdapterIdentity,
    CaptureGpuTimingState,
)> {
    let adapter_info = adapter.get_info();
    log::info!(
        "[Renderer] GPU adapter: {} (backend={:?}, type={:?}, vendor=0x{:04x}, \
         device=0x{:04x}, driver={} {})",
        adapter_info.name,
        adapter_info.backend,
        adapter_info.device_type,
        adapter_info.vendor,
        adapter_info.device,
        adapter_info.driver,
        adapter_info.driver_info,
    );

    let downlevel = adapter.get_downlevel_capabilities();
    let has_multi_draw_indirect = downlevel
        .flags
        .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION);
    if has_multi_draw_indirect {
        log::info!("[Renderer] Indirect execution supported (multi_draw_indexed_indirect)");
    } else {
        log::info!(
            "[Renderer] Indirect execution not supported — using singular draw_indexed_indirect fallback"
        );
    }

    // Cube-array support gates the dynamic point-light shadow pool. Absent →
    // the cube pool is disabled (None) and point shadows are cleanly off; the
    // spot path is entirely unaffected (no panic, no validation error).
    let cube_array_supported = downlevel
        .flags
        .contains(wgpu::DownlevelFlags::CUBE_ARRAY_TEXTURES);
    if cube_array_supported {
        log::info!("[Renderer] Cube-array textures supported (dynamic point shadows enabled)");
    } else {
        log::info!(
            "[Renderer] Cube-array textures unsupported — dynamic point-light shadows disabled"
        );
    }

    // FrameTiming=None → zero runtime cost when timing isn't requested or supported.
    let capture_adapter_identity = CaptureAdapterIdentity {
        name: adapter_info.name.clone(),
        backend: format!("{:?}", adapter_info.backend),
        device_type: format!("{:?}", adapter_info.device_type),
        driver: format!("{} {}", adapter_info.driver, adapter_info.driver_info)
            .trim()
            .to_string(),
        software: adapter_info.device_type == wgpu::DeviceType::Cpu,
    };
    let adapter_features = adapter.features();
    let gpu_timing_requested = std::env::var("POSTRETRO_GPU_TIMING").ok().as_deref() == Some("1");
    let gpu_timing_supported = gpu_timing_features_supported(adapter_features);
    let enable_gpu_timing = gpu_timing_requested && gpu_timing_supported;
    let capture_gpu_timing_state =
        capture_gpu_timing_state(gpu_timing_requested, gpu_timing_supported);
    // BC5-compressed normal maps are a hard requirement (not optional like
    // GPU timing): the .prm baker emits BC5 normal slots unconditionally.
    let (device, queue) = request_renderer_device(
        adapter,
        cube_array_supported,
        enable_gpu_timing,
        gpu_timing_requested,
        gpu_timing_supported,
    )?;
    device.set_device_lost_callback(|reason, message| {
        log::error!("[Renderer] GPU device lost ({reason:?}): {message}");
    });

    Ok((
        device,
        queue,
        has_multi_draw_indirect,
        cube_array_supported,
        capture_adapter_identity,
        capture_gpu_timing_state,
    ))
}

fn capture_gpu_timing_state(
    gpu_timing_requested: bool,
    gpu_timing_supported: bool,
) -> CaptureGpuTimingState {
    if !gpu_timing_requested {
        return CaptureGpuTimingState::NotRequested;
    }
    if !gpu_timing_supported {
        return CaptureGpuTimingState::Unsupported;
    }

    // The debug UI's snapshot accessor is a dev-tools diagnostic seam, and
    // capture keeps plain builds reporting that boundary instead of treating
    // a window it does not read as a zero-cost measurement. Telemetry reads
    // windows in every build through `take_gpu_timing_window`.
    #[cfg(feature = "dev-tools")]
    {
        CaptureGpuTimingState::Active
    }
    #[cfg(not(feature = "dev-tools"))]
    {
        CaptureGpuTimingState::PlainBuildUnavailable
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    #[test]
    fn indirect_validation_policy_changes_only_its_bit_for_every_build_and_override() {
        let bit = wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL;
        let other_defaults = wgpu::InstanceFlags::from_build_config() & !bit;
        for debug in [false, true] {
            for (value, expected) in [
                (None, debug),
                (Some("0"), false),
                (Some("1"), true),
                (Some(""), true),
                (Some("false"), true),
                (Some("00"), true),
            ] {
                let flags = super::renderer_instance_flags(debug, value.map(OsStr::new));
                assert_eq!(
                    flags.contains(bit),
                    expected,
                    "debug={debug}, override={value:?}"
                );
                assert_eq!(
                    flags & !bit,
                    other_defaults,
                    "debug={debug}, override={value:?}"
                );
            }
        }
        assert_eq!(
            super::renderer_instance_flags(cfg!(debug_assertions), None).contains(bit),
            cfg!(debug_assertions),
        );
    }
    use super::*;

    #[test]
    fn capture_timing_state_prioritizes_request_and_adapter_capability() {
        assert_eq!(
            capture_gpu_timing_state(false, true),
            CaptureGpuTimingState::NotRequested
        );
        assert_eq!(
            capture_gpu_timing_state(true, false),
            CaptureGpuTimingState::Unsupported
        );
        #[cfg(feature = "dev-tools")]
        assert_eq!(
            capture_gpu_timing_state(true, true),
            CaptureGpuTimingState::Active
        );
        #[cfg(not(feature = "dev-tools"))]
        assert_eq!(
            capture_gpu_timing_state(true, true),
            CaptureGpuTimingState::PlainBuildUnavailable
        );
    }

    #[test]
    fn offscreen_capture_dimensions_require_non_zero_sizes_within_the_texture_limit() {
        assert!(validate_offscreen_capture_dimensions(1, 1).is_ok());
        assert!(
            validate_offscreen_capture_dimensions(
                MAX_OFFSCREEN_CAPTURE_DIMENSION,
                MAX_OFFSCREEN_CAPTURE_DIMENSION,
            )
            .is_ok()
        );

        assert_eq!(
            validate_offscreen_capture_dimensions(0, 1)
                .unwrap_err()
                .to_string(),
            "offscreen capture dimensions must be non-zero"
        );
        assert_eq!(
            validate_offscreen_capture_dimensions(MAX_OFFSCREEN_CAPTURE_DIMENSION + 1, 1)
                .unwrap_err()
                .to_string(),
            "offscreen capture dimensions must not exceed 8192"
        );
        assert_eq!(
            validate_offscreen_capture_dimensions(1, MAX_OFFSCREEN_CAPTURE_DIMENSION + 1)
                .unwrap_err()
                .to_string(),
            "offscreen capture dimensions must not exceed 8192"
        );
    }

    #[test]
    fn renderer_backends_honor_explicit_override_or_primary_default() {
        assert_eq!(
            renderer_backends(Some(wgpu::Backends::VULKAN)).unwrap(),
            wgpu::Backends::VULKAN
        );
        assert_eq!(
            renderer_backends(Some(wgpu::Backends::DX12)).unwrap(),
            wgpu::Backends::DX12
        );
        assert_eq!(renderer_backends(None).unwrap(), wgpu::Backends::PRIMARY);
    }

    #[test]
    fn renderer_backends_reject_empty_override() {
        assert!(
            renderer_backends(Some(wgpu::Backends::empty()))
                .unwrap_err()
                .to_string()
                .contains("WGPU_BACKEND did not select a valid backend")
        );
    }
}
