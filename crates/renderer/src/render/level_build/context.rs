// What one level build reads from the renderer: the caller's tiers, and the
// layouts, buffers and scene targets captured on the main thread at dispatch.
// See: context/plans/done/level-load-pipeline/index.md (Per-load renderer resources, Off-main GPU creation)

use std::sync::Arc;

use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::render_extent::Extent;
use postretro_render_cpu::surface_depth::SurfaceDepthTier;

use crate::render::cutout_fill::CutoutFillPipelines;
use crate::render::fluid_surface::FluidLevelLayout;
use crate::render::fog_pass::FogTargetLayout;
use crate::render::glossy_overlay::GlossyLevelLayout;
use crate::render::install_pipelines::InstallPipelinesSlot;
use crate::render::kinematic_brush::SeeThroughMoverPipelines;
use crate::render::kinematic_ghost::CutoutGhostPipelines;
use crate::render::level_resource_set::{LevelSetId, SamplerMaps};
use crate::render::mesh_pass::LightGroupLayout;
use crate::render::model_cache::ModelCacheHandle;
use crate::render::planar_reflection::PlanarMirrorLayout;
use crate::render::reflection_probe_resources::ReflectionProbeLevelLayout;
use crate::render::renderer_textures::MaterialBindContext;
use crate::render::renderer_types::FullRenderer;
use crate::render::sdf_shadow::SdfShadowLevelLayout;
use crate::render::shadow_tier::ShadowTier;
use crate::render::smoke::SmokeRegistrar;
use crate::render::{GpuDevice, GpuTexture, Renderer};

/// The tiers one load builds at, read by the caller when it dispatches the
/// load (pin P21) and never from live renderer state afterwards: a tier
/// changed on a later frame does not reach a pending build (pin P27).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelBuildSnapshotInputs {
    /// The spot shadow pool's resolution (the shadow tier).
    pub spot_shadow_map_resolution: u32,
    /// The Surface Depth tier world materials pack their uniforms at.
    pub surface_depth: SurfaceDepthTier,
    /// The reflection tier the set's fluid reflection targets are keyed by.
    pub reflection_quality: FluidReflectionQuality,
}

impl Renderer {
    /// The tiers this renderer holds now: what a dispatch on this frame
    /// snapshots when the caller has no tiers of its own.
    pub fn level_build_tiers(&self) -> LevelBuildSnapshotInputs {
        LevelBuildSnapshotInputs {
            spot_shadow_map_resolution: self.spot_shadow_map_resolution,
            surface_depth: self.surface_depth,
            reflection_quality: self.reflection_quality,
        }
    }
}

/// The scene targets a set's extent-bound groups bind, with the extent and
/// target generation they were captured at.
#[derive(Clone)]
pub(in crate::render) struct LevelBuildSceneTargets {
    pub(in crate::render) extent: Extent,
    pub(in crate::render) generation: u64,
    pub(in crate::render) depth_view: wgpu::TextureView,
    /// The SDF shadow factor's sampled view (spot group 5).
    pub(in crate::render) sdf_shadow_view: wgpu::TextureView,
    pub(in crate::render) cube_sampling_view: Option<wgpu::TextureView>,
    pub(in crate::render) textures: SceneTargetTextures,
}

/// The renderer's scene depth and SDF shadow factor textures, held beside
/// views of them by something that can outlive the renderer's own: a build
/// context or a set's extent-bound groups. A resize replaces the renderer's
/// textures, but a view or bind group still keeps the old memory, so its
/// ledger rows must stay until the last holder drops. The cube shadow pool
/// lives for the device and needs no hold.
#[derive(Clone)]
pub(in crate::render) struct SceneTargetTextures {
    _depth: GpuTexture,
    _sdf_shadow: GpuTexture,
}

impl SceneTargetTextures {
    /// The renderer's current scene targets.
    pub(in crate::render) fn current(full: &FullRenderer) -> Self {
        Self {
            _depth: full.depth_texture.clone(),
            _sdf_shadow: full.sdf_shadow_pass.shadow_texture().clone(),
        }
    }
}

