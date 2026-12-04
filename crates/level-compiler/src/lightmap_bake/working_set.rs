// Pre-cut lower bound on the lightmap stage's encoded irradiance bytes, reported, never refused.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 10, Atlas preparation)

use postretro_level_format::lightmap::MAX_LIGHTMAP_BLOCKS;

use super::{Chart, LightmapBakeError};
use crate::chart_raster::CHART_PADDING_TEXELS;
use crate::geometry::GeometryResult;

/// Uncut charts pay their padded extent. A cut face pays only its polygon's
/// projected texel area: windows missing the polygon never become blocks.
/// This runs before planning the cut grid, so extreme density remains cheap.
#[cfg(test)]
pub(crate) fn minimum_working_set_bytes(
    geometry: &GeometryResult,
    charts: &[Chart],
    pool_edge: u32,
    uncompressed_irradiance: bool,
) -> u64 {
    minimum_texels(geometry, charts, pool_edge).saturating_mul(if uncompressed_irradiance {
        8
    } else {
        1
    })
}

/// Texels no packing undercuts: each uncut chart's padded extent, each cut
/// face's polygon area on its own grid, rounded down.
fn minimum_texels(geometry: &GeometryResult, charts: &[Chart], pool_edge: u32) -> u64 {
    let mut area = 0u64;
    for (face, chart) in charts.iter().enumerate() {
        let texels = if chart.width_texels <= pool_edge && chart.height_texels <= pool_edge {
            u64::from(chart.width_texels) * u64::from(chart.height_texels)
        } else {
            let range = geometry.face_index_ranges[face];
            let indices = &geometry.geometry.indices
                [range.index_offset as usize..(range.index_offset + range.index_count) as usize];
            let u = chart.u_axis.as_dvec3();
            let v = chart.v_axis.as_dvec3();
            let projected_area: f64 = indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|tri| {
                    let p = |i: u32| {
                        glam::Vec3::from(geometry.geometry.vertices[i as usize].position).as_dvec3()
                    };
                    let a = p(tri[1]) - p(tri[0]);
                    let b = p(tri[2]) - p(tri[0]);
                    (a.dot(u) * b.dot(v) - a.dot(v) * b.dot(u)).abs() * 0.5
                })
                .sum();
            let padding = 2 * CHART_PADDING_TEXELS;
            let pitch_u = f64::from(chart.width_texels.saturating_sub(padding))
                / f64::from(chart.uv_extent[0]);
            let pitch_v = f64::from(chart.height_texels.saturating_sub(padding))
                / f64::from(chart.uv_extent[1]);
            // Round down: this is a lower bound, never a packing estimate.
            (projected_area * pitch_u * pitch_v).floor() as u64
        };
        area = area.saturating_add(texels);
    }
    area
}

/// Atlas preparation's floor overrun: the stage's lower bound past its
/// budget, reported by name; the build goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorOverrun {
    pub minimum: u64,
    pub budget: u64,
}

/// Check the lower bound before any face is cut. Past `budget` it warns by
/// name and the build goes on: an overrun means the baker needs smaller
/// units, not that the design must shrink. It fails only what packing
/// would: the bound's texels cannot fit in `MAX_LIGHTMAP_BLOCKS` blocks of
/// at most one `pool_edge` layer each, so a pathological scale region still
/// fails fast, before its faces cut into more pieces than blocks can name.
pub(super) fn report_minimum_working_set(
    geometry: &GeometryResult,
    charts: &[Chart],
    pool_edge: u32,
    budget: u64,
    uncompressed_irradiance: bool,
) -> Result<Option<FloorOverrun>, LightmapBakeError> {
    let texels = minimum_texels(geometry, charts, pool_edge);
    let layer_texels = u64::from(pool_edge) * u64::from(pool_edge);
    let blocks = texels.div_ceil(layer_texels.max(1));
    if blocks > u64::from(MAX_LIGHTMAP_BLOCKS) {
        return Err(LightmapBakeError::BlockCountOverflow {
            count: usize::try_from(blocks).unwrap_or(usize::MAX),
            max: MAX_LIGHTMAP_BLOCKS,
        });
    }
    let minimum = texels.saturating_mul(if uncompressed_irradiance { 8 } else { 1 });
    if minimum <= budget {
        log::debug!(
            "[Compiler] lightmap pre-cut working-set lower bound {minimum} bytes, budget {budget} bytes"
        );
        return Ok(None);
    }
    log::warn!(
        "[Compiler] lightmap pre-cut working-set lower bound {minimum} bytes passes the budget {budget} bytes (--working-set-max-size); atlas preparation goes on, and the lightmap stage reports its own overrun"
    );
    Ok(Some(FloorOverrun { minimum, budget }))
}
