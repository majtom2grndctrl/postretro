// Movers' panes: their translucent faces, one sorted unit each, posed with
// their mover every frame, and their draws in the sorted stage.
// See: context/lib/rendering_pipeline.md §7.3a

use std::ops::Range;

use glam::Mat4;
use postretro_level_format::geometry::Vertex;
use postretro_render_cpu::frame_uniforms::SpecularStyle;
use postretro_render_cpu::sorted_stage::UnitOutline;

use super::KinematicBrushPass;
use super::level_state::{KinematicLevelState, MaterialRange, triangle_positions};
use super::surface_runs::ClassedFaces;
use crate::render::GpuMaterial;
use crate::render::sorted_stage::flat_runs;

/// One flat glass face of a mover, in the mover's own space.
pub(super) struct MoverPane {
    mover_draw_index: usize,
    outline: UnitOutline,
    draw: MaterialRange,
}

/// Append the panes among one mover's `faces` to `panes`, in face order.
/// `indices` are its own, which sit at `index_base` in the shared buffer. A
/// face that names a vertex it does not have gives none.
pub(super) fn collect(
    panes: &mut Vec<MoverPane>,
    mover_draw_index: usize,
    vertices: &[Vertex],
    indices: &[u32],
    faces: &ClassedFaces,
    index_base: u32,
) {
    for (Range { start, end }, material_index) in faces.glass() {
        let own = (start - index_base) as usize..(end - index_base) as usize;
        let triangles: Option<Vec<_>> = indices[own]
            .as_chunks::<3>()
            .0
            .iter()
            .map(|corners| triangle_positions(vertices, corners))
            .collect();
        let Some(triangles) = triangles else {
            continue;
        };
        panes.extend(
            flat_runs(&triangles, start).map(|(outline, indices)| MoverPane {
                mover_draw_index,
                outline,
                draw: MaterialRange {
                    material_index,
                    index_start: indices.start,
                    index_count: indices.len() as u32,
                },
            }),
        );
    }
}

impl KinematicBrushPass {
    /// Every pane of a mover drawn this frame, by its index in the level, in
    /// index order, with the pose its mover draws at. A mover only the planar
    /// mirror sees is among them.
    pub(in crate::render) fn posed_panes<'a>(
        &'a self,
        level: &'a KinematicLevelState,
    ) -> impl Iterator<Item = (u32, &'a UnitOutline, Mat4)> + 'a {
        let mut next = 0;
        level
            .panes
            .chunk_by(|a, b| a.mover_draw_index == b.mover_draw_index)
            .flat_map(move |door| {
                let first = next;
                next += door.len() as u32;
                let model = self
                    .beauty_draws
                    .iter()
                    .find(|active| active.mover_draw_index == door[0].mover_draw_index)
                    .and_then(|active| self.instance_model(active.instance_index));
                model.into_iter().flat_map(move |model| {
                    (first..)
                        .zip(door)
                        .map(move |(index, pane)| (index, &pane.outline, model))
                })
            })
    }

    /// Draw the panes `ids` names, each `first` too high, in order, through
    /// `style`'s glass pipeline. The caller binds group 0 (the main camera);
    /// this binds the rest of the mover pass's, `sh_mesh` at group 4, so a
    /// forward or fluid run after it binds groups 2 and 3 again. Neighbours
    /// that abut in the index buffer and wear one material draw as one, which
    /// keeps their order.
    #[allow(clippy::too_many_arguments)] // One run's inputs; the pass binds nothing else for it.
    pub(in crate::render) fn record_panes(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        level: &KinematicLevelState,
        materials: &[GpuMaterial],
        sh_mesh: &wgpu::BindGroup,
        style: SpecularStyle,
        ids: &[u32],
        first: u32,
    ) {
        let Some(pipeline) = self.see_through.glass(style) else {
            debug_assert!(false, "a level build prepares its movers' glass");
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(2, level.light_groups.select(false), &[]);
        pass.set_bind_group(3, &self.instance_bind_group, &[]);
        pass.set_bind_group(4, sh_mesh, &[]);
        pass.set_vertex_buffer(0, level.vertex_buffer.slice(..));
        pass.set_index_buffer(level.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

        let pane = |id: u32| &level.panes[(id - first) as usize];
        for run in ids.chunk_by(|&a, &b| {
            let (a, b) = (pane(a), pane(b));
            a.mover_draw_index == b.mover_draw_index
                && a.draw.material_index == b.draw.material_index
                && a.draw.indices().end == b.draw.index_start
        }) {
            let (head, tail) = (pane(run[0]), pane(run[run.len() - 1]));
            let Some(active) = self.active_draw_for_mover_draw_index(head.mover_draw_index) else {
                continue;
            };
            MaterialRange {
                index_count: tail.draw.indices().end - head.draw.index_start,
                ..head.draw
            }
            .record_range(pass, materials, active.instance_index);
        }
    }
}

#[cfg(test)]
impl KinematicLevelState {
    /// How many panes this level's movers hold.
    pub(in crate::render) fn pane_count(&self) -> usize {
        self.panes.len()
    }
}
