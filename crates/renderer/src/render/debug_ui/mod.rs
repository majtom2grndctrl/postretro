// Debug UI overlay: egui context, winit event bridge, diagnostics panel.
// See: context/lib/rendering_pipeline.md §12 · context/lib/input.md §5, §8 ·
// context/lib/networking.md §Testing the conditioned link (Network tab)

use winit::event::WindowEvent;
use winit::window::Window;

use super::BvhOverlayBudget;
use super::BvhOverlayColorMode;
use super::BvhOverlayDepthMode;
use super::CameraCullPath;
use super::CellOverlayState;
use super::LightTermMask;
use super::LightmapResidencyReport;
use super::LocatorDiagnostics;
use super::PortalOverlayState;
use super::Renderer;
use super::SdfShadowMode;
use super::ShStreamingLiveDiagnostics;
use super::SpatialCellSetDiagnostics;
use super::WorldWireframeMode;
use super::frame_timing::{FrameTimingSnapshot, PassTiming};
use super::sh_diagnostics::{MarkerMode, ShDiagnosticsState};

mod cpu_timing_block;
mod drain_cap_lever;
mod network_tab;
mod pending_textures;
mod planar_reflection;
mod streaming_tab;

pub use cpu_timing_block::CpuTimingPanel;
pub use drain_cap_lever::StreamingDrainCapLever;
pub use network_tab::{NetworkLagLever, NetworkSessionRole};
pub use pending_textures::PendingTextures;
pub use streaming_tab::LightmapStreamingTab;

/// GPU-side egui state. Lives on `Renderer` (the GPU boundary), constructed
/// lazily on first panel open via `Renderer::ensure_debug_ui_gpu`. The CPU
/// half (`DebugUi`) lives on `App`.
pub struct DebugUiGpu {
    pub renderer: egui_wgpu::Renderer,
}

impl DebugUiGpu {
    /// Constructs `egui_wgpu::Renderer` against the swapchain format.
    /// No depth attachment, no MSAA, no dithering — the engine renders egui
    /// as a 2D overlay after the world draw.
    pub fn new(device: &crate::render::GpuDevice, surface_format: wgpu::TextureFormat) -> Self {
        let options = egui_wgpu::RendererOptions {
            msaa_samples: 1,
            depth_stencil_format: None,
            dithering: false,
            predictable_texture_filtering: false,
        };
        Self {
            renderer: egui_wgpu::Renderer::new(device, surface_format, options),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticsTab {
    Lighting,
    Volumes,
    Performance,
    Spatial,
    Agents,
    Doors,
    Triggers,
    Streaming,
    Network,
}

impl DiagnosticsTab {
    const ALL: [Self; 9] = [
        Self::Lighting,
        Self::Volumes,
        Self::Performance,
        Self::Spatial,
        Self::Agents,
        Self::Doors,
        Self::Triggers,
        Self::Streaming,
        Self::Network,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Lighting => "Lighting",
            Self::Volumes => "Volumes",
            Self::Performance => "Performance",
            Self::Spatial => "Spatial",
            Self::Agents => "Agents",
            Self::Doors => "Doors",
            Self::Triggers => "Triggers",
            Self::Streaming => "Streaming",
            Self::Network => "Network",
        }
    }
}

/// Renderer-facing live-agent diagnostics row.
///
/// Kept free of game/entity component types so the renderer boundary receives
/// only prepared display data from the engine-side diagnostics snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentDiagnosticsRow {
    pub id: String,
    pub state: Option<String>,
    pub speed: f32,
    pub arrived: bool,
    pub blocked: bool,
    pub has_path: bool,
}

/// Renderer-facing trigger diagnostics row.
///
/// Trigger components, bindings, and entity identifiers remain engine-owned;
/// the renderer receives only this prepared CPU display snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct TriggerDiagnosticsRow {
    pub name: String,
    pub tags: String,
    /// The later pool that decided this trigger's install state, if any.
    pub pool: String,
    /// Whether `pool` selected this trigger during its install roll.
    pub pool_selected: bool,
    pub activation: String,
    pub armed: bool,
    pub latched: bool,
    pub rearm_remaining_ms: f32,
    pub occupancy: usize,
    /// Occupants the effective rule counts: what `occupancy.tag` sees.
    pub effective_occupancy: usize,
    pub on_fire: String,
    pub on_fire_resolved: bool,
    pub on_exit: String,
    pub on_exit_resolved: bool,
}

/// Renderer-facing door occluder diagnostics for one live kinematic mover.
///
/// The app prepares this from the mover's baked portal associations and live
/// phase, keeping entity components outside the renderer boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorOccluderDiagnosticsRow {
    pub id: String,
    pub mover_id: u32,
    pub sealed_portal_ids: Vec<u32>,
    pub docked_closed: bool,
}

/// Diagnostics-panel widget state. The panel binds these to renderer setters
/// each frame; default values mirror the renderer's stock values so the panel
/// reads sensibly before any user interaction has happened.
pub struct DiagnosticsState {
    pub selected_tab: DiagnosticsTab,
    pub ambient_floor: f32,
    pub indirect_scale: f32,
    /// Scale slider for the baked static-direct SH term on entities/billboards.
    /// Independent of `indirect_scale` (which scales SH indirect on every SH surface: world, fluids, movers, meshes and sprites).
    pub dynamic_direct_scale: f32,
    pub direct_sh_override_enabled: bool,
    pub direct_sh_override_selection: u32,
    pub direct_sh_override_weight: f32,
    pub animated_direct_sh_override_enabled: bool,
    pub animated_direct_sh_override_light_index: u32,
    // SDF, fog and reflection-march controls are seeded from live renderer
    // values on first draw; see the `seeded` flag below.
    pub sdf_max_march_steps: u32,
    pub sdf_open_space_skip_threshold: f32,
    pub sdf_penumbra_k: f32,
    pub sdf_surface_bias: f32,
    pub fog_step_size: f32,
    pub fog_pixel_scale: u32,
    /// Mirrors the renderer's reflection-march tuning (step budget, thickness,
    /// stride divisor): live overrides on the active tier's preset, re-read
    /// from the renderer on every draw, since a tier change resets them.
    pub reflection_march_step_budget: u32,
    pub reflection_march_thickness: f32,
    pub reflection_march_rows_per_stride_pixel: u32,
    pub spatial_wireframe_mode: WorldWireframeMode,
    pub bvh_overlay_visible: bool,
    pub bvh_color_mode: BvhOverlayColorMode,
    pub bvh_depth_mode: BvhOverlayDepthMode,
    pub bvh_budget: BvhOverlayBudget,
    pub cell_overlay_visible: bool,
    pub cell_depth_mode: BvhOverlayDepthMode,
    pub portal_overlay_visible: bool,
    pub portal_depth_mode: BvhOverlayDepthMode,
    /// Tracks whether the slider state has been seeded from the live renderer
    /// values. The first time the panel renders, it pulls current values so
    /// the sliders don't snap the world to defaults on first open.
    seeded: bool,
}

