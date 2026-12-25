// A level's panes: its translucent world faces, one sorted unit each, and
// their draws.
// See: context/lib/rendering_pipeline.md §7.3a

use glam::Vec3;
use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};
use postretro_render_cpu::sorted_stage::UnitOutline;
use postretro_render_data::geometry::{BvhLeaf, WorldVertex};
use postretro_visibility::VisibleCells;

use crate::render::LIGHTMAP_BLOCK_TABLE_GROUP;
use crate::render::level_resource_set::LevelResourceSet;

/// One flat face, as it was compiled.
struct Pane {
    outline: UnitOutline,
    bucket: u32,
    cell: u32,
    indices: std::ops::Range<u32>,
}

/// Every pane of one level, built with its geometry.
#[derive(Default)]
pub(in crate::render) struct LevelPanes {
    panes: Vec<Pane>,
}

impl LevelPanes {
    /// The panes of the buckets whose texture in `surfaces` is translucent.
    /// A leaf is one flat face. Where its triangles turn over, each run facing
    /// one way is its own pane: only one of the two is ever drawn.
    pub(in crate::render) fn collect(
        surfaces: &[TextureSurface],
        leaves: &[BvhLeaf],
        vertices: &[WorldVertex],
        indices: &[u32],
    ) -> Self {
        let translucent = |leaf: &&BvhLeaf| {
            surfaces
                .get(leaf.material_bucket_id as usize)
                .is_some_and(|surface| surface.class() == SurfaceClass::Translucent)
        };
        let mut panes = Vec::new();
        for leaf in leaves.iter().filter(translucent) {
            let start = leaf.index_offset as usize;
            let triangles: Vec<[Vec3; 3]> = indices[start..start + leaf.index_count as usize]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|corners| corners.map(|i| Vec3::from(vertices[i as usize].position)))
                .collect();
            panes.extend(
                flat_runs(&triangles, leaf.index_offset).map(|(outline, indices)| Pane {
                    outline,
                    bucket: leaf.material_bucket_id,
                    cell: leaf.cell_id,
                    indices,
                }),
            );
        }
        Self { panes }
    }

    /// The panes of `visible` cells `eye` sees the front of, by index. The
    /// camera cull's own answer never leaves the GPU.
    pub(super) fn facing(
        &self,
        visible: &VisibleCells,
        eye: Vec3,
    ) -> impl Iterator<Item = (u32, &UnitOutline)> {
        self.panes
            .iter()
            .enumerate()
            .filter(move |(_, pane)| {
                pane.outline.faces(eye)
                    && match visible {
                        VisibleCells::Culled(cells) => cells.binary_search(&pane.cell).is_ok(),
                        VisibleCells::DrawAll => true,
                    }
            })
            .map(|(index, pane)| (index as u32, &pane.outline))
    }

    /// Draw the panes `ids` names, each `first` too high, in order. The
    /// caller binds groups 0, 2 and 3; this binds the rest of the forward
    /// pass's. Neighbours that abut in the index buffer and wear one material
    /// draw as one, which keeps their order.
    pub(in crate::render) fn record(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        level: &LevelResourceSet,
        ids: &[u32],
        first: u32,
    ) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(4, &level.lightmap_resources.bind_group, &[]);
        pass.set_bind_group(5, &level.extent.spot_shadow, &[]);
        pass.set_bind_group(
            LIGHTMAP_BLOCK_TABLE_GROUP,
            &level.lightmap_resources.block_table_bind_group,
            &[],
        );
        pass.set_vertex_buffer(0, level.vertex_buffer.slice(..));
        pass.set_vertex_buffer(1, level.spec_owner_buffer.slice(..));
        pass.set_vertex_buffer(2, level.emissive_volumes.vertex.slice(..));
        pass.set_index_buffer(level.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

        let pane = |id: u32| &self.panes[(id - first) as usize];
        let mut bound = None;
        for run in ids.chunk_by(|&a, &b| {
            pane(a).bucket == pane(b).bucket && pane(a).indices.end == pane(b).indices.start
        }) {
            let (head, tail) = (pane(run[0]), pane(run[run.len() - 1]));
            if bound != Some(head.bucket) {
                pass.set_bind_group(1, level.material_bind_group(head.bucket), &[]);
                bound = Some(head.bucket);
            }
            pass.draw_indexed(head.indices.start..tail.indices.end, 0, 0..1);
        }
    }

    pub(super) fn len(&self) -> usize {
        self.panes.len()
    }

    #[cfg(test)]
    pub(super) fn indices(&self, index: usize) -> std::ops::Range<u32> {
        self.panes[index].indices.clone()
    }
}

/// A face's `triangles`, whose indices start at `first`, as the units it sorts
/// as: a run facing one way each, with its indices. A run with no area covers
/// no pixel and gives none.
pub(in crate::render) fn flat_runs(
    triangles: &[[Vec3; 3]],
    mut first: u32,
) -> impl Iterator<Item = (UnitOutline, std::ops::Range<u32>)> {
    triangles
        .chunk_by(|a, b| winding(a).dot(winding(b)) >= 0.0)
        .filter_map(move |run| {
            let indices = first..first + 3 * run.len() as u32;
            first = indices.end;
            Some((UnitOutline::from_triangles(run)?, indices))
        })
}

/// The triangle's normal by its winding, unscaled.
fn winding([a, b, c]: &[Vec3; 3]) -> Vec3 {
    (*b - *a).cross(*c - *a)
}
