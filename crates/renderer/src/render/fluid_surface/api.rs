// Fluid surface renderer API: the level's probe and fluid install, per-frame fluid inputs,
// and the reflection tier and target hooks the frame and capture reach.
// See: context/lib/rendering_pipeline.md §7.3a

use super::*;

impl Renderer {
    /// Install the level's reflection probes, then its fluid surfaces over
    /// them: the main-thread oracle's half of what a level build's geometry
    /// part does. Call after `install_textures` and `install_level_geometry`
    /// (which drops the previous level's and installs its SH volume): UVs
    /// normalize by the installed diffuse dimensions, as `normalize_world_uvs`
    /// does for world faces, and faces are cut along the lattice the SH
    /// sampler now reads. `reflection_probes` is the level's section 54: it
    /// uploads when it binds any face, fluid or world, whether or not the
    /// level has fluid. Volumes without surface faces allocate no fluid
    /// resource; a level without any never opens the pass.
    pub fn install_fluid_surfaces(
        &mut self,
        volumes: &[EnvironmentVolumeRecord],
        reflection_probes: Option<&ReflectionProbesSection>,
    ) {
        self.install_fluid_surfaces_in_mode(
            volumes,
            reflection_probes,
            postretro_level_loader::ReflectionProbeStreamingMode::default(),
        );
    }

    /// [`Self::install_fluid_surfaces`] with the level's probe residency mode
    /// (`LevelWorld::reflection_probe_streaming`), which the residency report
    /// records.
    pub fn install_fluid_surfaces_in_mode(
        &mut self,
        volumes: &[EnvironmentVolumeRecord],
        reflection_probes: Option<&ReflectionProbesSection>,
        probe_mode: postretro_level_loader::ReflectionProbeStreamingMode,
    ) {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let Some(level) = full.level.as_mut() else {
            return;
        };
        let texture_dimensions =
            crate::render::renderer_models::loaded_texture_dimensions(&level.loaded_textures);
        let material_count = level.gpu_textures.len();
        let lattice = level.sh_sampler_lattice();
        let _set_lifetime = postretro_memory::lifetime(level.id.lifetime());
        let probes = postretro_memory::family(Family::ReflectionProbes);
        level.reflection_probes = full.reflection_probe_sums.level_layout().build(
            device,
            queue.raw(),
            reflection_probes,
            probe_mode,
        );
        drop(probes);
        let _fluid = postretro_memory::family(Family::Fluid);
        if let Some(glossy) = level.glossy.as_mut() {
            full.glossy_overlay.level_layout().bind_probes(
                device,
                glossy,
                level.reflection_probes.as_ref(),
            );
        }
        level.fluid_surfaces = full.fluid_surface.install(
            device,
            queue,
            volumes,
            reflection_probes,
            level.reflection_probes.as_ref(),
            &texture_dimensions,
            material_count,
            lattice.as_ref(),
        );
        // The probe load line, once the readers' level-id streams exist.
        if level.reflection_probes.is_some() {
            log::info!(
                "{}",
                crate::render::reflection_probe_residency::level_probe_report(level).log_line()
            );
        }
        // A candidate plane at a planar tier holds the planar layer from install.
        self.sync_planar_layer();
    }

    /// Every installed fluid face's world drift, one per surface face of every
    /// volume in record order (`EnvironmentVolumeRecord::surface_faces`). Call
    /// after `install_fluid_surfaces` and whenever drift re-resolves; a slice
    /// of the wrong length draws every face still.
    pub fn set_fluid_surface_drift(&mut self, drifts: &[glam::Vec3]) {
        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        if let Some(surfaces) = full
            .level
            .as_mut()
            .and_then(|level| level.fluid_surfaces.as_mut())
        {
            surfaces.set_drift(queue, drifts);
        }
    }

    /// This frame's visible fluid draws, far to near, from
    /// `FluidSurfaceRenderCollector`. Call before `render_frame_indirect`; an
    /// empty slice closes the pass.
    pub fn set_fluid_surface_draws(&mut self, draws: &[FluidSurfaceDraw]) {
        let Self { queue, full, .. } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        if let Some(surfaces) = full
            .level
            .as_mut()
            .and_then(|level| level.fluid_surfaces.as_mut())
        {
            surfaces.set_draws(queue, draws);
        }
    }

    /// Store the frame's eye fog weight (0..1): 0 while the eye is inside any
    /// fluid, else one minus the view tint's ramp. Send it every presented
    /// frame beside `set_fluid_view_tint`. Held until replaced; before the
    /// first write it is 1, so a renderer recreated mid-level still fogs.
    pub fn set_fluid_fog_weight(&mut self, weight: f32) {
        self.full_mut().fluid_surface.set_fog_weight(weight);
    }

