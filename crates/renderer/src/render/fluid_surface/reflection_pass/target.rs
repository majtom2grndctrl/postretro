// Fluid reflection target lifecycle: the target and its depth, a level set's lent target and
// group 5, and the pass's create, resize, release, lend and take around tier and scene changes.
// See: context/lib/rendering_pipeline.md §7.3a, §10

// The parent's imports included: the target binds into group 5 and sizes by
// the kept tier.
use super::*;

/// Tests read the target back to see which texels a frame wrote; the
/// production target carries no copy usage.
const TARGET_TEST_COPY_USAGE: wgpu::TextureUsages = if cfg!(test) {
    wgpu::TextureUsages::COPY_SRC
} else {
    wgpu::TextureUsages::empty()
};

/// The reflection target and the pass's own depth, at the target's extent.
/// The depth orders fluid against fluid, so the nearest surface owns a texel;
/// scene depth never occludes, so water hidden behind an object standing in
/// it is still shaded.
pub(super) struct FluidReflectionTarget {
    /// Held beside `view` so the ledger row lives as long as the view keeps
    /// the texture's memory.
    _texture: GpuTexture,
    pub(super) view: wgpu::TextureView,
    /// Held beside `depth_view`, as `_texture` is.
    _depth: GpuTexture,
    pub(super) depth_view: wgpu::TextureView,
    pub(super) extent: (u32, u32),
}

impl FluidReflectionTarget {
    pub(super) fn new(device: &GpuDevice, extent: (u32, u32)) -> Self {
        // Claimed here, not by the callers: a resize and a tier change
        // create it with no family of their own open.
        let _claim = postretro_memory::family(postretro_memory::Family::Fluid);
        let size = wgpu::Extent3d {
            width: extent.0,
            height: extent.1,
            depth_or_array_layers: 1,
        };
        let texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Fluid Reflection Target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FLUID_REFLECTION_TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | TARGET_TEST_COPY_USAGE,
            view_formats: &[],
        });
        let depth = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Fluid Reflection Depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            _texture: texture,
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            _depth: depth,
            extent,
        }
    }
}

/// A level set's reflection target and the fluid group 5 built over it,
/// held by the set while another set is active.
pub(in crate::render::fluid_surface) struct LentReflectionTarget {
    target: FluidReflectionTarget,
    group: wgpu::BindGroup,
}

/// A level set's own reflection target at `extent` and the group 5 over it
/// and `scene_depth`, built on any thread from the pass's cloned live-group
/// layout: what a publish lends to the pass, building nothing.
pub(in crate::render::fluid_surface) fn build_lent_reflection_target(
    device: &GpuDevice,
    extent: (u32, u32),
    group: &crate::render::fluid_scene_inputs::FluidSceneGroupLayout,
    scene_depth: &wgpu::TextureView,
) -> LentReflectionTarget {
    let target = FluidReflectionTarget::new(device, extent);
    let group = group.build_live_group(device, scene_depth, &target.view);
    LentReflectionTarget { target, group }
}

impl FluidSurfacePass {
    /// The reflection target extent the installed level and the kept tier
    /// call for: the tier's fraction of the scene extent on a level with a
    /// probe-bound fluid face at a tier that runs the screen-space layer,
    /// else none. Off and Low want none: at Low the reflecting variant
    /// draws the probe term over the placeholder, which reads c = 0. Probe
    /// binding is fixed at install; reflectivity, retuned live, never enters
    /// it.
    ///
    /// The reflecting variant can still draw on a level with no target.
    /// `has_probe_bound_face` comes from the per-vertex probe indices, while
    /// render-cpu's `volume_has_bound_face`, which packs reflectivity and so
    /// picks the variant, comes from the probe bindings, and the two can
    /// disagree. That draw degrades safely: its vertices carry
    /// `FLUID_REFLECTION_NO_PROBE`, so the gate shuts, and the placeholder
    /// reads c = 0.
    pub(in crate::render::fluid_surface) fn wanted_reflection_target(
        &self,
        installed: Option<&InstalledFluidSurfaces>,
    ) -> Option<(u32, u32)> {
        let probe_bound = installed.is_some_and(InstalledFluidSurfaces::has_probe_bound_face);
        if !probe_bound || !self.reflection.quality.runs_screen_space() {
            return None;
        }
        self.reflection.tier_target_extent()
    }

