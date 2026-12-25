// Fluid surfaces: environment-volume surface faces drawn translucent,
// two-sided and moving in whole texels, each plane in the sorted stage's order.
// Submodules: the pipeline state (`fluid_surface/pipeline.rs`), the renderer
// API (`fluid_surface/api.rs`), the level install (`fluid_surface/install.rs`),
// the screen-space reflection pass (`fluid_surface/reflection_pass.rs`) and
// planar routing (`fluid_surface/planar_routing.rs`: per-draw plane split, planar group 5).
// The live-lighting sums pass and the probes it reads are the level's
// (`reflection_probe_sums.rs`, `reflection_probe_resources.rs`).
// See: context/lib/rendering_pipeline.md §7.3a

use crate::render::GpuDevice;
use crate::render::gpu_create::GpuCreate;
use postretro_memory::Family;
use std::num::NonZeroU64;

use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
#[cfg(test)]
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_render_cpu::fluid_surface::prepared::{
    PreparedFluidSurfaces, prepare_fluid_surfaces,
};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::{
    FLUID_DRIFT_RATE_STRIDE, FLUID_PARAMS_WINDOW_BYTES, FLUID_PROBE_INDEX_STRIDE,
    FLUID_SURFACE_VERTEX_STRIDE, FluidGridLattice, FluidShaderVariant, FluidSurfaceDraw,
    slot_window,
};
use postretro_render_cpu::frame_uniforms::LightTermMask;

use super::fluid_reflection_probes::fluid_probe_bind_group_layout_entries;
use super::reflection_probe_resources::ReflectionProbeResources;

#[cfg(test)]
pub(crate) use super::fluid_scene_inputs::FLUID_SCENE_UNIFORM_BYTES;
#[cfg(any(test, debug_assertions))]
pub(crate) use super::fluid_scene_inputs::fluid_scene_inputs_bind_group_layout_entries;
pub(crate) use super::fluid_scene_inputs::{FLUID_SCENE_INPUTS_GROUP, FluidSceneInputs};

use super::*;

// The submodules reach the installed level's buffers, so they live beneath
// this module.
mod api;
mod install;
mod planar_routing;
// The per-fragment oracle: the reflecting variant with the kept per-fragment
// ratio, for the sums pass's GPU gates.
#[cfg(test)]
pub(crate) mod per_fragment_oracle;
mod pipeline;
mod reflection_pass;
#[cfg(test)]
mod register_screen_capture;
pub(crate) use install::{FluidLevelLayout, FluidLevelTargets, InstalledFluidSurfaces};
#[cfg(debug_assertions)]
pub(crate) use pipeline::fluid_pipeline_stage_count;
#[cfg(test)]
use pipeline::{DRIFT_ATTRIBUTES, PROBE_INDEX_ATTRIBUTES, VERTEX_ATTRIBUTES};
use pipeline::{create_fluid_pipeline, fluid_vertex_buffer_layouts};
#[cfg(test)]
pub(crate) use pipeline::{
    fluid_blend_state, fluid_depth_stencil_state, fluid_fragment_entry_point,
    fluid_pipeline_bind_group_layout_entries,
};
pub(crate) use pipeline::{fluid_params_bind_group_layout_entries, fluid_primitive_state};
pub(crate) use reflection_pass::FluidReflectionMarchTuning;
#[cfg(test)]
pub(crate) use reflection_pass::{
    FLUID_REFLECTION_BIND_GROUP_COUNT, FLUID_REFLECTION_TARGET_FORMAT,
    FLUID_REFLECTION_UNIFORM_BYTES, FluidReflectionUniform, composed_reflection_shader_source,
    fluid_reflection_depth_stencil_state, fluid_reflection_pipeline_bind_group_layout_entries,
    fluid_reflection_probe_bind_group_layout_entries,
};

/// Pipeline group of the per-volume parameter window and the reflection probe
/// resources (probe array, share table, distance array) and the live-lighting
/// sums.
pub(crate) const FLUID_PARAMS_GROUP: u32 = 4;
/// Groups the pipeline layout composes, in order: 0 camera, 1 world material,
/// 2 lighting, 3 SH volume, 4 per-volume parameters and reflection probes,
/// 5 scene inputs.
#[cfg(any(test, debug_assertions))]
pub(crate) const FLUID_BIND_GROUP_COUNT: usize = 6;