impl Default for DiagnosticsState {
    fn default() -> Self {
        let cell_overlay = CellOverlayState::default();
        let portal_overlay = PortalOverlayState::default();
        let reflection_march = super::fluid_surface::FluidReflectionMarchTuning::default();
        Self {
            selected_tab: DiagnosticsTab::Lighting,
            ambient_floor: super::DEFAULT_AMBIENT_FLOOR,
            indirect_scale: super::DEFAULT_INDIRECT_SCALE,
            dynamic_direct_scale: super::DEFAULT_DYNAMIC_DIRECT_SCALE,
            direct_sh_override_enabled: false,
            direct_sh_override_selection: 0,
            direct_sh_override_weight: 0.0,
            animated_direct_sh_override_enabled: false,
            animated_direct_sh_override_light_index: 0,
            // Placeholder values overwritten by the seed-from-renderer pass on
            // first draw (see `draw_diagnostics_panel`). Match the SDF /
            // fog defaults so the struct is still legible in isolation.
            sdf_max_march_steps: super::sdf_shadow::DEFAULT_MAX_MARCH_STEPS,
            sdf_open_space_skip_threshold: super::sdf_shadow::DEFAULT_OPEN_SPACE_SKIP_THRESHOLD,
            sdf_penumbra_k: super::sdf_shadow::DEFAULT_PENUMBRA_K,
            sdf_surface_bias: super::sdf_shadow::DEFAULT_SURFACE_BIAS_VOXELS,
            fog_step_size: postretro_render_cpu::fog_volume::DEFAULT_FOG_STEP_SIZE,
            fog_pixel_scale: 4,
            reflection_march_step_budget: reflection_march.step_budget,
            reflection_march_thickness: reflection_march.thickness,
            reflection_march_rows_per_stride_pixel: reflection_march.rows_per_stride_pixel,
            spatial_wireframe_mode: WorldWireframeMode::Off,
            bvh_overlay_visible: false,
            bvh_color_mode: BvhOverlayColorMode::CellId,
            bvh_depth_mode: BvhOverlayDepthMode::DepthTested,
            bvh_budget: BvhOverlayBudget::default(),
            cell_overlay_visible: cell_overlay.visible,
            cell_depth_mode: cell_overlay.depth_mode,
            portal_overlay_visible: portal_overlay.visible,
            portal_depth_mode: portal_overlay.depth_mode,
            seeded: false,
        }
    }
}

/// CPU-side egui state. Lives on `App` as `Option<DebugUi>`.
/// Initialized in `resumed()` (needs device `max_texture_dimension_2d`).
/// GPU half (`DebugUiGpu`) lives on `Renderer`; lazy-initialized on first panel open.
pub struct DebugUi {
    pub ctx: egui::Context,
    pub winit_state: egui_winit::State,
    visible: bool,
    pub panel_state: DiagnosticsState,
    pub sh_diagnostics_state: ShDiagnosticsState,
    /// Deltas from built frames, held until a presented frame applies them.
    pub pending_textures: PendingTextures,
}

impl DebugUi {
    pub fn new(window: &Window, max_texture_side: u32) -> Self {
        let ctx = egui::Context::default();
        let winit_state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(max_texture_side as usize),
        );
        Self {
            ctx,
            winit_state,
            visible: false,
            panel_state: DiagnosticsState::default(),
            sh_diagnostics_state: ShDiagnosticsState::from_environment(),
            pending_textures: PendingTextures::default(),
        }
    }

    pub fn on_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
    ) -> egui_winit::EventResponse {
        self.winit_state.on_window_event(window, event)
    }

    pub fn set_visible(&mut self, v: bool) {
        self.visible = v;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }
}

