//! The fused lightmap and shadowmask bake at its pipeline seam: the runtime
//! pool floors around it, its cost causes, and its two Build Summary rows.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::lightmap::LightmapSection;
use postretro_level_format::shadowmask_atlas::ShadowmaskAtlasSection;

use super::stage_costs::recut::BrushSources;
use super::{
    StageId, TEXEL_STEPS_ROW, lightmap_pool_gate, lightmap_stage, stage_costs, stage_units,
};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::chart_raster::ChartPlacement;
use crate::coverage_proof::CoverageReport;
use crate::delta_sections::PostBakeDeltaSections;
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, StaticBakedLights};
use crate::lightmap_bake::{BlockLayout, Chart, CutParent, LightmapConfig, PreparedAtlas};
use crate::mover_light_gate::{GateTally, MoverPoses};
use crate::partition::BspTree;
use crate::reporter::{CostCauses, Reporter, Timings, WallSpan};
use crate::seam_lights::SeamLights;
use crate::texel_footprint::EmbeddedEmitters;
use crate::{Args, cache, geometry, lightmap_bake, map_data};

/// What the fused lighting stage reads.
pub(super) struct FusedLightingInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a map_data::MapData,
    pub(super) geo_result: &'a geometry::GeometryResult,
    pub(super) face_brushes: &'a [Option<u32>],
    pub(super) static_baked_lights: &'a StaticBakedLights<'l>,
    pub(super) alpha_lights_ns: &'a AlphaLightsNs<'l>,
    pub(super) delta_sections: &'a PostBakeDeltaSections,
    pub(super) static_embedded_emitters: &'a EmbeddedEmitters,
    pub(super) bvh: &'a bvh::bvh::Bvh<f32, 3>,
    pub(super) bvh_primitives: &'a [BvhPrimitive],
    pub(super) lightmap_config: &'a LightmapConfig,
    pub(super) prepared_atlas: PreparedAtlas,
    /// The full tree and its exterior flood, for the reach cull.
    pub(super) tree: &'a BspTree,
    pub(super) full_exterior_leaves: &'a HashSet<usize>,
    pub(super) coverage: &'a CoverageReport,
    pub(super) mover_poses: &'a MoverPoses,
    /// Takes the faces the walk finds outside lights on.
    pub(super) seam_lights: &'a mut Option<SeamLights>,
    pub(super) cell_residency_set_section: &'a Option<CellResidencySetSection>,
    pub(super) static_light_count: usize,
    pub(super) final_lightmap_density: f32,
    pub(super) brush_sources: &'a BrushSources,
    pub(super) cost_causes: &'a mut CostCauses,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Timings,
}

/// The fused bake's sections and the atlas its charts are placed in.
pub(super) struct FusedLighting {
    pub(super) lightmap_section: LightmapSection,
    pub(super) face_charts: Vec<Chart>,
    pub(super) face_placements: Vec<ChartPlacement>,
    pub(super) atlas_width: u32,
    pub(super) atlas_height: u32,
    pub(super) static_atlas_layer_count: u32,
    pub(super) lightmap_layout: BlockLayout,
    pub(super) shadowmask_atlas_section: Option<ShadowmaskAtlasSection>,
    pub(super) cut_parents: Vec<CutParent>,
    /// The mover light gate's static-walk rows.
    pub(super) mover_light: Option<GateTally>,
}

