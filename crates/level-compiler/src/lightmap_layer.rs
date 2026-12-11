// Per-light lightmap contribution layers: cache, then composite back into a
// byte-identical pre-BC6H atlas.
// See: context/lib/build_pipeline.md (Lightmap id 22)

use crate::chart_raster::ChartPlacement;
use crate::lightmap_bake::{BlockLayout, Chart};

mod cache_keys;
mod chart_cull;
mod chart_records;
mod chart_walk;
#[cfg(test)]
mod consume_probe;
mod fold;
mod influence;
mod layer_charts;
mod light_directory;
mod light_keys;
mod partition;
mod reach_walk;
#[cfg(test)]
mod reference_bake;
mod shaft_cull;
#[cfg(test)]
mod skip_stats;
mod texel_diff;

pub(crate) use cache_keys::atlas_layout_fingerprint;
pub use cache_keys::{
    section_input_hash, validate_cached_lightmap_section, validate_layer_partition,
};
pub(crate) use chart_cull::{ExactSkips, chart_may_cover, exact_texel_local};
#[cfg(test)]
pub(crate) use chart_records::ChartTexel;
pub(crate) use chart_records::{
    ChartRecords, StoredChart, assemble_layer, chart_frame_digest, chart_tile_count,
    decode_partition, encode_partition, records_fit,
};
pub(crate) use chart_walk::bake_chart_records;
#[cfg(test)]
pub(crate) use chart_walk::bake_light_layer_chart_controlled;
#[cfg(test)]
pub(crate) use chart_walk::for_each_light_layer_chart_texel;
#[cfg(test)]
pub(crate) use chart_walk::{
    bake_light_layer_chart_without_clip_prepass, visit_light_chart_coverage_controlled,
};
#[cfg(test)]
pub(crate) use consume_probe::{ConsumeProbe, ConsumeStep, Consumed};
#[cfg(test)]
pub(crate) use fold::reconstruct_light_texel;
pub use fold::{IncrementalLayerAccumulator, composite_layers, empty_composite};
pub use influence::{LAYER_AABB_PADDING_METERS, geometry_world_aabb, layer_influence_aabb};
pub(crate) use influence::{
    chart_texel_bounds, influence_box_f32, light_may_reach, outward_f32_box,
};
#[cfg(test)]
pub(crate) use layer_charts::ChartWalkProbe;
pub(crate) use layer_charts::{LayerChartIndex, LayerCharts};
pub(crate) use light_directory::{DirectoryChart, DirectoryPartition, LightDirectory};
pub use light_keys::{DIRECTORY_STAGE, LayerKeyContext, PARTITION_STAGE, layer_input_hash};
pub(crate) use light_keys::{
    LightKeys, directory_identity, geometric_digest, light_identities, partition_cache_key,
};
#[cfg(test)]
pub(crate) use light_keys::{test_partition_key, test_stored_layer};
#[cfg(test)]
pub(crate) use partition::CoveredChartTexel;
#[cfg(test)]
use partition::LAYER_HEADER_BYTES;
#[cfg(test)]
use partition::bake_sparse_layer_texel;
pub(crate) use partition::record_is_visible;
pub use partition::{LayerTexel, LightmapLayer};
pub(crate) use reach_walk::{ReachMismatchSlot, ReachTally, ReachWalk};
#[cfg(test)]
pub(crate) use reference_bake::{
    bake_light_layer, bake_light_layer_controlled, bake_light_layer_full_sets,
};
pub(crate) use shaft_cull::{EMITTER_SLACK, FRAME_NORM_LIMIT, FRAME_SKEW_LIMIT, ShaftScene};
#[cfg(test)]
pub(crate) use shaft_cull::{SHAFT_TILE_TEXELS, ShaftCull};
#[cfg(test)]
pub(crate) use skip_stats::{ChartTally, ReachPhase, SkipStats};
pub(crate) use texel_diff::{ChartBaseline, SegmentCapsule, flagged_tile_share, start_reach};