/// Renders the Diagnostics panel for one frame. Writes through `renderer`
/// setters when sliders / dropdowns change, so the world picks up the new
/// values on the next `update_per_frame_uniforms` upload.
///
/// `frame_timing` is the most recent averaged GPU-timing window, or `None`
/// when GPU timing is disabled. When present-but-empty (zero passes), the
/// "unavailable" line still renders — defensive against an empty
/// `pass_labels` vec slipping past construction.
///
/// `sh_streaming` and `lightmap_streaming` feed the Streaming tab; `None`
/// means the level does not stream that resource. The tab edits the lead and
/// the play drain cap levers in place for the caller to apply.
///
/// `network_lag` feeds the Network tab; `None` means no networked session. The
/// tab edits the lever in place for the caller to apply.
#[expect(
    clippy::too_many_arguments,
    reason = "Each tab receives its own prepared plain-data input at the renderer boundary."
)]
pub fn draw_diagnostics_panel(
    ctx: &egui::Context,
    state: &mut DiagnosticsState,
    sh_state: &mut ShDiagnosticsState,
    renderer: &mut Renderer,
    frame_timing: Option<&FrameTimingSnapshot>,
    cpu_timing: CpuTimingPanel<'_>,
    agent_rows: &[AgentDiagnosticsRow],
    trigger_rows: &[TriggerDiagnosticsRow],
    door_occluder_rows: &[DoorOccluderDiagnosticsRow],
    blocked_portal_ids: &[u32],
    sh_streaming: Option<&ShStreamingLiveDiagnostics>,
    lightmap_streaming: Option<LightmapStreamingTab<'_>>,
    streaming_reach: Option<&mut crate::render::StreamingReachLever>,
    drain_cap: &mut StreamingDrainCapLever,
    network_lag: Option<&mut NetworkLagLever>,
) {
    // Seed slider state from live renderer values on first draw so toggling
    // the panel open does not snap ambient floor / indirect scale to whatever
    // defaults `DiagnosticsState` was constructed with.
    if !state.seeded {
        state.ambient_floor = renderer.ambient_floor();
        state.indirect_scale = renderer.indirect_scale();
        state.dynamic_direct_scale = renderer.dynamic_direct_scale();
        let direct_override = renderer.direct_sh_debug_override();
        state.direct_sh_override_enabled = direct_override.enabled;
        state.direct_sh_override_selection = direct_override.selection_index;
        state.direct_sh_override_weight = direct_override.weight;
        let animated_direct_override = renderer.animated_direct_sh_debug_override();
        state.animated_direct_sh_override_enabled = animated_direct_override.enabled;
        state.animated_direct_sh_override_light_index = animated_direct_override.light_index;
        // Pull live SDF and fog tuning so sliders open at the
        // engine's current values, not the struct-default placeholders.
        state.sdf_max_march_steps = renderer.sdf_max_march_steps();
        state.sdf_open_space_skip_threshold = renderer.sdf_open_space_skip_threshold();
        state.sdf_penumbra_k = renderer.sdf_penumbra_k();
        state.sdf_surface_bias = renderer.sdf_surface_bias();
        state.fog_step_size = renderer.fog_step_size();
        state.fog_pixel_scale = renderer.fog_pixel_scale();
        state.spatial_wireframe_mode = renderer.world_wireframe_mode();
        let bvh_overlay = renderer.bvh_overlay_state();
        state.bvh_overlay_visible = bvh_overlay.visible;
        state.bvh_color_mode = bvh_overlay.color_mode;
        state.bvh_depth_mode = bvh_overlay.depth_mode;
        state.bvh_budget = bvh_overlay.budget;
        let cell_overlay = renderer.cell_overlay_state();
        state.cell_overlay_visible = cell_overlay.visible;
        state.cell_depth_mode = cell_overlay.depth_mode;
        let portal_overlay = renderer.portal_overlay_state();
        state.portal_overlay_visible = portal_overlay.visible;
        state.portal_depth_mode = portal_overlay.depth_mode;
        state.seeded = true;
    }
    state.spatial_wireframe_mode = renderer.world_wireframe_mode();
    // The reflection march re-reads the renderer every draw: a tier change
    // resets it to the new tier's preset, and the renderer stays the source
    // of truth, so the sliders always show the march the next frame runs.
    state.reflection_march_step_budget = renderer.reflection_march_step_budget();
    state.reflection_march_thickness = renderer.reflection_march_thickness();
    state.reflection_march_rows_per_stride_pixel =
        renderer.reflection_march_rows_per_stride_pixel();

    egui::Window::new("Diagnostics").show(ctx, |ui| {
        draw_tab_selector(ui, state);
        ui.separator();

        match state.selected_tab {
            DiagnosticsTab::Lighting => draw_lighting_tab(ui, state, renderer),
            DiagnosticsTab::Volumes => draw_volumes_tab(ui, state, sh_state, renderer),
            DiagnosticsTab::Performance => draw_performance_tab(
                ui,
                frame_timing,
                cpu_timing,
                renderer.lightmap_residency_report(),
            ),
            DiagnosticsTab::Spatial => draw_spatial_tab(ui, state, renderer),
            DiagnosticsTab::Agents => draw_agents_tab(ui, renderer, agent_rows),
            DiagnosticsTab::Doors => draw_doors_tab(ui, door_occluder_rows, blocked_portal_ids),
            DiagnosticsTab::Triggers => draw_triggers_tab(ui, trigger_rows),
            DiagnosticsTab::Streaming => streaming_tab::draw_streaming_tab(
                ui,
                renderer,
                sh_streaming,
                lightmap_streaming,
                streaming_reach,
                drain_cap,
            ),
            DiagnosticsTab::Network => network_tab::draw_network_tab(ui, renderer, network_lag),
        }
    });
}

fn draw_tab_selector(ui: &mut egui::Ui, state: &mut DiagnosticsState) {
    ui.horizontal(|ui| {
        for tab in DiagnosticsTab::ALL {
            ui.selectable_value(&mut state.selected_tab, tab, tab.label());
        }
    });
}

fn draw_lighting_tab(ui: &mut egui::Ui, state: &mut DiagnosticsState, renderer: &mut Renderer) {
    egui::CollapsingHeader::new("Lighting systems")
        .default_open(true)
        .show(ui, |ui| {
            ui.label("Ambient Floor");
            if ui
                .add(egui::Slider::new(&mut state.ambient_floor, 0.0_f32..=1.0))
                .changed()
            {
                renderer.set_ambient_floor(state.ambient_floor);
            }

            ui.label("Indirect Scale");
            if ui
                .add(egui::Slider::new(&mut state.indirect_scale, 0.0_f32..=1.0))
                .changed()
            {
                renderer.set_indirect_scale(state.indirect_scale);
            }

            // Dynamic baked-static-direct SH controls (entities + billboards).
            ui.label("Dynamic Direct Scale");
            if ui
                .add(egui::Slider::new(
                    &mut state.dynamic_direct_scale,
                    0.0_f32..=1.0,
                ))
                .changed()
            {
                renderer.set_dynamic_direct_scale(state.dynamic_direct_scale);
            }

            ui.label("Light terms");
            let mut light_term_mask = renderer.light_term_mask();
            let mut light_term_mask_changed = false;
            for term in LightTermMask::ALL_TERMS {
                let mut enabled = light_term_mask.contains(term);
                if ui.checkbox(&mut enabled, term.label()).changed() {
                    light_term_mask.set_enabled(term, enabled);
                    light_term_mask_changed = true;
                }
            }
            if light_term_mask_changed {
                renderer.set_light_term_mask(light_term_mask);
            }

            ui.separator();
            let mut direct_override = renderer.direct_sh_debug_override();
            let mut changed = false;
            if ui
                .checkbox(
                    &mut state.direct_sh_override_enabled,
                    "Direct SH Delta Override",
                )
                .changed()
            {
                direct_override.enabled = state.direct_sh_override_enabled;
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label("Selection");
                if ui
                    .add(
                        egui::DragValue::new(&mut state.direct_sh_override_selection)
                            .range(0..=255),
                    )
                    .changed()
                {
                    direct_override.selection_index = state.direct_sh_override_selection;
                    changed = true;
                }
            });
            ui.label("Direct SH Delta Weight");
            if ui
                .add(egui::Slider::new(
                    &mut state.direct_sh_override_weight,
                    0.0_f32..=1.0,
                ))
                .changed()
            {
                direct_override.weight = state.direct_sh_override_weight;
                changed = true;
            }
            if changed {
                renderer.set_direct_sh_debug_override(direct_override);
            }

            ui.separator();
            let mut animated_direct_override = renderer.animated_direct_sh_debug_override();
            let mut animated_direct_changed = false;
            if ui
                .checkbox(
                    &mut state.animated_direct_sh_override_enabled,
                    "Animated Direct SH Delta Override",
                )
                .changed()
            {
                animated_direct_override.enabled = state.animated_direct_sh_override_enabled;
                animated_direct_changed = true;
            }
            ui.horizontal(|ui| {
                ui.label("Animated Light Index");
                if ui
                    .add(
                        egui::DragValue::new(&mut state.animated_direct_sh_override_light_index)
                            .range(0..=255),
                    )
                    .changed()
                {
                    animated_direct_override.light_index =
                        state.animated_direct_sh_override_light_index;
                    animated_direct_changed = true;
                }
            });
            if animated_direct_changed {
                renderer.set_animated_direct_sh_debug_override(animated_direct_override);
            }

            let mut probe_occlusion = renderer.probe_occlusion_enabled();
            if ui
                .checkbox(&mut probe_occlusion, "Probe Occlusion")
                .changed()
            {
                renderer.set_probe_occlusion_enabled(probe_occlusion);
            }

            // Panel-only, no keyboard chord. `Off` disables the SDF factor
            // multiply (shadow-map / enemy shadows are unaffected);
            // `Visualize` swaps the shaded color for a grayscale view of
            // the static-aggregate (R) shadow factor.
            let mut sdf_mode = renderer.sdf_shadow_mode();
            let prev_sdf_mode = sdf_mode;
            egui::ComboBox::from_label("SDF Shadow Mode")
                .selected_text(sdf_mode.label())
                .show_ui(ui, |ui| {
                    for variant in SdfShadowMode::ALL_VARIANTS {
                        ui.selectable_value(&mut sdf_mode, variant, variant.label());
                    }
                });
            if sdf_mode != prev_sdf_mode {
                renderer.set_sdf_shadow_mode(sdf_mode);
            }

            // Forces per-light SDF visibility to 1.0 for no-double-count A/B
            // checks. With every SDF light fully lit, additive per-light
            // diffuse should match the unshadowed direct term. Also settable
            // headless via POSTRETRO_SDF_FORCE_VISIBILITY_ONE=1.
            let mut force_vis = renderer.sdf_force_visibility_one();
            if ui
                .checkbox(&mut force_vis, "SDF: force visibility 1.0")
                .changed()
            {
                renderer.set_sdf_force_visibility_one(force_vis);
            }

            // Forces only static-light shadowmask visibility to 1.0 for the
            // specular-shadowmask pre-change A/B. SDF and dynamic/mover paths
            // stay untouched. Also settable headless via
            // POSTRETRO_SPEC_SHADOWMASK_FORCE_ONE=1.
            let mut force_spec_shadowmask = renderer.spec_shadowmask_force_one();
            if ui
                .checkbox(
                    &mut force_spec_shadowmask,
                    "Specular shadowmask: force visibility 1.0",
                )
                .changed()
            {
                renderer.set_spec_shadowmask_force_one(force_spec_shadowmask);
            }

            // Pins `uniforms.time` so all curve-driven animation holds still.
            // Diagnostic aid: if a flickering artifact freezes too, it is
            // time/animation-driven; if it keeps moving, it is not.
            let mut frozen = renderer.freeze_time();
            if ui.checkbox(&mut frozen, "Freeze animation time").changed() {
                renderer.set_freeze_time(frozen);
            }
        });
}

