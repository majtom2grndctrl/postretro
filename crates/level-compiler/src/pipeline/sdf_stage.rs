//! SDF atlas stage: the whole-section cache lookup and bake, and the stage
//! that runs it when a light needs the atlas.
//! See: context/lib/build_pipeline.md §Build Cache (SDF atlas)

use std::sync::Arc;
use std::time::Duration;

use postretro_level_format::sdf_atlas::SdfAtlasSection;

use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::cache::StageCache;
use crate::geometry::GeometryResult;
use crate::map_data::MapData;
use crate::partition::BspTree;
use crate::reporter::{Reporter, UnitKind};
use crate::{Args, map_needs_sdf_atlas, sdf_bake};

/// What the SdfAtlasBake stage reads.
pub(super) struct SdfStageInputs<'a> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a MapData,
    /// The geometry before the atlas cut, when a face was cut; dropped once
    /// the atlas is baked.
    pub(super) pre_cut_geometry: Option<GeometryResult>,
    pub(super) geo_result: &'a GeometryResult,
    /// The full tree.
    pub(super) tree: &'a BspTree,
    pub(super) stage_cache: &'a Option<StageCache>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Vec<(&'static str, Duration)>,
}

/// The SdfAtlasBake stage; `None` when no light needs the atlas.
pub(super) fn run_sdf_atlas(inputs: SdfStageInputs<'_>) -> Option<SdfAtlasSection> {
    let SdfStageInputs {
        args,
        map_data,
        pre_cut_geometry,
        geo_result,
        tree,
        stage_cache,
        reporter,
        timings,
    } = inputs;
    if map_needs_sdf_atlas(&map_data.lights) {
        let stage_start = begin_stage(reporter.as_ref(), StageId::SdfAtlasBake);
        let sdf_config = sdf_bake::SdfConfig {
            voxel_size_m: args.voxel_size,
            ..sdf_bake::SdfConfig::default()
        };
        // The SDF describes the surface, which the cut leaves unchanged: it
        // bakes from the pre-cut geometry so density edits keep its key. It
        // reads only solidity, so it takes the full tree and cell grouping
        // never re-keys it.
        let (section, sdf_unit) = bake_or_load_sdf_atlas(
            pre_cut_geometry.as_ref().unwrap_or(geo_result),
            tree,
            &sdf_config,
            stage_cache.as_ref(),
        );
        drop(pre_cut_geometry);
        stage_units::whole_stage(reporter.as_ref(), StageId::SdfAtlasBake, sdf_unit);
        finish_stage(
            timings,
            reporter.as_ref(),
            StageId::SdfAtlasBake,
            stage_start,
            true,
        );
        if args.verbose {
            sdf_bake::log_stats(&section);
        }
        Some(section)
    } else {
        None
    }
}

/// The SDF atlas for `geometry`, from the cache when its key hits (the
/// stage's one progress unit cached), else baked (fresh).
pub(super) fn bake_or_load_sdf_atlas(
    geometry: &GeometryResult,
    tree: &BspTree,
    config: &sdf_bake::SdfConfig,
    stage_cache: Option<&StageCache>,
) -> (SdfAtlasSection, UnitKind) {
    // Positions, indices and BSP solidity only: the key captures triangle
    // order, and the lightmap attributes atlas preparation wrote stay out of it.
    let sdf_key = sdf_bake::cache_key(geometry, tree, config);

    let cached = stage_cache.and_then(|c| c.get(&sdf_key));
    let cached_section = cached.and_then(|bytes| {
        SdfAtlasSection::from_bytes(&bytes)
            .map_err(|e| log::warn!("[cache] corrupt sdf_atlas entry, re-baking: {e}"))
            .ok()
    });

    if let Some(section) = cached_section {
        log::info!("[cache] sdf_atlas hit");
        return (section, UnitKind::Cached);
    }
    log::info!("[cache] sdf_atlas miss");
    let ctx = sdf_bake::SdfBakeCtx { geometry, tree };
    let section = sdf_bake::bake_sdf_atlas(&ctx, config);
    if let Some(c) = stage_cache {
        c.put(&sdf_key, &section.to_bytes());
    }
    (section, UnitKind::Fresh)
}