/// Bump when the per-light layer payload format or the single-light bake math
/// changes. Folded into every `"lightmap_layer"` cache key, so a bump
/// invalidates all cached layers and forces a re-bake. Each cached stage owns
/// its own version constant and bumps independently — the layer codec evolves
/// separately from the per-group SH and animated-weight-map stages.
///
/// v7: layers are internal bake layers holding packed cell blocks.
///
/// v8: soft-visibility seeds key on the chart's frame and texel
/// (`chart_raster::chart_texel_seed`), not bake-layer coordinates.
///
/// v9: shadow rays test the chart walk's last occluding triangle first, which
/// also catches a hit the box test misses by rounding where the triangle meets
/// its box's boundary.
///
/// v10: texel visibility is filtered over a one-texel receiver footprint
/// (`texel_footprint`) unless `--no-penumbra-floor`.
///
/// v11: soft-light footprint samples pair with emitter samples by crossing
/// direction; clear footprint rays test their skipped lead-in; clip segments
/// are tested from the texel centre itself; the probe ring sits at a fixed
/// 0.6 texel at every count.
///
/// v12: a point or spot light whose emitter sphere reaches into geometry
/// (`texel_footprint::embedded_emitter_fraction`) traces every footprint
/// sample, with no probe early-out; the key's geometry bound holds the
/// emitter sphere.
///
/// v13: such a light is flagged only when at least
/// `EMBEDDED_EMITTER_MIN_DIRECTIONS` of the test's directions are embedded,
/// and a flagged light keeps the all-blocked probe early-out (stores 0),
/// skipping only the all-clear one.
///
/// v14: a chart may be stored transposed, so a texel's atlas index maps to
/// the chart through its placement's orientation.
///
/// v15: partitions hold chart-relative records (chart id, frame, tile
/// verdicts, chart-interior texels) for every texel the light reaches at
/// some colour, keyed by the light's geometric fields, its reach geometry by
/// stable triangle id and the charts' frames, never placement, intensity or
/// colour; a per-light `"lightmap_light"` directory names them.
///
/// v16: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub const LAYER_FORMAT_VERSION: u32 = 16;

/// Bump when the composite/dilate/`encode_section` pipeline, the memo entry's
/// layout or `LightmapSection::to_bytes` serialization changes. Folded into the
/// `"lightmap_section"` cache key (the second-level memo of the composited
/// section), so a bump invalidates every cached section and forces a recompose.
///
/// Scoped differently from [`LAYER_FORMAT_VERSION`]: that constant covers the
/// per-light layer payload and single-light bake math; this one covers how
/// those layers are composited and encoded into the shipped `Lightmap` (id 22)
/// bytes. The scopes are disjoint, but a `LAYER_FORMAT_VERSION` bump also
/// invalidates every section entry — `section_input_hash` folds
/// `LAYER_FORMAT_VERSION` directly, so the section key changes with it.
/// Bump `LIGHTMAP_SECTION_VERSION` only when the composite/dilate/encode
/// pipeline, the entry layout, `LightmapSection::to_bytes` format or the
/// texel-step detector's verdicts change independently (the entry stores its
/// report; only the threshold is keyed).
///
/// v4: id 22 v3, per-cell blocks sliced from each encoded bake layer.
///
/// v5: the entry leads with the texel-step report, so a hit repeats the
/// detector's warnings.
///
/// v6: dilation and the direction reduction walk a transposed chart's
/// texels in the chart's own order.
///
/// v7: id 22 v4, each plane stored coded; the entry holds the stored form and
/// the key folds the codec identity.
///
/// v8: the entry lists the block-memo key inputs of its blocks after the
/// report, so a hit keeps the block entries.
pub const LIGHTMAP_SECTION_VERSION: u32 = 8;

/// The shared atlas a single-light layer bakes against. Produced once by
/// `lightmap_bake::prepare_atlas` with the full static-light set, then threaded
/// into every single-light bake so all layers share one chart layout.
///
/// `placements` and the dimensions describe the internal bake layers; `layout`
/// names the cell blocks the encoders slice out of them.
pub struct SharedAtlas<'a> {
    pub charts: &'a [Chart],
    pub placements: &'a [ChartPlacement],
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub layout: &'a BlockLayout,
}

pub fn atlas_layer_count(atlas: &SharedAtlas<'_>) -> u32 {
    atlas
        .placements
        .iter()
        .map(|placement| placement.layer + 1)
        .max()
        .unwrap_or(1)
}

#[cfg(test)]
mod record_tests;
#[cfg(test)]
mod tests;
