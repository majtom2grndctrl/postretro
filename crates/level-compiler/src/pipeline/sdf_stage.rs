//! SDF atlas stage: the whole-section cache lookup and bake, and the stage
//! that runs it when a light needs the atlas.
//! See: context/lib/build_pipeline.md §Build Cache (SDF atlas)

use std::sync::Arc;

use postretro_level_format::sdf_atlas::SdfAtlasSection;

use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::cache::StageCache;
use crate::digest::{GeometryDigests, GeometryState, LazyGeometryDigests, SurfaceDigests};
use crate::geometry::GeometryResult;
use crate::map_data::MapData;
use crate::partition::BspTree;
use crate::reporter::{Reporter, Timings, UnitKind};
use crate::{Args, map_needs_sdf_atlas, sdf_bake};

/// What the SdfAtlasBake stage reads.
pub(super) struct SdfStageInputs<'a> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a MapData,
    /// The geometry before the atlas cut, when a face was cut; dropped once
    /// the atlas is baked.
    pub(super) pre_cut_geometry: Option<GeometryResult>,
    pub(super) geo_result: &'a GeometryResult,
    /// `geo_result`'s digests, the prepared state, on a keyed build.
    pub(super) prepared_geometry: Option<&'a LazyGeometryDigests<'a>>,
    /// The full tree.
    pub(super) tree: &'a BspTree,
    pub(super) stage_cache: &'a Option<StageCache>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Timings,
}

/// The SdfAtlasBake stage; `None` when no light needs the atlas.
pub(super) fn run_sdf_atlas(inputs: SdfStageInputs<'_>) -> anyhow::Result<Option<SdfAtlasSection>> {
    let SdfStageInputs {
        args,
        map_data,
        pre_cut_geometry,
        geo_result,
        prepared_geometry,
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
        // never re-keys it. Without a cut it reads the prepared state's
        // surface digests, shared with the weight maps; the pre-cut copy, read
        // by no other key, is digested here.
        let geometry = pre_cut_geometry.as_ref().unwrap_or(geo_result);
        let keyed = stage_cache
            .as_ref()
            .map(|cache| {
                anyhow::Ok((
                    cache,
                    sdf_surface(pre_cut_geometry.as_ref(), prepared_geometry)?,
                ))
            })
            .transpose()?;
        let (section, sdf_unit) = bake_or_load_sdf_atlas(geometry, tree, &sdf_config, keyed);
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
        Ok(Some(section))
    } else {
        Ok(None)
    }
}

/// The surface digests of the geometry the SDF bakes: the pre-cut copy when
/// a face was cut, digested here since no other key reads it, else the
/// prepared state's, taken by whichever of this and the weight maps reads
/// them first.
fn sdf_surface(
    pre_cut: Option<&GeometryResult>,
    prepared: Option<&LazyGeometryDigests<'_>>,
) -> anyhow::Result<SurfaceDigests> {
    match pre_cut {
        Some(pre_cut) => SurfaceDigests::of(pre_cut, GeometryState::PreCut),
        None => prepared
            .ok_or_else(|| {
                anyhow::anyhow!("a keyed SDF bake needs the prepared geometry's digests")
            })?
            .get()
            .map(GeometryDigests::surface),
    }
}

/// The SDF atlas for `geometry`, from the cache when its key hits (the
/// stage's one progress unit cached), else baked (fresh). A keyed build
/// passes the cache with `geometry`'s surface digests.
pub(super) fn bake_or_load_sdf_atlas(
    geometry: &GeometryResult,
    tree: &BspTree,
    config: &sdf_bake::SdfConfig,
    keyed: Option<(&StageCache, SurfaceDigests)>,
) -> (SdfAtlasSection, UnitKind) {
    // Positions, indices, see-through faces and BSP solidity only: the key
    // captures triangle order, and the lightmap attributes atlas preparation
    // wrote stay out of it.
    let keyed = keyed.map(|(cache, surface)| (cache, sdf_bake::cache_key(&surface, tree, config)));

    let cached = keyed.as_ref().and_then(|(cache, key)| cache.get(key));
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
    if let Some((cache, key)) = &keyed {
        cache.put(key, &section.to_bytes());
    }
    (section, UnitKind::Fresh)
}

#[cfg(test)]
mod tests;