const SHADER_SOURCE: &str = concat!(
    include_str!("../shaders/fluid_surface.wgsl"),
    "\n",
    include_str!("../shaders/fluid_motion.wgsl"),
    "\n",
    include_str!("../shaders/reflection_probe_lobes.wgsl"),
    "\n",
    include_str!("../shaders/fluid_reflection_lights.wgsl"),
    "\n",
    include_str!("../shaders/fluid_reflection.wgsl"),
    "\n",
    include_str!("../shaders/fluid_reflection_oracle.wgsl"),
    "\n",
    include_str!("../shaders/fluid_reflection_ray.wgsl"),
    "\n",
    include_str!("../shaders/reflection_probe_slot.wgsl"),
    "\n",
    include_str!("../shaders/sh_indirection.wgsl"),
    "\n",
    include_str!("../shaders/sh_sample.wgsl"),
    "\n",
    include_str!("../shaders/curve_eval.wgsl"),
    "\n",
    include_str!("../shaders/light_falloff.wgsl"),
    "\n",
    include_str!("../shaders/light_eval.wgsl"),
    "\n",
    // `post_retro_texel_uv`, which `sample_post_retro` reconstructs through.
    include_str!("../shaders/material_shading.wgsl"),
    "\n",
);

pub(crate) struct FluidSurfacePass {
    /// One pipeline per `FluidShaderVariant`, in `FluidShaderVariant::ALL`
    /// order, over one layout: the reflection-free variant and the
    /// reflecting one. Each draw takes its row's variant.
    pipelines: [wgpu::RenderPipeline; 2],
    params_bind_group_layout: wgpu::BindGroupLayout,
    /// The SSR group 5; planar routing binds its own group 5 for the routed
    /// plane's runs. Built at full init, level or not, and rebuilt only by
    /// the scene-target rebuild, when a fluid install or a tier change
    /// creates, resizes or releases the reflection target, and at unload.
    scene_inputs: FluidSceneInputs,
    /// The screen-space reflection pass, its pipeline built at full init at
    /// every tier; its target exists only while a level with a probe-bound
    /// face is installed at a tier that runs the screen-space layer.
    reflection: reflection_pass::FluidReflectionPass,
    /// The planar layer, its own group 5 and this frame's routed plane.
    planar: planar_routing::PlanarRouting,
}

