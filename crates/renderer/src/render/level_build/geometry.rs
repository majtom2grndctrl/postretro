// The geometry part of a level build: what it takes, and every geometry
// family's resources built from it on the upload thread.
// See: context/plans/done/level-load-pipeline/index.md (Staged pipeline, Off-main GPU creation)

use std::sync::Arc;

use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_level_loader::{GpuLightingPayloads, LevelWorld};
use postretro_memory::Family;
use postretro_render_cpu::fluid_surface::prepared::PreparedFluidSurfaces;
use postretro_render_cpu::lightmap_family::LightmapFamilyPlan;
use postretro_render_cpu::sh_residency::ShResidencyPlan;
use postretro_render_data::material::TextureMaterial;

use super::{LevelBuildContext, LevelBuildError};
use crate::render::LevelGeometry;
use crate::render::install_pipelines::InstallPipelines;
use crate::render::level_resource_set::LevelResourceSet;
use crate::render::reflection_probe_residency;
use crate::render::renderer_resources::{LevelSetCoreInputs, build_level_set_core};
use crate::render::upload_thread::UploadContext;

/// The geometry job's inputs: the assembled level (UVs normalized), shared so
/// the commit keeps it; the job drops its share before its result is
/// delivered, so the caller's `Arc::try_unwrap` succeeds once the build
/// reports. The vertex and index arrays are never copied out of it.
pub struct LevelGeometryParts {
    pub world: Arc<LevelWorld>,
    /// One material per world texture name, with its baked glow strength;
    /// the textures job's too.
    pub texture_materials: Vec<TextureMaterial>,
    /// The level's GPU-only lightmap and shadowmask payloads, taken out of
    /// the world before it was shared (`LevelWorld::take_gpu_lighting_payloads`).
    pub gpu_lighting_payloads: GpuLightingPayloads,
    /// The streamed-SH residency plan; `None` for a level without an SH
    /// manifest. A streamed level built without one fails the build.
    pub sh_residency: Option<ShResidencyPlan>,
    pub lightmap_family: LightmapFamilyPlan,
    /// `None` for a level without a fluid surface.
    pub fluid: Option<PreparedFluidSurfaces>,
    /// The app's planar-candidate verdict for this level, `None` to key the
    /// planar targets by the install rule alone.
    pub planar_candidate: Option<bool>,
}

/// What a geometry part builds from: owned level data that, when called, lends
/// its [`LevelGeometry`] and the fluid and fog inputs beside it to the visitor.
/// Read as the part is queued, for what its lights ask of the shadow tier, and
/// on the upload thread, for the build. The data drops there, before the part's
/// result is delivered.
pub(in crate::render) type GeometrySource =
    Box<dyn FnMut(&mut dyn FnMut(&LevelGeometry<'_>, GeometryExtras<'_>)) + Send>;

/// The level data a geometry part reads beside its [`LevelGeometry`].
pub(in crate::render) struct GeometryExtras<'a> {
    pub(in crate::render) volumes: &'a [EnvironmentVolumeRecord],
    pub(in crate::render) reflection_probes: Option<&'a ReflectionProbesSection>,
    /// How `reflection_probes` reside (`LevelWorld::reflection_probe_streaming`).
    pub(in crate::render) reflection_probe_mode:
        postretro_level_loader::ReflectionProbeStreamingMode,
    /// Worldspawn's fog pixel scale, which the fog target is built at.
    pub(in crate::render) fog_pixel_scale: u32,
    pub(in crate::render) fog_cell_masks: Option<&'a [u32]>,
}

/// The geometry part's prep products. `lightmap_plan` `None` plans the
/// lightmap family in the build, as the oracle does.
pub(in crate::render) struct GeometryRest {
    pub(in crate::render) gpu_lighting_payloads: GpuLightingPayloads,
    pub(in crate::render) sh_plan: Option<ShResidencyPlan>,
    pub(in crate::render) lightmap_plan: Option<LightmapFamilyPlan>,
    pub(in crate::render) fluid: Option<PreparedFluidSurfaces>,
    pub(in crate::render) planar_candidate: Option<bool>,
}

/// The geometry part's work: the shared set build, then the reflection
/// probes, the fluid surfaces over them with the set's own reflection targets at the snapshot tier and scene
/// targets, and the fog cell masks. Touches nothing renderer-wide.
pub(super) fn build_geometry_set(
    context: &LevelBuildContext,
    pipelines: &InstallPipelines,
    upload: &UploadContext,
    geometry: &LevelGeometry<'_>,
    extras: GeometryExtras<'_>,
    rest: GeometryRest,
) -> Result<LevelResourceSet, LevelBuildError> {
    let GeometryRest {
        gpu_lighting_payloads,
        sh_plan,
        lightmap_plan,
        fluid,
        planar_candidate,
    } = rest;
    let mut set = build_level_set_core(
        context,
        pipelines,
        &upload.writes,
        LevelSetCoreInputs {
            geometry,
            gpu_lighting_payloads,
            sh_plan,
            lightmap_plan,
            fog_pixel_scale: extras.fog_pixel_scale,
        },
    )
    .map_err(LevelBuildError::LevelData)?;
    // The level's probes build whether or not it has fluid; its fluid
    // surfaces borrow them.
    let probes = postretro_memory::family(Family::ReflectionProbes);
    set.reflection_probes = context.reflection_probes.build(
        &upload.device,
        &upload.writes,
        extras.reflection_probes,
        extras.reflection_probe_mode,
    );
    drop(probes);
    let _fluid = postretro_memory::family(Family::Fluid);
    if let Some(glossy) = set.glossy.as_mut() {
        context
            .glossy
            .bind_probes(&upload.device, glossy, set.reflection_probes.as_ref());
    }
    set.fluid_surfaces = context.fluid.build_surfaces(
        &upload.device,
        &upload.writes,
        fluid,
        extras.volumes,
        extras.reflection_probes,
        set.reflection_probes.as_ref(),
    );
    // The probe load line, once the readers' level-id streams exist.
    if set.reflection_probes.is_some() {
        log::info!(
            "{}",
            reflection_probe_residency::level_probe_report(&set).log_line()
        );
    }
    let (fluid_targets, planar_extent) = context.fluid.build_targets(
        &upload.device,
        set.fluid_surfaces.as_ref(),
        context.tiers.reflection_quality,
        planar_candidate,
        &context.scene.depth_view,
    );
    set.fluid_targets = fluid_targets;
    set.mirror_targets = planar_extent
        .map(|extent| {
            context
                .mirror
                .build(&upload.device, &context.scene.depth_view, extent)
        })
        .unwrap_or_default();
    set.planar_app_candidate = planar_candidate;
    set.fog_cell_masks = extras.fog_cell_masks.map(<[u32]>::to_vec);
    Ok(set)
}