/// The LightmapBake stage with ShadowmaskAtlas in the background, between
/// the lightmap pool's floor and the mask pool's.
pub(super) fn run_fused_lighting(
    inputs: FusedLightingInputs<'_, '_>,
) -> anyhow::Result<FusedLighting> {
    let FusedLightingInputs {
        args,
        map_data,
        geo_result,
        face_brushes,
        static_baked_lights,
        alpha_lights_ns,
        delta_sections,
        static_embedded_emitters,
        bvh,
        bvh_primitives,
        lightmap_config,
        prepared_atlas,
        tree,
        full_exterior_leaves,
        coverage,
        mover_poses,
        seam_lights,
        cell_residency_set_section,
        static_light_count,
        final_lightmap_density,
        brush_sources,
        cost_causes,
        stage_cache,
        governor,
        reporter,
        timings,
    } = inputs;
    // The runtime pool gate is LightmapBake's time: the row starts here, and
    // the stage's begin event still follows the gate.
    let stage_start = Instant::now();
    let runtime_pool_layers = lightmap_pool_gate::gate_runtime_pool(
        &prepared_atlas,
        !static_baked_lights.is_empty(),
        cell_residency_set_section.is_some(),
    )?;
    if args.verbose {
        log::info!(
            "[Compiler] Lightmap runtime all-resident pool: {runtime_pool_layers} pool layers"
        );
    }

    reporter.begin_stage(StageId::LightmapBake);
    let lightmap_progress = stage_units::declare(reporter.as_ref(), StageId::LightmapBake);
    let lightmap_control = BakeControl::new(Arc::clone(governor), &lightmap_progress);

    // The shadowmask memo probe finishes before the fused ray walk; on a miss,
    // mask ownership is decided inside it. Lightmap remains the foreground stage
    // while shadowmask progress advances in the background; summary timing
    // still charges only shadowmask-owned work.
    reporter.begin_background_stage(StageId::ShadowmaskAtlas);
    let shadowmask_progress = stage_units::declare(reporter.as_ref(), StageId::ShadowmaskAtlas);
    let shadowmask_control = BakeControl::new(Arc::clone(governor), &shadowmask_progress);
    let seam_faces = seam_lights.as_ref().map(|seam_lights| {
        let lights: Vec<_> = static_baked_lights
            .entries()
            .iter()
            .map(|entry| (entry.source_index, entry.light))
            .collect();
        seam_lights.watch_faces(&prepared_atlas.charts, &prepared_atlas.placements, &lights)
    });
    let fused_lighting = lightmap_stage::bake_fused_prepared(
        args,
        stage_cache.as_ref(),
        &lightmap_control,
        &shadowmask_control,
        geo_result,
        static_baked_lights,
        alpha_lights_ns,
        delta_sections.entity_shadow_lights.as_ref(),
        &map_data.light_source_labels,
        static_embedded_emitters,
        bvh,
        bvh_primitives,
        lightmap_config,
        prepared_atlas,
        Some(lightmap_stage::ReachInputs {
            tree,
            exterior: full_exterior_leaves,
            holes: coverage.unproven.len(),
        }),
        Some(mover_poses),
        seam_faces.as_ref(),
    )?;
    if args.verbose {
        log::info!("[Compiler] fused lightmap/shadowmask stage returned");
    }
    let lightmap_stage::FusedLightingOutput {
        lightmap: lightmap_bake_output,
        shadowmask: shadowmask_atlas_section,
        shadowmask_elapsed,
        texel_step_elapsed,
        cut_parents,
        mover_light,
        locality: lightmap_locality,
        ..
    } = fused_lighting;
    let diffed_lights = lightmap_locality
        .lights
        .iter()
        .filter(|light| light.diffed)
        .count();
    if diffed_lights > 0 {
        log::info!(
            "[cache] lightmap_layer: {} texels re-traced over {diffed_lights} diffed light(s)",
            lightmap_locality.retraced()
        );
    }
    // The lightmap traced the cut world, which `face_brushes` follows.
    cost_causes.extend(stage_costs::lightmap_cost(
        &lightmap_locality,
        &stage_costs::CostNames {
            geometry: geo_result,
            face_brushes,
            brush_labels: &map_data.brush_source_labels,
            light_labels: &map_data.light_source_labels,
            edits: brush_sources.edits(),
        },
    ));
    let lightmap_bake::LightmapBakeOutput {
        section: lightmap_section,
        charts: face_charts,
        placements: face_placements,
        atlas_width,
        atlas_height,
        layer_count: static_atlas_layer_count,
        layout: lightmap_layout,
    } = lightmap_bake_output;
    if let (Some(seam_lights), Some(seam_faces)) = (seam_lights, seam_faces) {
        seam_lights.add_watched(seam_faces, &face_charts);
    }
    // Plane presence is known only now, and a memo hit reaches here too.
    let mask_pool_layers = lightmap_pool_gate::gate_mask_pool(
        &lightmap_section,
        shadowmask_atlas_section.as_ref(),
        cell_residency_set_section.is_some(),
    )?;
    if args.verbose {
        log::info!(
            "[Compiler] Shadowmask runtime all-resident pool: {mask_pool_layers} pool layers"
        );
    }
    // One span, two rows: the shadowmask's work runs on the lightmap
    // window's consumer, interleaved through the fused bake, so its summed
    // time comes out of the lightmap's.
    timings.split(
        WallSpan::since(stage_start),
        StageId::LightmapBake.label(),
        StageId::ShadowmaskAtlas.label(),
        shadowmask_elapsed,
    );
    // A sub-row of the lightmap bake, not a stage: the texel-step detector's
    // time summed over workers, so it can exceed the wall time of its parent.
    timings.sub_row(
        StageId::LightmapBake.label(),
        TEXEL_STEPS_ROW,
        texel_step_elapsed,
    );
    if !static_baked_lights.is_empty() && !face_placements.is_empty() {
        reporter.finish_stage(StageId::LightmapBake);
    } else {
        reporter.skip_stage(StageId::LightmapBake);
    }
    if args.verbose {
        lightmap_bake::log_stats(
            &lightmap_section,
            final_lightmap_density,
            static_light_count,
        );
    }

    if shadowmask_atlas_section.is_some() {
        reporter.finish_stage(StageId::ShadowmaskAtlas);
    } else {
        reporter.skip_stage(StageId::ShadowmaskAtlas);
    }
    if args.verbose {
        if let Some(ref section) = shadowmask_atlas_section {
            log::info!(
                "ShadowmaskAtlas: {} cell blocks, {} face owner entries, {} bytes",
                section.blocks.len(),
                section.owners.len(),
                section.byte_len(),
            );
        } else {
            log::info!("ShadowmaskAtlas: skipped (no face admits a mask owner)");
        }
    }
    Ok(FusedLighting {
        lightmap_section,
        face_charts,
        face_placements,
        atlas_width,
        atlas_height,
        static_atlas_layer_count,
        lightmap_layout,
        shadowmask_atlas_section,
        cut_parents,
        mover_light,
    })
}