fn draw_volumes_tab(
    ui: &mut egui::Ui,
    state: &mut DiagnosticsState,
    sh_state: &mut ShDiagnosticsState,
    renderer: &mut Renderer,
) {
    let has_sh = renderer.has_sh_volume();
    let delta_count = renderer.sh_delta_volumes().len();
    if !sh_state.seeded {
        if sh_state.per_light_visible.len() != delta_count {
            sh_state.per_light_visible.clear();
            sh_state.per_light_visible.resize(delta_count, false);
        }
        sh_state.seeded = true;
    }

    egui::CollapsingHeader::new("SH Volumes")
        .default_open(true)
        .show(ui, |ui| {
            if !has_sh {
                ui.label("No SH volume baked");
                return;
            }

            ui.checkbox(&mut sh_state.show_base_aabb, "Show base volume AABB");
            ui.checkbox(&mut sh_state.show_cells, "Show base-grid cells");
            ui.checkbox(&mut sh_state.show_markers, "Show per-probe markers");

            let streaming_active = renderer.sh_streaming_active();
            ui.horizontal(|ui| {
                ui.label("Marker mode");
                ui.radio_value(&mut sh_state.marker_mode, MarkerMode::Validity, "Validity");
                ui.radio_value(
                    &mut sh_state.marker_mode,
                    MarkerMode::DensityLevel,
                    "Density / scale",
                );
                ui.radio_value(&mut sh_state.marker_mode, MarkerMode::Uniform, "Uniform");
                ui.radio_value(
                    &mut sh_state.marker_mode,
                    MarkerMode::Irradiance,
                    "Irradiance",
                );
                // Residency has no meaning without a streaming session: it
                // colors markers from the renderer's own residency mirrors,
                // which only exist while one is active.
                if streaming_active {
                    ui.radio_value(
                        &mut sh_state.marker_mode,
                        MarkerMode::Residency,
                        "Residency",
                    );
                }
            });
            if sh_state.marker_mode == MarkerMode::DensityLevel {
                ui.label("L0 green · L1 yellow · L2 blue; paler = larger node");
            }
            if sh_state.marker_mode == MarkerMode::Residency {
                ui.label(
                    "Sampleable green · installed yellow · requested orange · miss red · invalid grey",
                );
            }
            if sh_state.marker_mode == MarkerMode::Irradiance && streaming_active {
                ui.label("Live indirect irradiance · cold or pending probes grey");
            }

            ui.label("Marker scale");
            ui.add(egui::Slider::new(
                &mut sh_state.marker_scale,
                0.05_f32..=2.0,
            ));

            ui.label("Overlay radius (world units)");
            ui.add(egui::Slider::new(&mut sh_state.cell_radius, 0.0_f32..=64.0));

            ui.separator();
            ui.label("Animated light delta volumes");
            if delta_count == 0 {
                ui.label("(no animated lights)");
            } else {
                if sh_state.per_light_visible.len() != delta_count {
                    sh_state.per_light_visible.resize(delta_count, false);
                }
                ui.horizontal(|ui| {
                    if ui.button("All on").clicked() {
                        sh_state.per_light_visible.fill(true);
                    }
                    if ui.button("All off").clicked() {
                        sh_state.per_light_visible.fill(false);
                    }
                });
                for (i, visible) in sh_state.per_light_visible.iter_mut().enumerate() {
                    ui.checkbox(visible, format!("Delta light #{i}"));
                }
            }
        });

    // Two feasibility classes per the plan:
    //   * Uniform scalars (SDF max march steps, open-space skip threshold,
    //     penumbra k, fog step_size) — write through to a per-frame uniform
    //     on the next dispatch / upload, no resource rebuild.
    //     Fluid reflection march steps, thickness and stride divisor
    //     join this class: the reflection uniform only.
    //   * Resolution / allocation (fog_pixel_scale) — drives
    //     `set_fog_pixel_scale`, which rebuilds the scatter target and
    //     bind group. The renderer setter is a no-op when unchanged.
    egui::CollapsingHeader::new("SDF / Fog Quality")
        .default_open(true)
        .show(ui, |ui| {
            ui.label("SDF max march steps");
            if ui
                .add(egui::Slider::new(
                    &mut state.sdf_max_march_steps,
                    16_u32..=128,
                ))
                .changed()
            {
                renderer.set_sdf_max_march_steps(state.sdf_max_march_steps);
            }

            ui.label("SDF open-space skip threshold (× SH cell)");
            if ui
                .add(egui::Slider::new(
                    &mut state.sdf_open_space_skip_threshold,
                    0.0_f32..=8.0,
                ))
                .changed()
            {
                renderer.set_sdf_open_space_skip_threshold(state.sdf_open_space_skip_threshold);
            }

            ui.label("SDF penumbra k (larger = harder shadow; light size capped at 1 voxel)");
            if ui
                .add(egui::Slider::new(&mut state.sdf_penumbra_k, 1.0_f32..=64.0))
                .changed()
            {
                renderer.set_sdf_penumbra_k(state.sdf_penumbra_k);
            }

            ui.label("SDF surface bias (× voxel, along normal)");
            if ui
                .add(egui::Slider::new(
                    &mut state.sdf_surface_bias,
                    0.0_f32..=8.0,
                ))
                .changed()
            {
                renderer.set_sdf_surface_bias(state.sdf_surface_bias);
            }

            ui.separator();

            ui.label("Fog step size (world units)");
            if ui
                .add(egui::Slider::new(&mut state.fog_step_size, 0.05_f32..=2.0))
                .changed()
            {
                renderer.set_fog_step_size(state.fog_step_size);
            }

            // fog_pixel_scale is the resource-rebuild knob: integer
            // downscale factor (1 = full res, 8 = max blocky). The
            // renderer setter is a no-op when unchanged, so dragging the
            // slider through unchanged values doesn't thrash the scatter
            // target's bind-group construction.
            ui.label("Fog pixel scale (1 = full res, higher = blockier)");
            if ui
                .add(egui::Slider::new(&mut state.fog_pixel_scale, 1_u32..=8))
                .changed()
            {
                renderer.set_fog_pixel_scale(state.fog_pixel_scale);
            }

            ui.separator();

            // Fluid reflection march: uniform scalars like the SDF knobs,
            // written on the next frame only when changed. Live overrides
            // on the active tier's preset; a tier change resets them.
            ui.label("Reflection march steps per ray");
            if ui
                .add(egui::Slider::new(
                    &mut state.reflection_march_step_budget,
                    8_u32..=256,
                ))
                .changed()
            {
                renderer.set_reflection_march_step_budget(state.reflection_march_step_budget);
            }

            ui.label("Reflection march thickness (metres behind depth)");
            if ui
                .add(egui::Slider::new(
                    &mut state.reflection_march_thickness,
                    0.01_f32..=4.0,
                ))
                .changed()
            {
                renderer.set_reflection_march_thickness(state.reflection_march_thickness);
            }

            ui.label("Reflection march stride divisor (scene rows per stride pixel)");
            if ui
                .add(egui::Slider::new(
                    &mut state.reflection_march_rows_per_stride_pixel,
                    135_u32..=2160,
                ))
                .changed()
            {
                renderer.set_reflection_march_rows_per_stride_pixel(
                    state.reflection_march_rows_per_stride_pixel,
                );
            }
        });
    planar_reflection::draw(ui, renderer);
}

