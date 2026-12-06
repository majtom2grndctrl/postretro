// The standalone layered lightmap bake: each bake layer baked, dilated, encoded and dropped in turn.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::sync::Mutex;

use bvh::bvh::Bvh;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::lightmap::{LIGHTMAP_POOL_LAYER_EDGE, LightmapSection};
use rayon::prelude::*;

use super::{
    BlockLayout, BlockOrdering, BlockSectionBuilder, Chart, CompositedAtlas, DIRECTION_TEXEL_SCALE,
    LightmapBakeCtx, LightmapBakeError, LightmapBakeOutput, LightmapConfig, PreparedAtlas,
    pack_cut_charts, plan_cut_charts, reference, scatter_chart_into_atlas,
};
use crate::bake_control::BakeControl;
use crate::bvh_build::BvhPrimitive;
use crate::chart_raster::ChartPlacement;
use crate::geometry::GeometryResult;
use crate::map_data::MapLight;

/// Bake a directional lightmap. Returns a section without blocks when there is nothing to bake.
pub fn bake_lightmap(
    inputs: &mut LightmapBakeCtx<'_>,
    config: &LightmapConfig,
) -> Result<LightmapBakeOutput, LightmapBakeError> {
    bake_lightmap_controlled(inputs, config, &BakeControl::unrestricted())
}

pub fn bake_lightmap_controlled(
    inputs: &mut LightmapBakeCtx<'_>,
    config: &LightmapConfig,
    control: &BakeControl,
) -> Result<LightmapBakeOutput, LightmapBakeError> {
    let cut = plan_cut_charts(
        inputs.geometry,
        inputs.lights,
        config.lightmap_density,
        inputs.scale_regions,
        LIGHTMAP_POOL_LAYER_EDGE,
        crate::working_set::DEFAULT_MAX_BYTES,
        config.uncompressed_irradiance,
    )?;
    // The caller's BVH indexes the geometry as it stood before this call; a
    // cut rewrites the index buffer under it. The compiler pipeline cuts in
    // its atlas stage and rebuilds the BVH there.
    assert!(
        cut.face_remap.is_none(),
        "bake_lightmap cannot cut an oversize face under a prebuilt BVH;          prepare the atlas and rebuild the BVH first"
    );
    let prepared = pack_cut_charts(
        inputs.geometry,
        inputs.lights,
        cut.charts,
        cut.cut_parents,
        BlockOrdering::by_cell_id(DIRECTION_TEXEL_SCALE),
        LIGHTMAP_POOL_LAYER_EDGE,
        &BakeControl::unrestricted(),
    )?;

    bake_prepared_lightmap_controlled(inputs, config, prepared, control)
}

/// Bake a directional lightmap from an atlas prepared by an earlier pipeline
/// stage. This is the production seam used when SH work must observe geometry
/// before lightmap UV assignment while the lightmap bake consumes that exact
/// prepared layout afterward.
pub fn bake_prepared_lightmap_controlled(
    inputs: &mut LightmapBakeCtx<'_>,
    config: &LightmapConfig,
    prepared: PreparedAtlas,
    control: &BakeControl,
) -> Result<LightmapBakeOutput, LightmapBakeError> {
    let area_sample_count = config.area_sample_count;

    // No static lights, or atlas prep produced no placements → emit a section with no blocks
    // but return the planned charts/placements so downstream animated-light passes still have
    // per-face UV bounds.
    if inputs.lights.is_empty() || prepared.placements.is_empty() {
        return Ok(LightmapBakeOutput {
            section: LightmapSection::empty(prepared.layout.direction_texel_scale),
            charts: prepared.charts,
            placements: prepared.placements,
            atlas_width: prepared.atlas_width,
            atlas_height: prepared.atlas_height,
            layer_count: prepared.layer_count,
            layout: prepared.layout,
        });
    }

    // Disjoint-direct exclusion lives HERE, at the direct lightmap consumer —
    // not in the `StaticBakedLights` namespace (which keys on position so it can
    // also feed the SH base bake with every baked-tier light). Drop `sdf`-typed
    // lights so `lm_irr` holds only `static_light_map` lights; the `sdf` lights'
    // direct term resolves at runtime via the per-light SDF trace. Their SH
    // bounce is unaffected (the namespace still carries them to SH).
    let static_lights: Vec<&MapLight> = inputs
        .lights
        .entries()
        .iter()
        .map(|e| e.light)
        .filter(|l| l.shadow_type != crate::map_data::ShadowType::Sdf)
        .collect();

    let charts = prepared.charts;
    let placements = prepared.placements;
    let atlas_w = prepared.atlas_width;
    let atlas_h = prepared.atlas_height;
    let layer_count = prepared.layer_count;
    let layout = prepared.layout;

    control.publish_total(placements.len());
    let section = bake_layered_section_controlled(
        inputs.bvh,
        inputs.primitives,
        inputs.geometry,
        &static_lights,
        &charts,
        &placements,
        &layout,
        atlas_w,
        atlas_h,
        layer_count,
        area_sample_count,
        config.penumbra_floor,
        config.uncompressed_irradiance,
        config.section_codec,
        control,
    );

    Ok(LightmapBakeOutput {
        section,
        charts,
        placements,
        atlas_width: atlas_w,
        atlas_height: atlas_h,
        layer_count,
        layout,
    })
}

