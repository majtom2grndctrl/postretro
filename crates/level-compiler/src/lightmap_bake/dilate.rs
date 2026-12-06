// Chart-local edge dilation of a composited lightmap atlas, per bake layer.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use glam::Vec3;

use super::CompositedAtlas;
use crate::chart_raster::CHART_PADDING_TEXELS;

impl CompositedAtlas {
    /// Run edge dilation in place — the same neighbourhood fill the monolithic
    /// bake applies after the per-chart pass. Composite and monolithic paths must
    /// both call this so the seam compares post-dilation buffers.
    ///
    /// Dilation runs per layer over each layer's own slice: a layer boundary is a
    /// hard edge in the array texture, so a neighbour fill that read across it
    /// would drag a different chart's irradiance into the gutter and corrupt
    /// bilinear samples near layer-adjacent charts.
    pub fn dilate(&mut self) {
        let plane = (self.atlas_width * self.atlas_height) as usize;
        for layer in 0..self.layer_count as usize {
            let texel_start = layer * plane;
            let texel_end = texel_start + plane;
            dilate_edges(
                &mut self.irradiance[texel_start * 4..texel_end * 4],
                &mut self.direction[texel_start..texel_end],
                &mut self.coverage[texel_start..texel_end],
                &self.transposed[texel_start..texel_end],
                self.atlas_width,
                self.atlas_height,
            );
        }
    }
}

/// Fill each uncovered texel touching coverage with the mean of its covered
/// 8-neighbours, `CHART_PADDING_TEXELS` passes. Ring `n` of a chart's padding
/// reads only ring `n - 1` of the same chart, so every sum stays inside one
/// chart; a `transposed` texel sums its neighbours `dx`-outer, which is its
/// chart's own `(dy, dx)` row-major order.
fn dilate_edges(
    irradiance: &mut [f32],
    direction: &mut [Vec3],
    coverage: &mut [bool],
    transposed: &[bool],
    atlas_w: u32,
    atlas_h: u32,
) {
    let w = atlas_w as i32;
    let h = atlas_h as i32;

    for _ in 0..CHART_PADDING_TEXELS {
        let prev_cov = coverage.to_vec();
        let prev_irr = irradiance.to_vec();
        let prev_dir = direction.to_vec();
        for y in 0..h {
            for x in 0..w {
                let idx = (y as u32 * atlas_w + x as u32) as usize;
                if prev_cov[idx] {
                    continue;
                }
                let mut sum_r = 0.0;
                let mut sum_g = 0.0;
                let mut sum_b = 0.0;
                let mut sum_dir = Vec3::ZERO;
                let mut count = 0u32;
                let turned = transposed[idx];
                for outer in -1..=1 {
                    for inner in -1..=1 {
                        if outer == 0 && inner == 0 {
                            continue;
                        }
                        let (dx, dy) = if turned {
                            (outer, inner)
                        } else {
                            (inner, outer)
                        };
                        let nx = x + dx;
                        let ny = y + dy;
                        if nx < 0 || ny < 0 || nx >= w || ny >= h {
                            continue;
                        }
                        let nidx = (ny as u32 * atlas_w + nx as u32) as usize;
                        if prev_cov[nidx] {
                            sum_r += prev_irr[nidx * 4];
                            sum_g += prev_irr[nidx * 4 + 1];
                            sum_b += prev_irr[nidx * 4 + 2];
                            sum_dir += prev_dir[nidx];
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    let inv = 1.0 / count as f32;
                    irradiance[idx * 4] = sum_r * inv;
                    irradiance[idx * 4 + 1] = sum_g * inv;
                    irradiance[idx * 4 + 2] = sum_b * inv;
                    irradiance[idx * 4 + 3] = 1.0;
                    direction[idx] = if sum_dir.length_squared() > 1.0e-8 {
                        sum_dir.normalize()
                    } else {
                        Vec3::Y
                    };
                    coverage[idx] = true;
                }
            }
        }
    }
}
