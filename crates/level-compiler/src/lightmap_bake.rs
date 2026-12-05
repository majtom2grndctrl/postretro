// Directional lightmap baker: re-exports the bake from its submodules and owns the shared config types.
// See: context/lib/build_pipeline.md §Compiler pipeline

use bvh::bvh::Bvh;
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::lightmap::LightmapSection;

mod area_visibility;
mod atlas_layout;
mod atlas_pack;
mod block_close;
mod block_layout;
mod cell_blocks;
mod charts;
mod composited;
mod dilate;
mod emitter_samples;
mod encode;
mod error;
mod face_cut;
mod layered;
mod light_term;
mod pack_heuristics;
mod reference;
mod soft_visibility;
mod working_set;
#[cfg(test)]
pub use working_set::FloorOverrun;
#[cfg(test)]
pub(crate) use working_set::minimum_working_set_bytes;

pub(crate) use area_visibility::{
    AreaProbeVisibility, area_clear_visibility, area_probe_visibility, area_sampler,
};
#[cfg(test)]
pub(crate) use atlas_layout::prepare_atlas_within;
use atlas_layout::scatter_chart_into_atlas;
pub use atlas_layout::{
    CutCharts, PreparedAtlas, pack_cut_charts, plan_cut_charts, prepare_atlas,
    prepare_atlas_ordered,
};
#[cfg(test)]
pub(crate) use atlas_layout::{chart_texel_position, quantize_lightmap_uv};
pub(crate) use atlas_pack::MaxRects;
#[cfg(test)]
pub(crate) use atlas_pack::{pack_layers, pack_layers_with_layer_limit};
pub use composited::CompositedAtlas;
#[cfg(test)]
use composited::composited_atlas_texel_count;
pub(crate) use emitter_samples::{
    area_sample_target, emitter_lattice_spin, emitter_radius, hard_ray_target,
    probe_sample_direction,
};
pub use error::LightmapBakeError;
#[cfg(test)]
use layered::{bake_atlas_layer_controlled, bake_layered_section_controlled};
pub use layered::{bake_lightmap, bake_lightmap_controlled, bake_prepared_lightmap_controlled};
#[cfg(test)]
pub(crate) use light_term::{
    LIGHT_TEXEL_CONTRIBUTION_EPSILON_SQUARED, light_texel_contribution_and_visibility,
    light_texel_is_covered,
};
pub(crate) use light_term::{
    contribution_covers_shadowmask, directional_light_direction, falloff,
    light_contribution_and_direction, light_is_dark, light_texel_contribution,
    light_texel_contribution_and_visibility_with, light_texel_reached, spot_cone_angles,
};
#[cfg(test)]
use soft_visibility::probe_indices;
#[cfg(test)]
pub(crate) use soft_visibility::soft_visibility;
pub(crate) use soft_visibility::{
    DEFAULT_AREA_SAMPLE_COUNT, SOFT_PROBE_SAMPLES, SoftProbes, fold_soft_visibility_constants,
    soft_visibility_early_out, soft_visibility_one_sample, soft_visibility_with,
};

pub(crate) use block_close::block_close_scratch_bytes;
#[cfg(test)]
pub(crate) use block_close::stored_bound;
pub use block_layout::{BlockLayout, BlockOrdering, CellBlock};
pub(crate) use cell_blocks::{BlockSlot, pack_cell_block_reserving};
#[cfg(test)]
pub(crate) use cell_blocks::{
    CANDIDATE_WIDTHS, PackedBlock, pack_cell_block, pack_cell_sub_blocks,
};
pub use charts::{Chart, ChartWindow};
pub(crate) use encode::{BlockSectionBuilder, copy_unit_rect, irradiance_format};
pub use face_cut::CutParent;
pub(crate) use face_cut::cut_map_key_bytes;
#[cfg(test)]
pub(crate) use face_cut::{plan_face_cuts, planned_chart_area};
#[cfg(test)]
pub(crate) use pack_heuristics::PACK_HEURISTICS;
pub use pack_heuristics::PackHeuristic;
pub(crate) use pack_heuristics::PackRules;
#[cfg(test)]
pub(crate) use reference::{bake_monolithic_atlas, bake_monolithic_atlas_controlled};

use crate::bvh_build::BvhPrimitive;
use crate::chart_raster::ChartPlacement;
use crate::geometry::GeometryResult;
use crate::light_namespaces::StaticBakedLights;
use crate::map_data::MapLightmapScaleRegion;

/// Default atlas texel density: 2.5 cm per texel.
pub const DEFAULT_TEXEL_DENSITY_METERS: f32 = 0.025;

/// Default per-axis reduction for the static dominant-direction atlas.
///
/// The irradiance atlas stays at the planned chart resolution. Direction is a
/// lower-frequency signal, so its post-composite representation can be stored
/// at half resolution per axis without moving chart UVs or atlas placement.
pub const DIRECTION_TEXEL_SCALE: u32 = 2;

/// Atlas width/height when no face would fit otherwise. Power-of-two for BC6H block alignment.
/// The 4-alignment BC6H requires is satisfied for free since dimensions are always power-of-two
/// ≥ 4 here, meaning `ceil(w/4)` is always exact (no partial trailing block).
pub(crate) const MIN_ATLAS_DIMENSION: u32 = 64;