    /// Create, resize or release the reflection target to match `wanted`,
    /// its extent or none. Group 5 rebuilds around the change: over a new
    /// target once it exists, and over the placeholder before a released
    /// target drops, so no group 5 build references a dropped target. The
    /// extent it already has builds nothing.
    pub(in crate::render::fluid_surface) fn set_reflection_target(
        &mut self,
        device: &GpuDevice,
        wanted: Option<(u32, u32)>,
    ) {
        if wanted == self.reflection.live_target_extent() {
            return;
        }
        let released = self.reflection.target.take();
        if let Some(extent) = wanted {
            self.reflection.create_target(device, extent);
        }
        self.rebind_reflection_target(device);
        drop(released);
    }

    /// Apply the player's reflection tier. The tier it already holds builds
    /// nothing and keeps any override. Otherwise the active preset resets to
    /// the tier's: its march reaches the reflection uniform on the next
    /// change-driven upload, and the target follows its fraction: created on
    /// a level with a probe-bound face when the tier rises to medium or
    /// above, resized when the fraction changes, released at Off or Low,
    /// with group 5 and its scale rebuilt around it (over the placeholder
    /// before a released target drops). Two screen-space tiers with one
    /// fraction rebuild neither the target nor group 5, only the uniform.
    /// With no such level it only keeps the tier for the next install.
    /// Creates no pipeline and no shader module: those are built at full
    /// init, at every tier.
    pub fn set_reflection_quality(
        &mut self,
        installed: Option<&InstalledFluidSurfaces>,
        device: &GpuDevice,
        quality: FluidReflectionQuality,
    ) {
        if self.reflection.quality == quality {
            return;
        }
        self.reflection.apply_preset(quality);
        self.set_reflection_target(device, self.wanted_reflection_target(installed));
    }

    /// Override the active preset's target fraction per axis, until the next
    /// tier change resets it: the target is created, resized or released as
    /// a tier's would be, rounded up and at least 1×1. Only a tier that runs
    /// the screen-space layer has a fraction to override; elsewhere, and for
    /// a fraction outside (0, 1], it changes nothing and returns false.
    /// Creates no pipeline and no shader module.
    pub fn set_reflection_target_fraction(
        &mut self,
        installed: Option<&InstalledFluidSurfaces>,
        device: &GpuDevice,
        fraction: f32,
    ) -> bool {
        if self.reflection.fraction.is_none() || !(fraction > 0.0 && fraction <= 1.0) {
            return false;
        }
        self.reflection.fraction = Some(fraction);
        self.set_reflection_target(device, self.wanted_reflection_target(installed));
        true
    }

    /// The active preset's target fraction per axis, with any override;
    /// `None` at a tier that runs no screen-space layer.
    pub fn reflection_target_fraction(&self) -> Option<f32> {
        self.reflection.fraction
    }

    /// Rebuild group 5 over the scene depth it holds and the current target
    /// or placeholder, with the matching scale.
    fn rebind_reflection_target(&mut self, device: &GpuDevice) {
        let scene_depth = self.scene_inputs.bound_scene_depth().clone();
        self.scene_inputs
            .rebuild(device, &scene_depth, self.reflection.bound_view());
        self.scene_inputs
            .set_ssr_scale(self.reflection.target_scale());
    }

    /// Take the active set's reflection target and the group 5 over it,
    /// rebinding group 5 to the prebuilt placeholder group. Builds nothing:
    /// publishing another set hands the target back to its own set.
    pub(in crate::render::fluid_surface) fn take_reflection_target(
        &mut self,
    ) -> Option<LentReflectionTarget> {
        let target = self.reflection.target.take()?;
        let group = self.scene_inputs.live_bind_group().clone();
        self.scene_inputs
            .bind_placeholder(&self.reflection.placeholder_view);
        self.scene_inputs
            .set_ssr_scale(self.reflection.target_scale());
        Some(LentReflectionTarget { target, group })
    }

