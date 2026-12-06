// The ordered per-light fold back into a byte-identical pre-BC6H atlas plane.
// See: context/lib/build_pipeline.md §Build Cache

use std::sync::Arc;

use glam::Vec3;

use super::LightmapLayer;
use super::layer_charts::LayerChartIndex;
use super::{SharedAtlas, atlas_layer_count};
use crate::chart_raster::chart_texel_world_position;
use crate::lightmap_bake::{CompositedAtlas, light_contribution_and_direction};
use crate::map_data::MapLight;

pub(crate) fn reconstruct_light_texel(
    light: &MapLight,
    world_p: Vec3,
    surface_normal: Vec3,
    visibility: f32,
) -> (Vec3, Vec3) {
    let (contribution, to_light) = light_contribution_and_direction(light, world_p, surface_normal);
    if visibility <= 0.0 {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    let irradiance = contribution * visibility;
    let luminance = (contribution.x + contribution.y + contribution.z) * visibility;
    (irradiance, to_light * luminance)
}

/// One global atlas layer's in-progress, ordered light fold.
///
/// The fused walk retains only this one atlas plane plus the partitions its
/// light window holds (`lightmap_stage::window`). `weighted_dir` deliberately stays
/// separate from the finished direction buffer so normalization still occurs
/// once, after the complete global-light-order fold. The layer's chart index
/// is shared with the shadowmask fill, so the layer is walked once.
pub struct IncrementalLayerAccumulator {
    atlas: CompositedAtlas,
    weighted_dir: Vec<Vec3>,
    charts: Arc<LayerChartIndex>,
}

impl IncrementalLayerAccumulator {
    /// [`Self::with_charts`] over its own walk of `target_layer`: for callers
    /// with no shared [`super::LayerCharts`].
    pub fn for_atlas_layer(atlas: &SharedAtlas<'_>, target_layer: u32) -> Self {
        Self::with_charts(atlas, Arc::new(LayerChartIndex::walk(atlas, target_layer)))
    }

    /// Initialize the output coverage and each covered texel's fallback
    /// normal (its chart's normal, held in the direction buffer until
    /// `finish`) from the layer's light-independent chart index.
    pub(crate) fn with_charts(atlas: &SharedAtlas<'_>, charts: Arc<LayerChartIndex>) -> Self {
        let texel_count = atlas.atlas_width as usize * atlas.atlas_height as usize;
        let mut plane = CompositedAtlas::zeroed(atlas.atlas_width, atlas.atlas_height, 1);
        for (idx, face) in charts.texels().enumerate() {
            if let Some(face) = face {
                plane.coverage[idx] = true;
                plane.direction[idx] = atlas.charts[face].normal;
            }
        }
        let mut accumulator = Self {
            atlas: plane,
            weighted_dir: vec![Vec3::ZERO; texel_count],
            charts,
        };
        let layer = accumulator.charts.layer();
        for face_idx in 0..atlas.placements.len() {
            if atlas.placements[face_idx].layer == layer {
                accumulator.mark_transposed(atlas, face_idx);
            }
        }
        accumulator
    }

    /// Mark a transposed chart's placed padded rect, as the cold bake's
    /// scatter does, so dilation and the direction reduction read it in the
    /// chart's own order. A degenerate chart scatters nothing and marks
    /// nothing on either path.
    fn mark_transposed(&mut self, atlas: &SharedAtlas<'_>, face_idx: usize) {
        let placement = &atlas.placements[face_idx];
        let chart = &atlas.charts[face_idx];
        if !placement.transposed || chart.uv_extent[0] <= 0.0 || chart.uv_extent[1] <= 0.0 {
            return;
        }
        let (width, height) = placement.placed_extent(chart.width_texels, chart.height_texels);
        for y in placement.y..placement.y + height {
            let row = (y * self.atlas.atlas_width) as usize;
            self.atlas.transposed[row + placement.x as usize..row + (placement.x + width) as usize]
                .fill(true);
        }
    }

    /// Fold one already-validated `(light, target_layer)` partition. Callers
    /// supply partitions in the original global light order; float addition is
    /// intentionally neither reordered nor reduced.
    pub fn fold_partition(
        &mut self,
        light: &MapLight,
        partition: &LightmapLayer,
        atlas: &SharedAtlas<'_>,
    ) {
        debug_assert_eq!(partition.atlas_width, self.atlas.atlas_width);
        debug_assert_eq!(partition.atlas_height, self.atlas.atlas_height);
        debug_assert_eq!(partition.target_layer, self.charts.layer());
        for texel in &partition.texels {
            let idx = texel.idx as usize;
            let face_idx = self
                .charts
                .face(texel.idx)
                .expect("a partition texel lies inside a chart");
            let chart = &atlas.charts[face_idx];
            let placement = &atlas.placements[face_idx];
            let (tx, ty) =
                placement.interior_of(texel.idx % atlas.atlas_width, texel.idx / atlas.atlas_width);
            let world_p = chart_texel_world_position(chart, tx, ty);
            let (irradiance, weighted_dir) =
                reconstruct_light_texel(light, world_p, chart.normal, texel.raw_visibility);
            self.atlas.irradiance[idx * 4] += irradiance.x;
            self.atlas.irradiance[idx * 4 + 1] += irradiance.y;
            self.atlas.irradiance[idx * 4 + 2] += irradiance.z;
            self.weighted_dir[idx] += weighted_dir;
        }
    }

    /// Finish the ordered fold. The returned plane is the folded,
    /// undilated layer the close cuts into block rects, with no copy.
    pub fn finish(mut self) -> CompositedAtlas {
        for (idx, covered) in self.atlas.coverage.iter().copied().enumerate() {
            if !covered {
                continue;
            }
            self.atlas.irradiance[idx * 4 + 3] = 1.0;
            let weighted_dir = self.weighted_dir[idx];
            // Otherwise the chart normal `with_charts` left here stays.
            if weighted_dir.length_squared() > 1.0e-8 {
                self.atlas.direction[idx] = weighted_dir.normalize();
            }
        }
        self.atlas
    }
}

/// Composite per-light layers into the pre-BC6H atlas, reproducing
/// `bake_face_chart`'s output bit-for-bit.
///
/// Reconstructs each sparse partition in caller-supplied global light order,
/// then performs a single normalization after the ordered fold. Atlas coverage
/// and fallback normals come from the light-independent chart walk.
///
/// The returned atlas is **not yet dilated**; the caller runs
/// [`CompositedAtlas::dilate`] to match the monolithic post-dilation seam.
pub fn composite_layers(
    light_layers: &[(&MapLight, &LightmapLayer)],
    shared: &SharedAtlas<'_>,
) -> CompositedAtlas {
    let layer_count = atlas_layer_count(shared);
    let mut atlas = CompositedAtlas::zeroed(shared.atlas_width, shared.atlas_height, layer_count);
    let plane = shared.atlas_width as usize * shared.atlas_height as usize;
    for target_layer in 0..layer_count {
        let mut accumulator = IncrementalLayerAccumulator::for_atlas_layer(shared, target_layer);
        for &(light, partition) in light_layers {
            if partition.target_layer == target_layer {
                accumulator.fold_partition(light, partition, shared);
            }
        }
        let layer = accumulator.finish();
        let offset = target_layer as usize * plane;
        atlas.irradiance[offset * 4..(offset + plane) * 4].copy_from_slice(&layer.irradiance);
        atlas.direction[offset..offset + plane].copy_from_slice(&layer.direction);
        atlas.coverage[offset..offset + plane].copy_from_slice(&layer.coverage);
        atlas.transposed[offset..offset + plane].copy_from_slice(&layer.transposed);
    }
    atlas
}

/// The established one-plane fallback for a prepared atlas with no direct
/// layer-bearing lights.
pub fn empty_composite(atlas_width: u32, atlas_height: u32) -> CompositedAtlas {
    CompositedAtlas::zeroed(atlas_width, atlas_height, 1)
}