    /// Commit the mod's fluid reflection style (`render.reflections.style`).
    /// Retained in boot state, so a full init after surface recovery keeps it,
    /// and safe before full init; it uploads before the next fluid pass, and
    /// only when it changed. A renderer never told draws pixel, the default,
    /// as frame capture does.
    pub fn set_fluid_reflection_style(
        &mut self,
        style: postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle,
    ) {
        self.fluid_reflection_style = style;
        if let Some(full) = self.full.as_mut() {
            full.fluid_surface.set_reflection_style(style);
        }
    }

    /// The reflection style the next fluid pass draws.
    pub fn fluid_reflection_style(
        &self,
    ) -> postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle {
        self.fluid_reflection_style
    }

    /// Apply the player's reflection tier (`reflection_quality`). Kept in
    /// boot state, like Surface Depth, so it works before full init and with
    /// no level: the next full init and fluid install consult it. The tier it
    /// already holds builds nothing. On a full renderer the fluid pass's
    /// reflection target follows the tier at once: created, resized or
    /// released at the tier's fraction of the current scene extent on a
    /// level with a probe-bound fluid face, with group 5 and the reflection
    /// inputs' scale rebuilt around it; Off and Low release it. The march
    /// resets to the tier's preset, any dev override dropped, and reaches
    /// the reflection uniform alone: two screen-space tiers with one
    /// fraction rebuild neither the target nor group 5. Off also turns every
    /// draw reflection-free; Low keeps the reflecting variant over the
    /// placeholder, the probe term alone. Compiles nothing: the reflection
    /// pipeline is built at full init, at every tier.
    pub fn set_reflection_quality(&mut self, quality: FluidReflectionQuality) {
        if self.reflection_quality == quality {
            return;
        }
        self.reflection_quality = quality;
        let Self { device, full, .. } = self;
        // The reflection targets are lent to the active set.
        let set_lifetime = full
            .as_ref()
            .and_then(|full| full.level.as_ref())
            .map(|level| postretro_memory::lifetime(level.id.lifetime()));
        if let Some(full) = full.as_mut() {
            full.fluid_surface.set_reflection_quality(
                full.level
                    .as_ref()
                    .and_then(|level| level.fluid_surfaces.as_ref()),
                device,
                quality,
            );
        }
        drop(set_lifetime);
        // The planar layer follows the tier: allocated at very high and ultra
        // on a level with a candidate plane, released below. Compiles nothing.
        self.sync_planar_layer();
        // D_static follows the tier: allocated above off, released at off.
        self.sync_glossy_target();
        log::info!("[Renderer] Reflection quality: {quality:?}");
    }

    /// Bring the published set's lent reflection targets in line with the
    /// kept tier and the current scene: `extent_changed` (the set was built
    /// at another extent) recreates its reflection target, planar layer and
    /// mirror targets over the current scene targets; otherwise only a tier
    /// that moved while the set was resident creates, resizes or releases
    /// them, and the extent they already have builds nothing.
    pub(in crate::render) fn reconcile_published_fluid_targets(&mut self, extent_changed: bool) {
        let Self { device, full, .. } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        if extent_changed {
            full.fluid_surface.rebuild_lent_reflection_target(device);
        }
        full.fluid_surface.reconcile_reflection_target(
            full.level
                .as_ref()
                .and_then(|level| level.fluid_surfaces.as_ref()),
            device,
        );
        if extent_changed {
            self.rebuild_planar_layer();
        } else {
            self.sync_planar_layer();
        }
    }

    /// The reflection tier the next frame draws at.
    pub fn reflection_quality(&self) -> FluidReflectionQuality {
        self.reflection_quality
    }

    /// Override the active tier's reflection target fraction per axis until
    /// the next tier change or full init resets it: the target is created,
    /// resized or released as a tier's would be (rounded up, at least 1×1).
    /// A measurement hook, never player-facing. Returns false, changing
    /// nothing, without a full renderer, at a tier that runs no screen-space
    /// layer (Off, Low), or for a fraction outside (0, 1].
    pub fn set_reflection_target_fraction(&mut self, fraction: f32) -> bool {
        let Self { device, full, .. } = self;
        // The reflection target is lent to the active set.
        let _set_lifetime = full
            .as_ref()
            .and_then(|full| full.level.as_ref())
            .map(|level| postretro_memory::lifetime(level.id.lifetime()));
        full.as_mut().is_some_and(|full| {
            full.fluid_surface.set_reflection_target_fraction(
                full.level
                    .as_ref()
                    .and_then(|level| level.fluid_surfaces.as_ref()),
                device,
                fraction,
            )
        })
    }

    /// The active tier's reflection target fraction, with any override;
    /// `None` at Off and Low or without a full renderer.
    pub fn reflection_target_fraction(&self) -> Option<f32> {
        self.full
            .as_ref()
            .and_then(|full| full.fluid_surface.reflection_target_fraction())
    }
}
