//! The ChunkLightList stage: the light graph baked before atlas preparation.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::sync::Arc;
use std::time::Duration;

use postretro_level_format::chunk_light_list::ChunkLightListSection;

use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::digest::GeometryDigests;
use crate::reporter::Reporter;
use crate::{cache, chunk_light_list_bake};

/// The ChunkLightList stage. It runs before atlas preparation: its geometry
/// reads are position-only, and observing pre-UV geometry keeps density and
/// scale-region edits from churning an otherwise identical whole-section key.
pub(super) fn run_chunk_light_list(
    inputs: &chunk_light_list_bake::ChunkLightListInputs<'_>,
    stage_cache: &Option<cache::StageCache>,
    pre_atlas_geometry: Option<&GeometryDigests>,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Vec<(&'static str, Duration)>,
) -> anyhow::Result<ChunkLightListSection> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::ChunkLightList);
    let chunk_light_list_section = {
        chunk_light_list_bake::bake_chunk_light_list_counted(
            inputs,
            chunk_light_list_bake::DEFAULT_CELL_SIZE_METERS,
            chunk_light_list_bake::DEFAULT_PER_CHUNK_LIGHT_CAP,
            stage_cache
                .as_ref()
                .zip(pre_atlas_geometry)
                .map(
                    |(cache, geometry)| chunk_light_list_bake::ChunkLightListCache {
                        cache,
                        geometry,
                    },
                ),
        )
        .map_err(|e| anyhow::anyhow!("Chunk light list bake failed: {e}"))?
    };
    let (chunk_light_list_section, chunk_light_list_unit) = chunk_light_list_section;
    stage_units::whole_stage(
        reporter.as_ref(),
        StageId::ChunkLightList,
        chunk_light_list_unit,
    );
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::ChunkLightList,
        stage_start,
        true,
    );
    Ok(chunk_light_list_section)
}
