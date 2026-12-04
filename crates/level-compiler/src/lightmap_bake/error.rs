// Errors the lightmap bake surfaces: atlas overflow, chart density and extent, and the working-set floor.
// See: context/lib/build_pipeline.md §Compiler pipeline

use thiserror::Error;

/// Errors surfaced from the lightmap bake stage. Caller can retry at a coarser texel density.
#[derive(Debug, Error)]
pub enum LightmapBakeError {
    #[error(
        "lightmap pre-cut working-set lower bound {minimum} bytes exceeds budget {budget} bytes (--working-set-max-size), refused before face cutting"
    )]
    WorkingSetMinimumExceeded { minimum: u64, budget: u64 },
    #[error(
        "lightmap atlas layer overflow: the charts need {layer_count} bake layers but the \
         compiler allows at most {max}; raise `--lightmap-density` (or `_lightmap_density`), \
         lower a region's `_lightmap_scale`, or split the map"
    )]
    LayerOverflow { layer_count: u32, max: u32 },
    #[error(
        "lightmap chart has an invalid resolved density: face {face_index} resolved to \
         {density_m_per_texel} m/texel; scale regions must yield a finite positive density"
    )]
    InvalidChartDensity {
        face_index: usize,
        density_m_per_texel: f32,
    },
    #[error(
        "lightmap chart dimension overflow: face {face_index} {axis} extent {extent_m} m at \
         {density_m_per_texel} m/texel requires {texels} texels; raise `--lightmap-density` or \
         reduce `_lightmap_scale`"
    )]
    ChartDimensionOverflow {
        face_index: usize,
        axis: &'static str,
        extent_m: f32,
        density_m_per_texel: f32,
        texels: f32,
    },
    #[error(
        "lightmap leaf too large: leaf {leaf_index}'s {chart_count} chart(s) can't fit a single \
         {max_dim}x{max_dim} atlas layer (an uncut chart past the layer, or a leaf whose charts \
         must share one). Raise `--lightmap-density` or split the map."
    )]
    LeafTooLarge {
        leaf_index: u32,
        chart_count: usize,
        max_dim: u32,
    },
    #[error(
        "lightmap block count {count} exceeds the vertex block-id limit {max}: vertices name a \
         block as a u16 `id + 1`, and a cell past one pool layer counts every one of its \
         blocks. Coarsen the lightmap density, or bake fewer lightmapped cells."
    )]
    BlockCountOverflow { count: usize, max: u32 },
}
