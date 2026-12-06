//! Stamping animated block ids onto the geometry, then encoding the push
//! forces and environment volumes, after the SDF and before the mip bake.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::time::Instant;

use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::push_forces::PushForcesSection;

use super::animated_atlas_stage;
use crate::reporter::{Timings, WallSpan};
use crate::{environment_volumes, geometry, map_data};

/// The stamp and the two volume encodes' Build Summary row.
pub(super) const STAMP_ENCODE_ROW: &str = "Stamp & Volume Encode";

/// The encoded volume sections the stamp hands on.
pub(super) struct VolumeSections {
    pub(super) push_forces: Option<PushForcesSection>,
    pub(super) environment_volumes: EnvironmentVolumesSection,
}

/// Stamp each face's animated block id onto its vertices, then encode the
/// push forces and environment volumes. Geometry is final for every reader
/// after this: the stamped state.
pub(super) fn stamp_and_encode(
    geo_result: &mut geometry::GeometryResult,
    animated_face_blocks: Option<&Vec<Option<u32>>>,
    map_data: &map_data::MapData,
    timings: &mut Timings,
) -> VolumeSections {
    let started = Instant::now();
    // The SDF key reads no block ids, so stamping after it is not
    // load-bearing for its cache.
    animated_atlas_stage::stamp_animated_blocks(geo_result, animated_face_blocks);
    let push_forces =
        environment_volumes::encode_push_forces_section(&map_data.environment_volumes);
    // Fluid surfaces intern their textures here, after geometry and movers
    // and just before the mip bake reads the table: a fluid-only texture
    // appends past every world entry, and no earlier stage's cache key sees
    // it.
    let environment_volumes = EnvironmentVolumesSection {
        ai_wake_lead: map_data.ai_wake_lead,
        corpse_budget: map_data.corpse_budget,
        ..environment_volumes::encode_environment_volumes_section(
            &map_data.environment_volumes,
            map_data.initial_gravity,
            &map_data.brush_volumes,
            &mut geo_result.texture_names,
        )
    };
    timings.row(STAMP_ENCODE_ROW, WallSpan::since(started));
    VolumeSections {
        push_forces,
        environment_volumes,
    }
}
