//! Stamping animated block ids onto the geometry, then encoding the push
//! forces and environment volumes, after the SDF and before the mip bake.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::borrow::Cow;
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
/// after this: the stamped state. `see_through` flags the world brushes that
/// hide no fluid face behind or inside them.
pub(super) fn stamp_and_encode(
    geo_result: &mut geometry::GeometryResult,
    animated_face_blocks: Option<&Vec<Option<u32>>>,
    map_data: &map_data::MapData,
    see_through: &[bool],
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
            &solid_brushes(&map_data.brush_volumes, see_through),
            &mut geo_result.texture_names,
        )
    };
    timings.row(STAMP_ENCODE_ROW, WallSpan::since(started));
    VolumeSections {
        push_forces,
        environment_volumes,
    }
}

/// The brushes of `brushes` that `see_through` does not flag, borrowed whole
/// when it flags none.
fn solid_brushes<'a>(
    brushes: &'a [map_data::BrushVolume],
    see_through: &[bool],
) -> Cow<'a, [map_data::BrushVolume]> {
    if !see_through.contains(&true) {
        return Cow::Borrowed(brushes);
    }
    let solid = brushes.iter().zip(see_through);
    Cow::Owned(
        solid
            .filter(|&(_, &see_through)| !see_through)
            .map(|(brush, _)| brush.clone())
            .collect(),
    )
}
