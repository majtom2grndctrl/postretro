// Brush-side records for face extraction, and the content order sides are
// walked and emitted in.
// See: context/lib/build_pipeline.md §PRL Compilation

use std::cmp::Ordering;

use glam::DVec3;

use crate::geometry::SourceSideDigest;
use crate::map_data::BrushVolume;

pub(super) struct SideRecord {
    pub(super) brush_index: usize,
    pub(super) source_side: SourceSideDigest,
    pub(super) plane_normal: DVec3,
    pub(super) plane_distance: f64,
    pub(super) texture: String,
    pub(super) tex_projection: crate::map_data::TextureProjection,
    source_vertices: Vec<DVec3>,
    /// Accumulated convex hull of every fragment that landed in an empty
    /// leaf during Pass 1.
    pub(super) visible_hull: Vec<DVec3>,
}

impl SideRecord {
    pub(super) fn source_polygon(&self) -> Vec<DVec3> {
        self.source_vertices.clone()
    }

    /// An exact order on sides by content: the source polygon's identity
    /// digest, then the texture name, then the projection. Sides equal in
    /// all three emit equal faces whichever arrives first; only the brush a
    /// face names follows file order between them.
    pub(super) fn content_order(&self, other: &Self) -> Ordering {
        self.source_side
            .0
            .cmp(&other.source_side.0)
            .then_with(|| self.texture.cmp(&other.texture))
            .then_with(|| {
                let (a, b) = (
                    projection_words(&self.tex_projection),
                    projection_words(&other.tex_projection),
                );
                a.iter()
                    .zip(&b)
                    .map(|(x, y)| x.total_cmp(y))
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            })
    }
}

/// A projection's fields in a fixed order, led by its kind.
fn projection_words(projection: &crate::map_data::TextureProjection) -> Vec<f64> {
    use crate::map_data::TextureProjection::{Standard, Valve};
    match *projection {
        Standard {
            u_offset,
            v_offset,
            angle,
            scale_u,
            scale_v,
        } => vec![0.0, u_offset, v_offset, angle, scale_u, scale_v],
        Valve {
            u_axis,
            u_offset,
            v_axis,
            v_offset,
            scale_u,
            scale_v,
        } => {
            let mut words = vec![1.0];
            words.extend(u_axis.to_array());
            words.extend([u_offset]);
            words.extend(v_axis.to_array());
            words.extend([v_offset, scale_u, scale_v]);
            words
        }
    }
}

pub(super) fn collect_side_records(brushes: &[BrushVolume]) -> Vec<SideRecord> {
    let mut records = Vec::new();
    for (brush_index, brush) in brushes.iter().enumerate() {
        for side in &brush.sides {
            if side.vertices.len() < 3 {
                continue;
            }
            records.push(SideRecord {
                brush_index,
                source_side: SourceSideDigest::of_polygon(&side.vertices),
                plane_normal: side.normal,
                plane_distance: side.distance,
                texture: side.texture.clone(),
                tex_projection: side.tex_projection.clone(),
                source_vertices: side.vertices.clone(),
                visible_hull: Vec::new(),
            });
        }
    }
    records
}