/// GPU and CPU windows sit side by side but never align: the GPU window counts
/// completed readbacks, the CPU window counted in-level frames.
fn draw_performance_tab(
    ui: &mut egui::Ui,
    frame_timing: Option<&FrameTimingSnapshot>,
    cpu_timing: CpuTimingPanel<'_>,
    lightmap_residency: Option<&LightmapResidencyReport>,
) {
    cpu_timing_block::draw_cpu_timing(ui, cpu_timing);
    egui::CollapsingHeader::new("Lightmap memory")
        .default_open(true)
        .show(ui, |ui| match lightmap_residency {
            Some(report) => {
                for row in &report.allocations {
                    ui.label(residency_bytes_label(row.name, row.bytes));
                }
                ui.label(residency_bytes_label("total", report.total_bytes));
            }
            None => {
                ui.label("Lightmap memory unavailable");
            }
        });
    egui::CollapsingHeader::new("GPU Timing")
        .default_open(true)
        .show(ui, |ui| match frame_timing {
            Some(snapshot) if !snapshot.passes.is_empty() => {
                for pass in &snapshot.passes {
                    ui.label(pass_timing_label(pass, snapshot.readbacks));
                }
            }
            _ => {
                ui.label("GPU timing unavailable");
            }
        });
}

/// Same byte count the load log and capture report print, with MiB for
/// reading at a glance.
fn residency_bytes_label(name: &str, bytes: u64) -> String {
    format!(
        "{name}: {:.2} MiB ({bytes} B)",
        bytes as f64 / (1024.0 * 1024.0)
    )
}

/// `—` for a pass not sampled in the window, so it never reads as zero cost;
/// `(n/N)` when it ran in only some readbacks, since the mean is per run.
fn pass_timing_label(pass: &PassTiming, readbacks: u32) -> String {
    let label = pass.label;
    let timing = match pass.average_ms {
        Some(ms) if pass.sampled_readbacks < readbacks => {
            format!("{ms:.2} ms ({}/{readbacks})", pass.sampled_readbacks)
        }
        Some(ms) => format!("{ms:.2} ms"),
        None => "—".to_string(),
    };
    match pass.malformed_readbacks {
        0 => format!("{label}: {timing}"),
        malformed => format!("{label}: {timing}, {malformed} malformed"),
    }
}

fn agent_flags_label(row: &AgentDiagnosticsRow) -> String {
    let mut flags = Vec::new();
    if row.arrived {
        flags.push("arrived");
    }
    if row.blocked {
        flags.push("blocked");
    }
    if row.has_path {
        flags.push("has-path");
    }
    if flags.is_empty() {
        "none".to_string()
    } else {
        flags.join(", ")
    }
}

