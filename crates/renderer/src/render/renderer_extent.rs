// Surface and scene extents: record-only window/option setters, the once-per-frame
// commit, and the scene-target rebuild it drives.
// See: context/lib/rendering_pipeline.md §7.8

use super::*;
use postretro_render_cpu::render_extent::{
    Extent, ExtentChange, RenderExtents, RenderResolutionPolicy,
};

impl Renderer {
    /// Record a window resize. Nothing rebuilds until [`Renderer::commit_extents`];
    /// a zero dimension (minimize) is ignored.
    pub fn record_surface_size(&mut self, width: u32, height: u32) {
        self.extent_state.record_surface(width, height);
    }

    /// Record the window's scale factor (a `ScaleFactorChanged` event).
    pub fn record_scale_factor(&mut self, scale_factor: f64) {
        self.extent_state.record_scale_factor(scale_factor);
    }

    /// Record the player's render resolution, already translated at the app's
    /// render-profile chokepoint. Safe in both phases: full init builds at the
    /// recorded value, so a saved option needs no rebuild after it.
    pub fn set_render_resolution(&mut self, policy: RenderResolutionPolicy) {
        self.extent_state.record_policy(policy);
    }

    /// The extents every target is currently built at.
    pub fn render_extents(&self) -> RenderExtents {
        self.extent_state.committed()
    }

    /// The scene extent: camera and viewmodel aspect derive from it.
    pub fn scene_extent(&self) -> Extent {
        self.extent_state.committed().scene
    }

    /// Derive both extents from the recorded values and rebuild once if either
    /// changed. The binary calls this after the frame's option writes and before
    /// it builds the camera; render entries call it again, which is a no-op
    /// unless something was recorded since.
    pub fn commit_extents(&mut self) -> Option<ExtentChange> {
        let change = self.extent_state.commit();
        if let Some(change) = change {
            self.apply_extent_change(change);
        }
        // On every path, so a planar build deferred to this commit lands even
        // when the recorded size settled back on the committed scene.
        self.resume_deferred_planar_build();
        change
    }

    /// Capture renders at the offscreen renderer's surface extent (whatever it
    /// was built or resized to) at divisor 1, whatever render resolution was
    /// recorded, so captures stay comparable across machines. It pins the
    /// policy, so it is offscreen-only: on a windowed renderer it would replace
    /// the player's recorded render resolution.
    pub(super) fn commit_native_capture_extents(&mut self) {
        debug_assert!(
            self.surface.is_none(),
            "capture pins native extents only on an offscreen renderer"
        );
        self.extent_state
            .record_policy(RenderResolutionPolicy::default());
        self.commit_extents();
    }

    fn apply_extent_change(&mut self, change: ExtentChange) {
        let RenderExtents { surface, scene, .. } = change.extents;
        if change.surface_changed {
            self.surface_config.width = surface.width;
            self.surface_config.height = surface.height;
            if let Some(surface) = self.surface.as_ref() {
                surface.configure(&self.device, &self.surface_config);
                self.is_surface_configured = true;
                self.swapchain = super::memory_snapshot::swapchain_row(&self.surface_config);
                self.surface_reconfigure_pending = false;
            }
        }
        // Boot phase: the splash re-projects against the new backbuffer, and
        // full init builds every target at the committed extents.
        if self.full.is_none() {
            return;
        }
        if change.surface_changed {
            let Self { device, full, .. } = self;
            let full = full.as_mut().expect("checked above");
            full.screen_effects.resize_ui_layer(device, surface);
        }
        if change.scene_changed {
            self.rebuild_scene_targets(scene);
        }
        self.log_render_extents();
    }

    pub(super) fn log_render_extents(&self) {
        let extents = self.render_extents();
        log::info!(
            "[Renderer] render extents: surface={}x{} scene={}x{} divisor={}",
            extents.surface.width,
            extents.surface.height,
            extents.scene.width,
            extents.scene.height,
            extents.divisor,
        );
    }

    /// Recreate every scene-sized target at `scene`. No scene target reads the
    /// surface size: this is their only resize path.
    fn rebuild_scene_targets(&mut self, scene: Extent) {
        let Self { device, full, .. } = self;
        let full = full
            .as_mut()
            .expect("scene targets rebuild only on a full renderer");
        let Extent { width, height } = scene;
        let (depth_texture, depth_view) = create_depth_texture(device, width, height);
        full.depth_texture = depth_texture;
        full.depth_view = depth_view;
        full.scene_targets_generation += 1;
        full.ghost_depth = ghost_depth::GhostDepthTarget::new(device, width, height);
        // Recreate the HDR scene target before bloom so bloom can rebuild its
        // source view and resolution-dependent parameter table.
        full.screen_effects.resize(device, scene);
        full.bloom.resize(
            device,
            width,
            height,
            full.screen_effects.scene_color_texture(),
        );
        // After depth and scene colour: the fluid reflection pass's inputs
        // and its placeholder group 5 rebuild over both, with or without a
        // level installed. A live reflection target is lent to the active
        // set, so its successor reads under that set's lifetime.
        let set_lifetime = full
            .level
            .as_ref()
            .map(|level| postretro_memory::lifetime(level.id.lifetime()));
        full.fluid_surface.rebuild_scene_inputs(
            device,
            &full.depth_view,
            full.screen_effects.scene_color_view(),
        );
        drop(set_lifetime);
        // The glossy floor march reads scene depth through its own group.
        full.glossy_overlay
            .floor_mut()
            .rebuild_scene_inputs(device, &full.depth_view);
        // The SDF shadow target is half the scene.
        full.sdf_shadow_pass.resize(device, width, height);
        // Only the active set's extent-bound groups follow: its spot group 5
        // (over the SDF factor and scene depth, both just recreated), fog
        // scatter target, SDF group 1 and fluid reflection targets. A resident
        // set keeps the extent it was built at until its publish rebuilds it.
        if let Some(mut level) = full.level.take() {
            super::renderer_resources::rebuild_level_extent_groups(device, full, &mut level, scene);
            full.level = Some(level);
        }
        // The active set's glossy targets follow the new extent at the kept
        // tier, each built once.
        self.sync_glossy_target();
        // After fluid group 5 holds the new scene depth: the planar layer, its
        // group 5 and the mirror targets follow it at the new extent.
        self.rebuild_planar_layer();
    }
}
