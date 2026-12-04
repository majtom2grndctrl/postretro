// Test-only whole-layer bakes: the face walk the stage's partition window replaces.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use rayon::prelude::*;

use super::chart_walk::bake_light_layer_chart_clipped;
use super::{ExactSkips, LayerTexel, LightmapLayer, SharedAtlas, atlas_layer_count};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::geometry::GeometryResult;
use crate::map_data::MapLight;
use crate::texel_footprint::{ProbeEarlyOut, has_embedded_emitter};

/// Bake one light's contribution layer across the shared atlas, walking every
/// chart of each layer with `exact_skips`.
///
/// Mirrors `bake_face_chart`'s per-texel structure exactly but for a single
/// light: same chart interior walk, same `chart_texel_seed`, same Lambert +
/// visibility math (`light_texel_contribution_and_visibility_with`, fed a
/// `TexelSampler` built once per chart rather than per texel). Directional lights are
/// evaluated across every chart texel, but sparse records are emitted only for
/// analytically reached, contributing samples.
///
/// The sparse set is the subset of chart interiors reached by this light before
/// visibility. The compositor derives atlas coverage and fallback normals from
/// the shared chart walk rather than from each light's records.
///
/// Test-only: prl-build bakes through the partition window
/// (`lightmap_stage::partitions`). This face walk plans no charts, so the
/// chart coverage cull never applies to it whatever `exact_skips` says; the
/// shaft cull follows `exact_skips.shaft_cull`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_light_layer(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    penumbra_floor: bool,
    exact_skips: ExactSkips,
    control: &BakeControl,
) -> Vec<LightmapLayer> {
    // Once for the light, before any layer, as the production stage tests it.
    let embedded_emitter = embedded_emitter_flag(light, bvh, primitives, geometry, penumbra_floor);
    (0..atlas_layer_count(atlas))
        .map(|target_layer| {
            bake_light_layer_on(
                light,
                atlas,
                bvh,
                primitives,
                geometry,
                target_layer,
                area_sample_count,
                penumbra_floor,
                ProbeEarlyOut::for_light(embedded_emitter),
                exact_skips,
                control,
            )
        })
        .collect()
}

/// The light's embedded-emitter flag as the production stage tests it: only
/// with the floor on, which alone reads it.
#[cfg(test)]
fn embedded_emitter_flag(
    light: &MapLight,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    penumbra_floor: bool,
) -> bool {
    penumbra_floor && has_embedded_emitter(light, bvh, primitives, geometry)
}

/// Bake one light's cacheable contribution for exactly one atlas array layer,
/// walking every chart on it with `exact_skips` ([`bake_light_layer`]'s face
/// walk). With [`ExactSkips::OFF`] it is free of both exact skips: the
/// reference a skipped bake is held against.
///
/// `target_layer` is deliberately part of both the returned partition's
/// containment and its cache key. A partition never carries texels from a
/// neighbouring atlas layer.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_light_layer_controlled(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    target_layer: u32,
    area_sample_count: u32,
    penumbra_floor: bool,
    exact_skips: ExactSkips,
    control: &BakeControl,
) -> LightmapLayer {
    // One light and one layer, so the light's emitter test runs here; the
    // production stage runs it once per light before any partition, and
    // [`bake_light_layer`] once before its layers.
    let embedded_emitter = embedded_emitter_flag(light, bvh, primitives, geometry, penumbra_floor);
    bake_light_layer_on(
        light,
        atlas,
        bvh,
        primitives,
        geometry,
        target_layer,
        area_sample_count,
        penumbra_floor,
        ProbeEarlyOut::for_light(embedded_emitter),
        exact_skips,
        control,
    )
}

/// [`bake_light_layer_controlled`] with the light's footprint early-out
/// already chosen from its emitter flag ([`embedded_emitter_flag`]).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn bake_light_layer_on(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    target_layer: u32,
    area_sample_count: u32,
    penumbra_floor: bool,
    early_out: ProbeEarlyOut,
    exact_skips: ExactSkips,
    control: &BakeControl,
) -> LightmapLayer {
    let face_indices: Vec<usize> = atlas
        .placements
        .iter()
        .enumerate()
        .filter_map(|(face_idx, placement)| (placement.layer == target_layer).then_some(face_idx))
        .collect();
    bake_light_layer_for_faces(
        light,
        atlas,
        bvh,
        primitives,
        geometry,
        &face_indices,
        target_layer,
        area_sample_count,
        penumbra_floor,
        early_out,
        exact_skips,
        control,
    )
}

/// [`bake_light_layer`] floored with the probe early-out off
/// ([`ProbeEarlyOut::Off`]) and both exact skips off ([`ExactSkips::OFF`]):
/// the full-set reference a measurement holds the floored bake against, which
/// neither an early-out nor a skip can bias.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_light_layer_full_sets(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    area_sample_count: u32,
    control: &BakeControl,
) -> Vec<LightmapLayer> {
    (0..atlas_layer_count(atlas))
        .map(|target_layer| {
            bake_light_layer_on(
                light,
                atlas,
                bvh,
                primitives,
                geometry,
                target_layer,
                area_sample_count,
                true,
                ProbeEarlyOut::Off,
                ExactSkips::OFF,
                control,
            )
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn bake_light_layer_for_faces(
    light: &MapLight,
    atlas: &SharedAtlas<'_>,
    bvh: &bvh::bvh::Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    face_indices: &[usize],
    target_layer: u32,
    area_sample_count: u32,
    penumbra_floor: bool,
    early_out: ProbeEarlyOut,
    exact_skips: ExactSkips,
    control: &BakeControl,
) -> LightmapLayer {
    let layer_count = atlas_layer_count(atlas);
    // One scene per call, built by the first chart walk that takes a shaft
    // test, inside its permit, as the stage's partitions build theirs.
    let shaft_scene = std::sync::OnceLock::new();
    // `par_iter().map().collect()` is indexed: the outer collection retains
    // planner order even while ray work runs concurrently. Flattening those
    // per-chart buffers therefore preserves the cache payload's established
    // chart/row/column order exactly.
    let per_chart_texels: Vec<Vec<LayerTexel>> = face_indices
        .par_iter()
        .map(|&face_idx| {
            bake_light_layer_chart_clipped(
                light,
                atlas,
                face_idx,
                bvh,
                primitives,
                geometry,
                area_sample_count,
                penumbra_floor,
                early_out,
                true,
                exact_skips,
                &shaft_scene,
                None,
                control,
            )
        })
        .collect();

    let mut texels: Vec<LayerTexel> = per_chart_texels.into_iter().flatten().collect();
    texels.sort_unstable_by_key(|texel| texel.idx);
    LightmapLayer {
        atlas_width: atlas.atlas_width,
        atlas_height: atlas.atlas_height,
        layer_count,
        target_layer,
        texels,
    }
}