fn draw_agents_tab(ui: &mut egui::Ui, renderer: &mut Renderer, agent_rows: &[AgentDiagnosticsRow]) {
    egui::CollapsingHeader::new("Overlay layers")
        .default_open(true)
        .show(ui, |ui| {
            let overlay = renderer.agent_overlay_state();

            let mut paths = overlay.paths;
            if ui.checkbox(&mut paths, "Paths").changed() {
                renderer.set_agent_overlay_paths_enabled(paths);
            }

            let mut velocities = overlay.velocities;
            if ui.checkbox(&mut velocities, "Velocities").changed() {
                renderer.set_agent_overlay_velocities_enabled(velocities);
            }

            let mut destinations = overlay.destinations;
            if ui.checkbox(&mut destinations, "Destinations").changed() {
                renderer.set_agent_overlay_destinations_enabled(destinations);
            }

            let mut labels = overlay.labels;
            if ui.checkbox(&mut labels, "Labels").changed() {
                renderer.set_agent_overlay_labels_enabled(labels);
            }

            let mut navmesh = renderer.nav_overlay_enabled();
            if ui
                .checkbox(&mut navmesh, "Navmesh regions/portals")
                .changed()
                && navmesh != renderer.nav_overlay_enabled()
            {
                renderer.toggle_navmesh_overlay();
            }
        });

    egui::CollapsingHeader::new("Live agents")
        .default_open(true)
        .show(ui, |ui| {
            if agent_rows.is_empty() {
                ui.label("No live agents");
                return;
            }

            egui::Grid::new("agent_diagnostics_grid")
                .num_columns(4)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("ID");
                    ui.strong("State");
                    ui.strong("Speed");
                    ui.strong("Flags");
                    ui.end_row();

                    for row in agent_rows {
                        ui.label(row.id.as_str());
                        ui.label(row.state.as_deref().unwrap_or("-"));
                        ui.label(format!("{:.2}", row.speed));
                        ui.label(agent_flags_label(row));
                        ui.end_row();
                    }
                });
        });
}

fn portal_ids_label(portal_ids: &[u32]) -> String {
    if portal_ids.is_empty() {
        "-".to_string()
    } else {
        portal_ids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn draw_doors_tab(
    ui: &mut egui::Ui,
    door_occluder_rows: &[DoorOccluderDiagnosticsRow],
    blocked_portal_ids: &[u32],
) {
    egui::CollapsingHeader::new("Blocked portals this frame")
        .default_open(true)
        .show(ui, |ui| {
            if blocked_portal_ids.is_empty() {
                ui.label("None");
            } else {
                ui.label(portal_ids_label(blocked_portal_ids));
                ui.label("Highlighted as magenta portal polygons in the world view.");
            }
            ui.label(
                "Portal-walk captures (Alt+Shift+1) report blocked rejections as `blocked=N`.",
            );
        });

    egui::CollapsingHeader::new("Baked door-to-portal associations")
        .default_open(true)
        .show(ui, |ui| {
            if door_occluder_rows.is_empty() {
                ui.label("No live kinematic movers");
                return;
            }

            egui::Grid::new("door_occluder_diagnostics_grid")
                .num_columns(4)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("Entity");
                    ui.strong("Mover");
                    ui.strong("Sealed portal IDs");
                    ui.strong("Docked closed");
                    ui.end_row();

                    for row in door_occluder_rows {
                        ui.label(row.id.as_str());
                        ui.label(row.mover_id.to_string());
                        ui.label(portal_ids_label(&row.sealed_portal_ids));
                        ui.label(row.docked_closed.to_string());
                        ui.end_row();
                    }
                });
        });
}

fn trigger_event_status_label(event_name: &str, resolved: bool) -> String {
    if event_name.is_empty() {
        "-".to_string()
    } else if resolved {
        format!("{event_name} (resolved)")
    } else {
        format!("{event_name} (unresolved)")
    }
}

fn draw_triggers_tab(ui: &mut egui::Ui, trigger_rows: &[TriggerDiagnosticsRow]) {
    egui::CollapsingHeader::new("Live triggers")
        .default_open(true)
        .show(ui, |ui| {
            if trigger_rows.is_empty() {
                ui.label("No live triggers");
                return;
            }

            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                egui::Grid::new("trigger_diagnostics_grid")
                    .num_columns(12)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("Name");
                        ui.strong("Tags");
                        ui.strong("Pool");
                        ui.strong("Activation");
                        ui.strong("Armed");
                        ui.strong("Latched");
                        ui.strong("Rearm");
                        ui.strong("Occupancy");
                        ui.strong("Effective");
                        ui.strong("On fire");
                        ui.strong("On exit");
                        ui.strong("State");
                        ui.end_row();

                        for row in trigger_rows {
                            ui.label(row.name.as_str());
                            ui.label(row.tags.as_str());
                            ui.label(trigger_pool_status_label(&row.pool, row.pool_selected));
                            ui.label(row.activation.as_str());
                            ui.label(row.armed.to_string());
                            ui.label(row.latched.to_string());
                            ui.label(format!("{:.1} ms", row.rearm_remaining_ms));
                            ui.label(row.occupancy.to_string());
                            ui.label(row.effective_occupancy.to_string());
                            ui.label(trigger_event_status_label(
                                &row.on_fire,
                                row.on_fire_resolved,
                            ));
                            ui.label(trigger_event_status_label(
                                &row.on_exit,
                                row.on_exit_resolved,
                            ));
                            ui.label(if row.armed { "ready" } else { "disarmed" });
                            ui.end_row();
                        }
                    });
            });
        });
}

fn trigger_pool_status_label(pool: &str, selected: bool) -> String {
    if pool.is_empty() {
        "-".to_string()
    } else if selected {
        format!("{pool} (selected)")
    } else {
        format!("{pool} (unselected)")
    }
}

fn cell_set_diagnostic_label(value: SpatialCellSetDiagnostics, empty_note: &str) -> String {
    match value {
        SpatialCellSetDiagnostics::DrawAll => "DrawAll".to_string(),
        SpatialCellSetDiagnostics::Cells { count } if count == 0 && !empty_note.is_empty() => {
            format!("0 ({empty_note})")
        }
        SpatialCellSetDiagnostics::Cells { count } => count.to_string(),
    }
}

fn locator_child_label(child: postretro_level_loader::CellLocatorChild) -> String {
    match child {
        postretro_level_loader::CellLocatorChild::Node(index) => format!("node {index}"),
        postretro_level_loader::CellLocatorChild::Cell(index) => format!("cell {index}"),
    }
}

fn locator_path_label(trace: &postretro_level_loader::CellLocatorTrace) -> String {
    if trace.steps.is_empty() {
        return format!("root {}", locator_child_label(trace.root));
    }

    let mut parts = Vec::with_capacity(trace.steps.len() + 1);
    parts.push(format!("root {}", locator_child_label(trace.root)));
    for step in &trace.steps {
        let side = match step.selected_side {
            postretro_level_loader::CellLocatorSide::Front => "front",
            postretro_level_loader::CellLocatorSide::Back => "back",
        };
        parts.push(format!(
            "node {} {side} ({:.3}) -> {}",
            step.node_index,
            step.signed_distance,
            locator_child_label(step.selected_child)
        ));
    }
    parts.join(" | ")
}