impl FluidSurfacePass {
    /// Build both shader-variant pipelines over the renderer-owned shared
    /// layouts: camera (group 0), world material (1), lighting (2) and SH
    /// volume (3); the reflection pass over the current scene depth and
    /// colour; and group 5 over the scene depth and the reflection target's
    /// placeholder.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &GpuDevice,
        depth_format: wgpu::TextureFormat,
        camera_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        lighting_bgl: &wgpu::BindGroupLayout,
        sh_bgl: &wgpu::BindGroupLayout,
        scene_depth: &wgpu::TextureView,
        scene_color: &wgpu::TextureView,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Fluid Surface Shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
        });
        let params_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Fluid Surface Params BGL (group 4)"),
                entries: &fluid_params_bind_group_layout_entries(),
            });
        let reflection = reflection_pass::FluidReflectionPass::new(
            device,
            camera_bgl,
            material_bgl,
            scene_depth,
            scene_color,
        );
        let scene_inputs = FluidSceneInputs::new(device, scene_depth, reflection.bound_view());
        // Same group order as `fluid_pipeline_bind_group_layout_entries`.
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Fluid Surface Pipeline Layout"),
            bind_group_layouts: &[
                Some(camera_bgl),
                Some(material_bgl),
                Some(lighting_bgl),
                Some(sh_bgl),
                Some(&params_bind_group_layout),
                Some(scene_inputs.layout()),
            ],
            immediate_size: 0,
        });
        let pipelines = FluidShaderVariant::ALL.map(|variant| {
            create_fluid_pipeline(device, &pipeline_layout, &shader, depth_format, variant)
        });
        Self {
            pipelines,
            params_bind_group_layout,
            scene_inputs,
            reflection,
            planar: Default::default(),
        }
    }

    /// Store the frame's eye fog weight; it uploads before the next fluid pass.
    pub fn set_fog_weight(&mut self, weight: f32) {
        self.scene_inputs.set_fog_weight(weight);
        self.planar.set_fog_weight(weight);
    }

    /// Store the mod's reflection style; it uploads before the next
    /// reflection and fluid passes.
    pub fn set_reflection_style(
        &mut self,
        style: postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle,
    ) {
        self.scene_inputs.set_reflection_style(style);
        self.planar.set_reflection_style(style);
        self.set_reflection_pass_style(style);
    }

    /// Write the scene and reflection uniforms where they changed. Called
    /// before the reflection pass, so both passes of one frame draw one style.
    pub fn upload_scene_inputs(&mut self, queue: &crate::render::uploads::UploadQueue) {
        self.scene_inputs.upload(queue);
        self.upload_reflection_inputs(queue);
    }

    #[cfg(test)]
    pub(crate) fn scene_inputs(&self) -> &FluidSceneInputs {
        &self.scene_inputs
    }

    /// Take the active set's reflection target and planar layer back for its
    /// set, building nothing: group 5 rebinds its prebuilt placeholder group.
    pub(in crate::render) fn take_level_targets(&mut self) -> FluidLevelTargets {
        FluidLevelTargets {
            reflection: self.take_reflection_target(),
            planar: self.take_planar_layer(),
        }
    }

    /// Lend a just-published set's reflection target and planar layer to the
    /// pass, building nothing. Call after `take_level_targets`.
    pub(in crate::render) fn lend_level_targets(&mut self, targets: FluidLevelTargets) {
        self.lend_reflection_target(targets.reflection);
        self.lend_planar_layer(targets.planar);
    }

    /// Drop a released level's reflection target and planar layer, building
    /// nothing: group 5 rebinds its prebuilt placeholder group.
    pub fn release_level_targets(&mut self) {
        self.release_reflection_target();
        self.release_planar_layer();
    }

    /// Drop the previous level's reflection target and planar layer,
    /// rebinding group 5 to the placeholder first. Every geometry install
    /// starts here; the fluid geometry itself drops with its level's set.
    pub fn clear_level_targets(&mut self, device: &GpuDevice) {
        self.set_reflection_target(device, None);
        self.set_planar_layer(device, None, false);
    }

    /// Upload every drawable surface face of `volumes`, triangulated by
    /// `pack_fluid_surfaces` into one shared buffer with per-volume material
    /// ranges. UVs normalize by `texture_dimensions` (indexed by texture
    /// index); faces whose texture is past `material_count` draw with the
    /// placeholder material. `reflection_probes` (section 54) writes each
    /// face's probe index through its bindings, and group 4 borrows `probes`,
    /// the level's upload of it; a level without probes binds dummies. Faces
    /// are cut along `lattice`, the level's SH lattice, so the vertex stage's
    /// baked lighting varies within a probe cell; without one they pack
    /// whole. A level with a probe-bound
    /// face installed at medium or above also creates the screen-space
    /// reflection target at the kept tier's fraction and rebinds group 5 to
    /// it; at Off and Low it keeps the placeholder.
    #[allow(clippy::too_many_arguments)]
    pub fn install(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        volumes: &[EnvironmentVolumeRecord],
        reflection_probes: Option<&ReflectionProbesSection>,
        probes: Option<&ReflectionProbeResources>,
        texture_dimensions: &[[u32; 2]],
        material_count: usize,
        lattice: Option<&FluidGridLattice>,
    ) -> Option<InstalledFluidSurfaces> {
        let diffuse_dims: Vec<(u32, u32)> = texture_dimensions
            .iter()
            .map(|&[width, height]| (width, height))
            .collect();
        let prepared = prepare_fluid_surfaces(
            volumes,
            reflection_probes,
            &diffuse_dims,
            material_count,
            lattice,
        );
        self.install_prepared(device, queue, prepared, volumes, reflection_probes, probes)
    }

    /// The GPU half of [`Self::install`]: clear the previous level's targets,
    /// then upload what prep packed. `None` (no surface face) allocates
    /// nothing. `volumes` and `reflection_probes` are the ones `prepared` was
    /// built from, and `probes` the level's upload of them.
    pub(crate) fn install_prepared(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        prepared: Option<PreparedFluidSurfaces>,
        volumes: &[EnvironmentVolumeRecord],
        reflection_probes: Option<&ReflectionProbesSection>,
        probes: Option<&ReflectionProbeResources>,
    ) -> Option<InstalledFluidSurfaces> {
        self.clear_level_targets(device);
        let installed = self.level_layout().build_surfaces(
            device,
            queue.raw(),
            prepared,
            volumes,
            reflection_probes,
            probes,
        )?;
        // Probe binding is fixed at install, so it and the kept tier alone
        // key the target: reflectivity, retuned live, only switches draw
        // variants.
        self.set_reflection_target(device, self.wanted_reflection_target(Some(&installed)));
        Some(installed)
    }

    /// The pass's own gate: any visible fluid surface this frame.
    pub fn has_draws(&self, installed: Option<&InstalledFluidSurfaces>) -> bool {
        installed.is_some_and(|installed| installed.slots.has_draws())
    }

    /// Whether this frame's fluid pass records a reflecting-variant draw under
    /// `light_term_mask` and `quality`, the frame's one mask snapshot and
    /// tier: the fluid half of the sums pass's dispatch condition
    /// (`renderer_probe_sums_frame.rs`). It reads this pass's own
    /// draws. Unlike `has_reflecting_draws`, it reads neither the tier's
    /// screen-space gate nor the planar route, so Low and the selected plane
    /// dispatch.
    pub fn has_probe_term_draws(
        &self,
        installed: Option<&InstalledFluidSurfaces>,
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
    ) -> bool {
        installed.is_some_and(|installed| {
            installed.slots.has_draws()
                && installed
                    .slots
                    .frame_draws(light_term_mask.bits(), quality)
                    .any(|(_, variant)| variant.reflections())
        })
    }

    /// Record `planes`, indices into the installed planes, in their order:
    /// one run of the sorted stage, between whose runs other pipelines draw.
    /// The caller binds groups 0, 2 and 3; this binds 1, 4 and the scene
    /// inputs (5), built with the scene targets and the reflection target.
    /// Group 5 starts as the SSR group; the routed plane's reflecting runs
    /// rebind the planar group (`planar_routing.rs`).
    /// Each draw takes its row's shader variant under `light_term_mask` and
    /// `quality`, the frame's group-0 mask and tier, the ones the reflection
    /// pass took its draws by; the pipeline is set only where it changes
    /// between consecutive draws.
    pub fn record_draws(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        installed: Option<&InstalledFluidSurfaces>,
        materials: &[GpuMaterial],
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
        planes: &[u32],
    ) {
        let Some(installed) = installed else {
            return;
        };
        pass.set_bind_group(
            FLUID_SCENE_INPUTS_GROUP,
            self.scene_inputs.bind_group(),
            &[],
        );
        pass.set_vertex_buffer(0, installed.vertex_buffer.slice(..));
        pass.set_vertex_buffer(1, installed.drift_buffer.slice(..));
        pass.set_vertex_buffer(2, installed.probe_index_buffer.slice(..));
        pass.set_index_buffer(installed.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

        // Group 5 per draw by plane identity: the routed plane's reflecting
        // runs read the planar layer, every other draw the SSR target.
        let route = self.planar_route(quality);
        let mut bound_inputs = planar_routing::BoundSceneInputs::Ssr;
        let mut bound_variant = None;
        let mut bound_window = None;
        let mut bound_material = None;
        for &plane in planes {
            let plane = &installed.planes[plane as usize];
            let slot = plane.slot;
            let variant = installed
                .slots
                .slot_variant(slot, light_term_mask.bits(), quality);
            if bound_variant != Some(variant) {
                pass.set_pipeline(self.pipeline(variant));
                bound_variant = Some(variant);
            }
            let routed = route.filter(|_| variant.reflections());
            let (window, element) = slot_window(slot);
            if bound_window != Some(window) {
                let offset = u64::from(window) * FLUID_PARAMS_WINDOW_BYTES;
                pass.set_bind_group(
                    FLUID_PARAMS_GROUP,
                    &installed.params_bind_group,
                    &[offset as wgpu::DynamicOffset],
                );
                bound_window = Some(window);
            }
            for range in &plane.ranges {
                if bound_material != Some(range.material_index) {
                    let material = materials
                        .get(range.material_index)
                        .or_else(|| materials.first())
                        .expect("renderer always keeps a placeholder material bind group");
                    pass.set_bind_group(1, &material.bind_group, &[]);
                    bound_material = Some(range.material_index);
                }
                self.draw_routed_range(pass, installed, range, element, routed, &mut bound_inputs);
            }
        }
    }

    fn pipeline(&self, variant: FluidShaderVariant) -> &wgpu::RenderPipeline {
        &self.pipelines[variant as usize]
    }
}