    /// Bind a just-published set's reflection target and the group 5 it
    /// holds over it, building nothing. The pass holds no target of its own
    /// here: the previous active set's was taken first.
    pub(in crate::render::fluid_surface) fn lend_reflection_target(
        &mut self,
        lent: Option<LentReflectionTarget>,
    ) {
        debug_assert!(self.reflection.target.is_none());
        let Some(LentReflectionTarget { target, group }) = lent else {
            return;
        };
        self.scene_inputs.bind_live(group, &target.view);
        self.reflection.target = Some(target);
        self.scene_inputs
            .set_ssr_scale(self.reflection.target_scale());
    }

    /// A just-published set built at another scene extent: recreate its
    /// reflection target at the kept tier's fraction of the current extent
    /// and rebuild group 5 over the current scene depth, dropping the
    /// superseded target after. Nothing without a target.
    pub(in crate::render) fn rebuild_lent_reflection_target(&mut self, device: &GpuDevice) {
        let Some(superseded) = self.reflection.target.take() else {
            return;
        };
        if let Some(extent) = self.reflection.tier_target_extent() {
            self.reflection.create_target(device, extent);
        }
        self.rebind_reflection_target(device);
        drop(superseded);
    }

    /// Match the published set's reflection target to the kept tier and the
    /// set's fluid surfaces, as a fluid install does: the extent it already
    /// has builds nothing.
    pub(in crate::render) fn reconcile_reflection_target(
        &mut self,
        installed: Option<&InstalledFluidSurfaces>,
        device: &GpuDevice,
    ) {
        self.set_reflection_target(device, self.wanted_reflection_target(installed));
    }

    /// Drop the live reflection target, rebinding group 5 to the prebuilt
    /// placeholder group first. Builds nothing: a level release frees its
    /// target this way.
    pub(in crate::render) fn release_reflection_target(&mut self) {
        let released = self.reflection.target.take();
        self.scene_inputs
            .bind_placeholder(&self.reflection.placeholder_view);
        self.scene_inputs
            .set_ssr_scale(self.reflection.target_scale());
        drop(released);
    }

    /// Follow a recreated scene depth and colour, in order: a live target is
    /// recreated at the new extent, then the reflection inputs and group 5
    /// rebuild over the new resources, so none references a superseded one.
    /// The superseded target drops only after group 5 holds its successor.
    /// The scene-target rebuild is the only caller: the frame never builds a
    /// bind group.
    pub fn rebuild_scene_inputs(
        &mut self,
        device: &GpuDevice,
        scene_depth: &wgpu::TextureView,
        scene_color: &wgpu::TextureView,
    ) {
        let superseded = self.reflection.resize(device, scene_depth, scene_color);
        self.scene_inputs.rebuild_scene(
            device,
            scene_depth,
            self.reflection.target.as_ref().map(|target| &target.view),
            &self.reflection.placeholder_view,
        );
        self.scene_inputs
            .set_ssr_scale(self.reflection.target_scale());
        drop(superseded);
    }

    /// What a level's fluid surfaces and own reflection targets bind from
    /// this pass, cloned for a level build on any thread.
    pub(crate) fn level_layout(&self) -> super::FluidLevelLayout {
        super::FluidLevelLayout {
            params_bind_group_layout: self.params_bind_group_layout.clone(),
            reflection_probe_layout: self.reflection.probe_layout().clone(),
            scene_group: self.scene_inputs.group_layout(),
        }
    }

    /// The live target's extent; `None` with only the placeholder.
    #[cfg(test)]
    pub(crate) fn reflection_target_extent(&self) -> Option<(u32, u32)> {
        self.reflection.live_target_extent()
    }

    /// Target creations since full init.
    #[cfg(test)]
    pub(crate) fn reflection_target_builds(&self) -> u32 {
        self.reflection.target_builds
    }

    /// The tier the pass keeps.
    #[cfg(test)]
    pub(crate) fn kept_reflection_quality(&self) -> FluidReflectionQuality {
        self.reflection.quality
    }

    /// What group 5's binding 2 should hold now: the live target's view, or
    /// the placeholder's.
    #[cfg(test)]
    pub(crate) fn reflection_bound_view(&self) -> &wgpu::TextureView {
        self.reflection.bound_view()
    }
}