fn draw_spatial_tab(ui: &mut egui::Ui, state: &mut DiagnosticsState, renderer: &mut Renderer) {
    egui::CollapsingHeader::new("Cell visibility")
        .default_open(true)
        .show(ui, |ui| {
            let diagnostics = renderer.spatial_diagnostics();
            egui::Grid::new("cell_visibility_diagnostics_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    ui.label("Current cell");
                    ui.label(
                        diagnostics
                            .current_cell
                            .map(|cell| cell.to_string())
                            .unwrap_or_else(|| "No level".to_string()),
                    );
                    ui.end_row();

                    ui.label("Portal-reachable drawable cells");
                    ui.label(cell_set_diagnostic_label(
                        diagnostics.portal_drawable_cells,
                        "",
                    ));
                    ui.end_row();

                    ui.label("Fog-reachable cells");
                    ui.label(cell_set_diagnostic_label(
                        diagnostics.fog_reachable_cells,
                        "fallback/all active",
                    ));
                    ui.end_row();

                    match &diagnostics.locator {
                        LocatorDiagnostics::NoLevel => {
                            ui.label("Locator status");
                            ui.label("No level");
                            ui.end_row();
                        }
                        LocatorDiagnostics::Trace(trace) => {
                            ui.label("Locator status");
                            ui.label("OK");
                            ui.end_row();

                            ui.label("Locator result");
                            ui.label(format!("cell {}", trace.result_cell));
                            ui.end_row();

                            ui.label("Locator descent path");
                            ui.label(locator_path_label(trace));
                            ui.end_row();
                        }
                    }
                });
        });

    egui::CollapsingHeader::new("BVH cull baseline (full tree walk)")
        .default_open(true)
        .show(ui, |ui| {
            let Some(diagnostics) = renderer.visibility_diagnostics() else {
                ui.label("No BVH cull data loaded");
                return;
            };

            ui.label("Would-be tree-walk cost, regardless of the active cull path.");

            egui::Grid::new("visibility_diagnostics_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    ui.label("BVH node visits");
                    ui.label(diagnostics.estimated_node_visits.to_string());
                    ui.end_row();

                    ui.label("BVH leaf tests");
                    ui.label(diagnostics.leaf_tests.to_string());
                    ui.end_row();

                    ui.label("Frustum rejects");
                    ui.label(diagnostics.frustum_rejects.to_string());
                    ui.end_row();

                    ui.label("Visible-cell rejects");
                    ui.label(diagnostics.visible_cell_rejects.to_string());
                    ui.end_row();

                    ui.label("Submitted BVH leaves");
                    ui.label(diagnostics.submitted_leaves.to_string());
                    ui.end_row();

                    ui.label("Submitted indices");
                    ui.label(diagnostics.submitted_index_count.to_string());
                    ui.end_row();

                    ui.label("Submitted bucket spans");
                    ui.label(diagnostics.submitted_bucket_spans.to_string());
                    ui.end_row();

                    ui.label("Frontier subtrees");
                    ui.label(diagnostics.frontier.frontier_subtrees.to_string());
                    ui.end_row();

                    ui.label("Frontier work");
                    ui.label(diagnostics.frontier.total_estimated_work.to_string());
                    ui.end_row();

                    ui.label("Max subtree work");
                    ui.label(diagnostics.frontier.max_subtree_work.to_string());
                    ui.end_row();

                    ui.label("Imbalance");
                    ui.label(format!("{:.2}x", diagnostics.frontier.imbalance_ratio));
                    ui.end_row();
                });
        });

    egui::CollapsingHeader::new("World triangle wireframe")
        .default_open(true)
        .show(ui, |ui| {
            let prev_mode = state.spatial_wireframe_mode;
            egui::ComboBox::from_label("Mode")
                .selected_text(state.spatial_wireframe_mode.label())
                .show_ui(ui, |ui| {
                    for mode in WorldWireframeMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.spatial_wireframe_mode, mode, mode.label());
                    }
                });
            if state.spatial_wireframe_mode != prev_mode {
                renderer.set_world_wireframe_mode(state.spatial_wireframe_mode);
            }
        });

    egui::CollapsingHeader::new("Cell bounds")
        .default_open(true)
        .show(ui, |ui| {
            if ui
                .checkbox(&mut state.cell_overlay_visible, "Show runtime cell bounds")
                .changed()
            {
                renderer.set_cell_overlay_visible(state.cell_overlay_visible);
            }

            let prev_depth_mode = state.cell_depth_mode;
            egui::ComboBox::from_label("Cell depth")
                .selected_text(state.cell_depth_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayDepthMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.cell_depth_mode, mode, mode.label());
                    }
                });
            if state.cell_depth_mode != prev_depth_mode {
                renderer.set_cell_overlay_depth_mode(state.cell_depth_mode);
            }

            ui.label("Visible: green, hidden: blue, DrawAll fallback: amber");
        });

    egui::CollapsingHeader::new("Portals")
        .default_open(true)
        .show(ui, |ui| {
            if ui
                .checkbox(&mut state.portal_overlay_visible, "Show portal edges")
                .changed()
            {
                renderer.set_portal_overlay_visible(state.portal_overlay_visible);
            }

            let prev_depth_mode = state.portal_depth_mode;
            egui::ComboBox::from_label("Portal depth")
                .selected_text(state.portal_depth_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayDepthMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.portal_depth_mode, mode, mode.label());
                    }
                });
            if state.portal_depth_mode != prev_depth_mode {
                renderer.set_portal_overlay_depth_mode(state.portal_depth_mode);
            }
        });

    egui::CollapsingHeader::new("BVH leaf AABBs")
        .default_open(true)
        .show(ui, |ui| {
            if ui
                .checkbox(
                    &mut state.bvh_overlay_visible,
                    "Show compiled BVH leaf boxes",
                )
                .changed()
            {
                renderer.set_bvh_overlay_visible(state.bvh_overlay_visible);
            }

            let prev_color_mode = state.bvh_color_mode;
            egui::ComboBox::from_label("Color")
                .selected_text(state.bvh_color_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayColorMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.bvh_color_mode, mode, mode.label());
                    }
                });
            if state.bvh_color_mode != prev_color_mode {
                renderer.set_bvh_overlay_color_mode(state.bvh_color_mode);
            }

            let prev_depth_mode = state.bvh_depth_mode;
            egui::ComboBox::from_label("Depth")
                .selected_text(state.bvh_depth_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayDepthMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.bvh_depth_mode, mode, mode.label());
                    }
                });
            if state.bvh_depth_mode != prev_depth_mode {
                renderer.set_bvh_overlay_depth_mode(state.bvh_depth_mode);
            }

            ui.separator();

            ui.label("Max boxes");
            let mut max_boxes = state.bvh_budget.max_boxes as u32;
            if ui
                .add(egui::Slider::new(&mut max_boxes, 1_u32..=4096))
                .changed()
            {
                state.bvh_budget.max_boxes = max_boxes as usize;
                renderer.set_bvh_overlay_budget(state.bvh_budget);
            }

            ui.label("Stride sampling");
            let mut stride = state.bvh_budget.stride as u32;
            if ui.add(egui::Slider::new(&mut stride, 1_u32..=64)).changed() {
                state.bvh_budget.stride = stride as usize;
                renderer.set_bvh_overlay_budget(state.bvh_budget);
            }

            if ui
                .checkbox(
                    &mut state.bvh_budget.visible_cells_only,
                    "Visible cells only",
                )
                .changed()
            {
                renderer.set_bvh_overlay_budget(state.bvh_budget);
            }
        });

    egui::CollapsingHeader::new("Camera cull")
        .default_open(true)
        .show(ui, |ui| {
            let diag = renderer.camera_cull_diagnostics();
            let (path_label, candidate_label) = match diag.path {
                CameraCullPath::Candidate { candidate_leaves } => {
                    ("Candidate (visible-cell)", candidate_leaves.to_string())
                }
                CameraCullPath::TreeWalk => ("Tree walk (whole BVH)", "n/a".to_string()),
            };
            ui.label(format!("Path: {path_label}"));
            ui.label(format!("Candidate BVH leaves: {candidate_label}"));
            ui.label(format!("Total BVH leaves: {}", diag.total_leaves));
            ui.label(format!("Submitted BVH leaves: {}", diag.submitted_leaves));
            // Candidate vs total exposes future indirect-compaction headroom.
            if let Some(candidates) = diag.candidate_leaves()
                && diag.total_leaves > 0
            {
                let pct = 100.0 * candidates as f32 / diag.total_leaves as f32;
                ui.label(format!("Candidate / total: {pct:.1}%"));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(average_ms: Option<f32>, sampled: u32, malformed: u32) -> PassTiming {
        PassTiming {
            label: "forward",
            average_ms,
            sampled_readbacks: sampled,
            malformed_readbacks: malformed,
        }
    }

    #[test]
    fn pass_timing_label_distinguishes_unsampled_partial_and_full_passes() {
        assert_eq!(pass_timing_label(&pass(None, 0, 0), 120), "forward: —");
        assert_eq!(
            pass_timing_label(&pass(Some(1.5), 60, 0), 120),
            "forward: 1.50 ms (60/120)"
        );
        assert_eq!(
            pass_timing_label(&pass(Some(1.5), 120, 0), 120),
            "forward: 1.50 ms"
        );
        assert_eq!(
            pass_timing_label(&pass(Some(1.5), 118, 2), 120),
            "forward: 1.50 ms (118/120), 2 malformed"
        );
    }

    #[test]
    fn diagnostics_state_defaults_to_lighting_tab() {
        let state = DiagnosticsState::default();

        assert_eq!(state.selected_tab, DiagnosticsTab::Lighting);
        assert_eq!(state.spatial_wireframe_mode, WorldWireframeMode::Off);
        assert!(!state.bvh_overlay_visible);
        assert_eq!(state.bvh_color_mode, BvhOverlayColorMode::CellId);
        assert_eq!(state.bvh_depth_mode, BvhOverlayDepthMode::DepthTested);
        assert_eq!(state.bvh_budget, BvhOverlayBudget::default());
        assert_eq!(
            CellOverlayState {
                visible: state.cell_overlay_visible,
                depth_mode: state.cell_depth_mode,
            },
            CellOverlayState::default(),
        );
        assert_eq!(
            PortalOverlayState {
                visible: state.portal_overlay_visible,
                depth_mode: state.portal_depth_mode,
            },
            PortalOverlayState::default(),
        );
    }

    #[test]
    fn diagnostics_tabs_expose_all_registered_tabs_without_extra_action() {
        assert_eq!(
            DiagnosticsTab::ALL,
            [
                DiagnosticsTab::Lighting,
                DiagnosticsTab::Volumes,
                DiagnosticsTab::Performance,
                DiagnosticsTab::Spatial,
                DiagnosticsTab::Agents,
                DiagnosticsTab::Doors,
                DiagnosticsTab::Triggers,
                DiagnosticsTab::Streaming,
                DiagnosticsTab::Network,
            ],
        );
        assert_eq!(DiagnosticsTab::Spatial.label(), "Spatial");
        assert_eq!(DiagnosticsTab::Agents.label(), "Agents");
        assert_eq!(DiagnosticsTab::Doors.label(), "Doors");
        assert_eq!(DiagnosticsTab::Triggers.label(), "Triggers");
        assert_eq!(DiagnosticsTab::Streaming.label(), "Streaming");
        assert_eq!(DiagnosticsTab::Network.label(), "Network");
    }

    #[test]
    fn agent_flags_label_lists_active_flags_or_none() {
        let idle = AgentDiagnosticsRow {
            id: "agent-1".to_string(),
            state: None,
            speed: 0.0,
            arrived: false,
            blocked: false,
            has_path: false,
        };
        let moving = AgentDiagnosticsRow {
            id: "agent-2".to_string(),
            state: Some("Attack".to_string()),
            speed: 3.25,
            arrived: true,
            blocked: true,
            has_path: true,
        };

        assert_eq!(agent_flags_label(&idle), "none");
        assert_eq!(agent_flags_label(&moving), "arrived, blocked, has-path");
    }

    #[test]
    fn trigger_event_status_labels_empty_and_binding_states() {
        assert_eq!(trigger_event_status_label("", false), "-");
        assert_eq!(
            trigger_event_status_label("door_open", true),
            "door_open (resolved)"
        );
        assert_eq!(
            trigger_event_status_label("missing", false),
            "missing (unresolved)"
        );
    }

    #[test]
    fn trigger_pool_status_label_marks_selected_state_and_no_pool() {
        assert_eq!(trigger_pool_status_label("", false), "-");
        assert_eq!(
            trigger_pool_status_label("closet_trap", true),
            "closet_trap (selected)"
        );
        assert_eq!(
            trigger_pool_status_label("closet_trap", false),
            "closet_trap (unselected)"
        );
    }
}