/// Test view over the fluid pass and the active level's surfaces.
#[cfg(test)]
pub(crate) struct FluidTestView<'a> {
    pub(crate) pass: &'a FluidSurfacePass,
    pub(crate) installed: Option<&'a InstalledFluidSurfaces>,
    /// The level's own probes, which group 4 binds unless it holds dummies.
    pub(crate) probes: Option<&'a ReflectionProbeResources>,
}

#[cfg(test)]
impl FluidTestView<'_> {
    /// The pass's own gate: any visible fluid surface this frame.
    pub(crate) fn has_draws(&self) -> bool {
        self.pass.has_draws(self.installed)
    }

    /// The installed level's grid planes: `None` without a level, or for
    /// one packed whole.
    pub(crate) fn installed_grid(
        &self,
    ) -> Option<postretro_render_cpu::fluid_surface::FluidGridPlanes> {
        self.installed.and_then(|installed| installed.grid)
    }

    /// Layers of the installed probe array: 1 for the dummy.
    pub(crate) fn probe_array_layers(&self) -> Option<u32> {
        self.probe_array_size()
            .map(|size| size.depth_or_array_layers)
    }

    /// The probes group 4 binds: the install's dummies, else the level's.
    fn bound_probes(&self) -> Option<&ReflectionProbeResources> {
        let installed = self.installed?;
        installed._probe_dummies.as_ref().or(self.probes)
    }

    /// The bound water probe array's tile width, height and layer count:
    /// 1×1 and one layer for the dummy.
    pub(crate) fn probe_array_size(&self) -> Option<wgpu::Extent3d> {
        self.bound_probes()
            .map(|probes| probes.class(ReflectionProbeClass::Water).array_size())
    }

    /// The bound water distance array's tile width, height and layer count:
    /// 1×1 and one layer for the dummy.
    pub(crate) fn probe_distance_size(&self) -> Option<wgpu::Extent3d> {
        self.bound_probes()
            .map(|probes| probes.class(ReflectionProbeClass::Water).distance_size())
    }

    /// Parameter-row uploads since install.
    pub(crate) fn param_uploads(&self) -> Option<u32> {
        self.installed.map(|installed| installed.param_uploads)
    }

    /// The variant each of this frame's draws takes at the kept tier, in draw
    /// order: what `record_draws` binds.
    pub(crate) fn frame_variants(&self, light_term_mask: LightTermMask) -> Vec<FluidShaderVariant> {
        let quality = self.pass.kept_reflection_quality();
        self.installed.map_or_else(Vec::new, |installed| {
            installed
                .slots
                .frame_draws(light_term_mask.bits(), quality)
                .map(|(_, variant)| variant)
                .collect()
        })
    }
}

#[cfg(test)]
pub(crate) fn composed_shader_source() -> &'static str {
    SHADER_SOURCE
}

#[cfg(test)]
#[path = "fluid_surface_tests.rs"]
mod tests;