/// Largest internal bake-layer edge. Bake layers are compiler working planes,
/// never shipped. The layer packer sizes a layer to the smallest power of two
/// that holds the largest group alone, and a cell block is at most one pool
/// layer (`LIGHTMAP_POOL_LAYER_EDGE`), so cell-block packing passes this cap
/// but never needs it. It binds the chart-level packer tests and the dry run
/// use, whose leaf groups no pool layer bounds, and the shadowmask width limit
/// derives from it.
pub(crate) const MAX_ATLAS_DIMENSION: u32 = 8192;

pub(crate) use crate::ray_traversal::RAY_EPSILON;

/// Shadow ray length for directional lights (no position, so must exceed the world diagonal).
pub(crate) const DIRECTIONAL_LIGHT_RAY_LENGTH_METERS: f32 = 10_000.0;

pub struct LightmapBakeCtx<'a> {
    pub bvh: &'a Bvh<f32, 3>,
    pub primitives: &'a [BvhPrimitive],
    /// Mutable: baker writes per-vertex lightmap UVs back after atlas placement.
    pub geometry: &'a mut GeometryResult,
    pub lights: &'a StaticBakedLights<'a>,
    /// Ordered compiler-only brush regions that override per-chart lightmap
    /// density. Both warm and cold paths must pass the map's same ordered set.
    pub scale_regions: &'a [MapLightmapScaleRegion],
}

/// CLI-driven configuration for the lightmap bake.
///
/// The cold bake consumes this directly. The warm path owns its cache keys
/// separately, so encode-only fields must also be folded into
/// `lightmap_layer::section_input_hash` rather than relying on this serde
/// derivation alone.
#[derive(serde::Serialize)]
pub struct LightmapConfig {
    pub lightmap_density: f32,
    /// Area-sample count for soft-shadow penumbra visibility (Task 6 knob).
    /// Folded into this stage's `input_hash`, so raising it invalidates the
    /// cache and re-bakes at the higher quality. Default [`DEFAULT_AREA_SAMPLE_COUNT`].
    pub area_sample_count: u32,
    /// Debug bypass for the BC6H compression step. When `true` the irradiance
    /// blob is emitted as uncompressed `Rgba16Float` (the pre-Task-3 layout) so
    /// the bake side stays byte-identical to legacy output for owner-side A/B
    /// comparisons. Default is `false` — BC6H is the production storage. The
    /// field participates in `LightmapConfig`'s serde derivation, so flipping
    /// the bool re-keys the cache; flipping it never silently serves a stale
    /// bake from the wrong format.
    pub uncompressed_irradiance: bool,
    /// Per-axis scale for the post-composite static-direction atlas. The CLI
    /// admits only powers of two up to [`MIN_ATLAS_DIMENSION`]; direct callers
    /// are normalized before encoding so no zero-sized direction atlas can be
    /// emitted.
    pub direction_texel_scale: u32,
    /// Receiver footprint floor (`texel_footprint`): each texel's per-light
    /// visibility is filtered over a one-texel cone footprint so no baked edge
    /// steps between texels. Off bakes centre-point visibility and drops the
    /// embedded-emitter test on every path, so probe-point bakes keep their
    /// 4-probe early-out for every light; output equals the pre-floor bake.
    /// Default [`crate::texel_footprint::PENUMBRA_FLOOR_DEFAULT`].
    pub penumbra_floor: bool,
    /// How ids 22 and 42 store each plane. Zstd unless `--section-codec raw`,
    /// a diagnostic that writes an uncoded build of the same layout. Coding
    /// runs at encode time, so the section memos hold the stored form; their
    /// keys fold the codec's identity.
    pub section_codec: BlockCodec,
}

/// Output of a lightmap bake pass. The animated weight-map baker consumes
/// `charts` + `placements` + the bake-layer size to resolve chunk rects, and
/// `layout` to key them in cell-block texels.
#[derive(Debug)]
pub struct LightmapBakeOutput {
    pub section: LightmapSection,
    pub charts: Vec<Chart>,
    /// Bake-layer placements, parallel to `charts`. Empty when the bake
    /// short-circuits.
    pub placements: Vec<ChartPlacement>,
    pub atlas_width: u32,
    pub atlas_height: u32,
    /// Internal bake layers.
    pub layer_count: u32,
    pub layout: BlockLayout,
}

pub fn log_stats(section: &LightmapSection, texel_density: f32, static_light_count: usize) {
    let texels: u64 = section
        .blocks
        .iter()
        .map(|b| u64::from(b.width) * u64::from(b.height))
        .sum();
    let largest = section
        .blocks
        .iter()
        .map(|b| (b.width, b.height))
        .max_by_key(|&(w, h)| u32::from(w) * u32::from(h))
        .unwrap_or((0, 0));
    log::info!(
        "Lightmap: {} cell blocks ({} texels, largest {}x{}), {} m/texel, {} static lights baked, \
         irr={} B, dir={} B",
        section.blocks.len(),
        texels,
        largest.0,
        largest.1,
        texel_density,
        static_light_count,
        section
            .blocks
            .iter()
            .map(|b| b.irradiance.len())
            .sum::<usize>(),
        section
            .blocks
            .iter()
            .map(|b| b.direction.len())
            .sum::<usize>(),
    );
}

#[cfg(test)]
mod penumbra_ab_tests;
#[cfg(test)]
mod reseed_baseline_tests;
#[cfg(test)]
mod tests;