/// Bake, dilate, encode, and discard one bake layer at a time, keeping only
/// the blocks sliced out of it.
///
/// This is the shipping cold path. The layer loop is deliberately serial and
/// ascending. Chart work remains parallel within one layer, but every worker
/// joins before that layer is dilated, encoded, and dropped. The whole-atlas
/// [`reference::bake_monolithic_atlas_controlled`] builder remains as the
/// reference kernel for byte-identity tests.
#[allow(clippy::too_many_arguments)]
pub(super) fn bake_layered_section_controlled(
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    static_lights: &[&MapLight],
    charts: &[Chart],
    placements: &[ChartPlacement],
    layout: &BlockLayout,
    atlas_w: u32,
    atlas_h: u32,
    layer_count: u32,
    area_sample_count: u32,
    penumbra_floor: bool,
    uncompressed_irradiance: bool,
    section_codec: BlockCodec,
    control: &BakeControl,
) -> LightmapSection {
    debug_assert_eq!(charts.len(), placements.len());

    // Once per light, keyed by position in `static_lights`, as the
    // production stage tests its layer lights.
    let embedded_emitters = reference::embedded_emitters(
        bvh,
        primitives,
        geometry,
        static_lights,
        penumbra_floor,
        control,
    );
    let mut builder = BlockSectionBuilder::new(layout, uncompressed_irradiance, section_codec);
    for layer in 0..layer_count {
        // Keep the layer's full-resolution f32 buffers scoped to this block:
        // the plane drops once its blocks are encoded, bounding the
        // uncompressed working set to one bake layer.
        let atlas = bake_atlas_layer_controlled(
            bvh,
            primitives,
            geometry,
            static_lights,
            charts,
            placements,
            atlas_w,
            atlas_h,
            layer,
            area_sample_count,
            penumbra_floor,
            &embedded_emitters,
            control,
        );
        builder.push_layer(layer, &atlas);
    }
    builder.finish()
}

/// Bake one global atlas layer into a one-layer composited buffer.
///
/// The placement only routes the scatter, its layer rebased to 0 because the
/// temporary atlas has exactly one layer; seeds come from the chart, not the
/// placement.
#[allow(clippy::too_many_arguments)]
pub(super) fn bake_atlas_layer_controlled(
    bvh: &Bvh<f32, 3>,
    primitives: &[BvhPrimitive],
    geometry: &GeometryResult,
    static_lights: &[&MapLight],
    charts: &[Chart],
    placements: &[ChartPlacement],
    atlas_w: u32,
    atlas_h: u32,
    target_layer: u32,
    area_sample_count: u32,
    penumbra_floor: bool,
    embedded_emitters: &crate::texel_footprint::EmbeddedEmitters,
    control: &BakeControl,
) -> CompositedAtlas {
    // Collect serially from the chart/leaf order emitted by the planner. The
    // vector is only face indices, not per-texel bake data, and makes the
    // layer selection deterministic before per-chart work fans out.
    let layer_faces: Vec<usize> = placements
        .iter()
        .enumerate()
        .filter_map(|(face_idx, placement)| (placement.layer == target_layer).then_some(face_idx))
        .collect();

    // `pack_layers` assigns every chart a disjoint rectangle, so a chart can
    // bake independently. Keep only one local chart buffer per admitted worker
    // and scatter it immediately; collecting every chart buffer would duplicate
    // the uncompressed layer working set.
    let atlas = Mutex::new(CompositedAtlas::zeroed(atlas_w, atlas_h, 1));

    layer_faces.par_iter().for_each(|&face_idx| {
        // Parallel work items must enter exactly once at their outermost
        // boundary. In particular, `checkpoint` alone would honor pause while
        // bypassing the compiler's `-j` concurrency cap.
        let _permit = control.governor().enter();
        let chart = &charts[face_idx];
        let placement = &placements[face_idx];
        let chart_atlas = reference::bake_face_chart(
            bvh,
            primitives,
            geometry,
            static_lights,
            chart,
            area_sample_count,
            penumbra_floor,
            embedded_emitters,
        );

        // This lock only protects finite row-wise memcpy operations. It never
        // waits on another permit or on stage completion, so holding the permit
        // while waiting for the lock cannot form a nested-wait deadlock. A
        // degenerate chart's local buffer is all-default and intentionally has
        // no scatter work.
        let has_texels = chart.uv_extent[0] > 0.0 && chart.uv_extent[1] > 0.0;
        if has_texels {
            let mut atlas = atlas
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let rebased_placement = ChartPlacement {
                layer: 0,
                ..*placement
            };
            scatter_chart_into_atlas(&chart_atlas, &rebased_placement, &mut atlas);
        }
        // Progress means charts baked. A degenerate chart returns an empty
        // local contribution with no work done, so it advances cached.
        if has_texels {
            control.advance_fresh(1);
        } else {
            control.advance_cached(1);
        }
    });

    let mut atlas = atlas
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    // Dilation deliberately remains sequential and un-gated after every chart
    // has scattered, preserving the serial bake's post-pass ordering.
    atlas.dilate();
    atlas
}