/// Everything a level build reads from the renderer, captured on the main
/// thread when the build starts: a device clone, the install pipelines' slot,
/// clones of every layout and pass-owned buffer the set's groups bind, the
/// scene targets at the current extent, the renderer's sampler maps, its
/// feature flags, the build's tiers, the live shadow tier at the build's
/// resolution (if any), and the minted key and reserved lightmap generation
/// floor. The main-thread oracle builds from one too, so
/// both paths run the same build functions.
pub(in crate::render) struct LevelBuildContext {
    pub(in crate::render) device: GpuDevice,
    pub(in crate::render) pipelines: Arc<InstallPipelinesSlot>,
    pub(in crate::render) lighting_bgl: wgpu::BindGroupLayout,
    pub(in crate::render) texture_bgl: wgpu::BindGroupLayout,
    pub(in crate::render) spot_shadow_bgl: wgpu::BindGroupLayout,
    pub(in crate::render) mesh_lights: LightGroupLayout,
    pub(in crate::render) kinematic_lights: LightGroupLayout,
    pub(in crate::render) sdf_shadow: SdfShadowLevelLayout,
    pub(in crate::render) fog: FogTargetLayout,
    pub(in crate::render) smoke: SmokeRegistrar,
    pub(in crate::render) fluid: FluidLevelLayout,
    pub(in crate::render) reflection_probes: ReflectionProbeLevelLayout,
    pub(in crate::render) glossy: GlossyLevelLayout,
    /// The renderer's own: a build adds the pipelines its cutouts need.
    pub(in crate::render) cutout_fill: Arc<CutoutFillPipelines>,
    pub(in crate::render) sky: Arc<crate::render::sky::SkyPipelines>,
    /// The mover pass's own: a build adds the pipelines its see-through movers
    /// need.
    pub(in crate::render) see_through_movers: Arc<SeeThroughMoverPipelines>,
    /// The mover ghost pass's own, for its cutout movers.
    pub(in crate::render) cutout_ghosts: Arc<CutoutGhostPipelines>,
    pub(in crate::render) mirror: PlanarMirrorLayout,
    pub(in crate::render) scene: LevelBuildSceneTargets,
    /// The renderer's add-only sampler maps as they were: the build creates
    /// only what these lack, into the set's own map.
    pub(in crate::render) samplers: SamplerMaps,
    pub(in crate::render) cube_array_supported: bool,
    pub(in crate::render) has_multi_draw_indirect: bool,
    pub(in crate::render) probe_occlusion_enabled: bool,
    pub(in crate::render) tiers: LevelBuildSnapshotInputs,
    /// The tier the registry held at the build's resolution; `None` builds
    /// a fresh one, which the receipt registers.
    pub(in crate::render) shadow_tier: Option<Arc<ShadowTier>>,
    pub(in crate::render) id: LevelSetId,
    pub(in crate::render) generation_floor: u64,
    /// The renderer's model cache, for the load's pool tasks to look up.
    pub(super) model_cache: ModelCacheHandle,
    pub(super) token: Arc<()>,
}

impl LevelBuildContext {
    /// What world and model materials bind from the renderer.
    pub(in crate::render) fn material_bind(&self) -> MaterialBindContext<'_> {
        MaterialBindContext {
            texture_bgl: &self.texture_bgl,
            renderer_samplers: &self.samplers,
            surface_depth: self.tiers.surface_depth,
        }
    }

    /// The build's shadow tier: the snapshot's, else a fresh one at the
    /// build's resolution (created on the calling thread).
    pub(in crate::render) fn shadow_tier_for_build(&self) -> Arc<ShadowTier> {
        self.shadow_tier.clone().unwrap_or_else(|| {
            Arc::new(ShadowTier::new(
                &self.device,
                self.tiers.spot_shadow_map_resolution,
            ))
        })
    }
}

impl Renderer {
    /// Capture a build's inputs. `oracle` takes (or builds) the registry's
    /// tier on this thread, as the main-thread install always has; an
    /// off-main build only looks the tier up and creates nothing here.
    pub(in crate::render) fn capture_level_build_context(
        &mut self,
        tiers: LevelBuildSnapshotInputs,
        oracle: bool,
    ) -> LevelBuildContext {
        let scene_extent = self.scene_extent();
        let Self {
            device,
            has_multi_draw_indirect,
            full,
            ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let resolution = tiers.spot_shadow_map_resolution;
        let shadow_tier = if oracle {
            Some(
                full.shadow_tiers
                    .get_or_build(resolution, || ShadowTier::new(device, resolution)),
            )
        } else {
            full.shadow_tiers.live(resolution)
        };
        LevelBuildContext {
            device: device.clone(),
            pipelines: Arc::clone(&full.install_pipelines),
            lighting_bgl: full.lighting_bind_group_layout.clone(),
            texture_bgl: full.texture_bind_group_layout.clone(),
            spot_shadow_bgl: full.spot_shadow_bgl.clone(),
            mesh_lights: full.mesh_pass.light_group_layout(),
            kinematic_lights: full.kinematic_brush.light_group_layout(),
            sdf_shadow: full.sdf_shadow_pass.level_layout(),
            fog: full.fog.target_layout(),
            smoke: full.smoke_pass.registrar(),
            fluid: full.fluid_surface.level_layout(),
            reflection_probes: full.reflection_probe_sums.level_layout(),
            glossy: full.glossy_overlay.level_layout(),
            cutout_fill: Arc::clone(&full.cutout_fill),
            sky: Arc::clone(&full.sky),
            see_through_movers: Arc::clone(full.kinematic_brush.see_through_pipelines()),
            cutout_ghosts: Arc::clone(full.kinematic_ghost.cutout_pipelines()),
            mirror: full.planar_reflection.mirror_layout(),
            scene: LevelBuildSceneTargets {
                extent: scene_extent,
                generation: full.scene_targets_generation,
                depth_view: full.depth_view.clone(),
                sdf_shadow_view: full.sdf_shadow_pass.shadow_view.clone(),
                cube_sampling_view: full
                    .cube_shadow_pool
                    .as_ref()
                    .map(|pool| pool.sampling_view.clone()),
                textures: SceneTargetTextures::current(full),
            },
            samplers: full.samplers.clone(),
            cube_array_supported: full.cube_shadow_pool.is_some(),
            has_multi_draw_indirect: *has_multi_draw_indirect,
            probe_occlusion_enabled: full.probe_occlusion_enabled,
            tiers,
            shadow_tier,
            id: LevelSetId::mint(&mut full.next_level_set_id),
            generation_floor: full.reserve_lightmap_generation_floor(),
            model_cache: full.model_cache.handle(),
            token: Arc::clone(&full.build_token),
        }
    }
}
