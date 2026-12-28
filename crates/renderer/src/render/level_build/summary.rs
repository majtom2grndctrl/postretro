// A built set in one line of text, for the tests that compare two builds.
// See: context/plans/done/level-load-pipeline/index.md (Equivalence)

use crate::render::level_resource_set::{LevelResourceSet, LevelSetId};
use crate::render::{Renderer, fluid_surface, reflection_probe_residency, sh_streaming};

/// Everything a set's build decided, by family: counts, sizes, formats and
/// plan values. Equal summaries are equal builds. Test-only: the renderer's
/// and the app's equivalence tests compare builds through it.
pub(in crate::render) fn level_resource_summary(level: &LevelResourceSet) -> String {
    let textures: Vec<_> = level
        .loaded_textures
        .iter()
        .map(|texture| {
            (
                texture.diffuse_texture.size(),
                texture.diffuse_texture.format(),
                texture.mip_count,
            )
        })
        .collect();
    let buffers = [
        &level.vertex_buffer,
        &level.spec_owner_buffer,
        &level.emissive_volumes.vertex,
        &level.emissive_volumes.table,
        &level.index_buffer,
        &level.wireframe_index_buffer,
        &level.lights_buffer,
        &level.influence_buffer,
        &level.promoted_static_weight_buffer,
    ]
    .map(|buffer| buffer.size());
    let fluid = (level
        .fluid_surfaces
        .as_ref()
        .map(fluid_surface::InstalledFluidSurfaces::prep_summary),);
    format!(
        "textures={textures:?} gpu_textures={} materials={:?} buffers={buffers:?} \
         indices=({}, {}) geometry={} leaves={} cull={} lights=({}, {}, {}, {}) \
         shadow=({}, {}, {}, {}) extent=({:?}, {}, {:?}) sh=({}, {:?}, {:?}) \
         lightmap=({}, {}) probes=({}) shadowmask={} fluid={fluid:?} fog_masks={:?} models={:?} \
         smoke={:?}",
        level.gpu_textures.len(),
        level.stored_texture_materials,
        level.index_count,
        level.wireframe_index_count,
        level.has_geometry,
        level.bvh_leaves.len(),
        level.compute_cull.is_some(),
        level.light_count,
        level.animated_baked_light_count,
        level.total_light_count,
        level.dynamic_light_capacity,
        level.shadow.tier.resolution(),
        level.shadow.promoted.is_some(),
        level.shadow.dynamic.spot.is_some(),
        level.shadow.dynamic.cube.is_some(),
        level.extent.extent,
        level.extent.fog.pixel_scale(),
        level.extent.fog.scatter_dims(),
        level.sh_volume_resources.present,
        level.sh_residency_report,
        level
            .sh_streaming
            .as_ref()
            .map(sh_streaming::ShResidencyState::plan_summary),
        level.lightmap_residency_report.log_line(),
        level.animated_lightmap.plan_summary(),
        reflection_probe_residency::level_probe_report(level).log_line(),
        level.shadowmask_present,
        level.fog_cell_masks,
        level.models.handles(),
        level.smoke.collection_ids(),
    )
}

impl Renderer {
    /// The active set's [`level_resource_summary`]: what its build decided,
    /// family by family. Equal summaries are equal builds, so an app-side
    /// equivalence test compares a staged load's set with the oracle's.
    /// `None` with no set published.
    pub fn active_level_resource_summary(&self) -> Option<String> {
        self.full
            .as_ref()
            .and_then(|full| full.level.as_ref())
            .map(level_resource_summary)
    }

    /// The [`level_resource_summary`] of set `id`, active or resident and
    /// unpublished: an app-side test compares a set built beside a running
    /// level with one built under other conditions, before either commits.
    /// `None` for an unknown key.
    pub fn level_set_resource_summary(&self, id: LevelSetId) -> Option<String> {
        self.level_set(id).ok().map(level_resource_summary)
    }
}
