// One level's uploaded mover geometry: each mover's draws by the class of the
// texture its faces wear, its bounds and triangles, and the lookups over them.
// See: context/lib/rendering_pipeline.md §7.2, §7.3

use std::collections::HashMap;

use postretro_level_format::surface_class::{SurfaceClass, TextureSurface};
use postretro_render_data::cone_frustum::Aabb;

use super::panes::{self, MoverPane};
use super::surface_runs::ClassedFaces;
use crate::render::gpu_create::GpuCreate;
use crate::render::level_resource_set::LevelLightGroups;
use crate::render::{
    GpuBuffer, GpuDevice, GpuMaterial, bytemuck_cast_slice_u32, cast_world_vertices_to_bytes,
};

/// A run of one material's indices in the level's shared index buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MaterialRange {
    pub(super) material_index: usize,
    pub(super) index_start: u32,
    pub(super) index_count: u32,
}

impl MaterialRange {
    pub(super) fn material<'a>(&self, materials: &'a [GpuMaterial]) -> &'a GpuMaterial {
        GpuMaterial::or_placeholder(materials, self.material_index)
    }

    pub(super) fn indices(&self) -> std::ops::Range<u32> {
        self.index_start..self.index_start + self.index_count
    }

    /// Draw it for the instance at `instance_index`, its material at group 1.
    pub(super) fn record_range(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        materials: &[GpuMaterial],
        instance_index: u32,
    ) {
        pass.set_bind_group(1, &self.material(materials).bind_group, &[]);
        pass.draw_indexed(self.indices(), 0, instance_index..instance_index + 1);
    }
}

/// One uploaded mover's draws, by the class of the texture each face wears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UploadedMoverDraw {
    pub(super) mover_id: u32,
    pub(super) opaque_ranges: Vec<MaterialRange>,
    pub(super) cutout_ranges: Vec<MaterialRange>,
    /// Its glass, for a pass that draws a mover whole (its ghost). The scene
    /// draws glass a face at a time, from the level's `panes`.
    pub(super) glass_ranges: Vec<MaterialRange>,
    /// Its opaque faces for a depth pass: one span over the whole mover when
    /// no face is see-through.
    pub(super) opaque_runs: Vec<MoverIndexRange>,
    /// Its opaque and cutout faces: all it writes depth for.
    pub(super) solid_runs: Vec<MoverIndexRange>,
    /// What it draws into a light's shadow: `opaque_runs` unless a brush is
    /// see-through.
    pub(super) shadow_runs: Vec<MoverIndexRange>,
    /// Spike: the holed faces it casts, by material.
    pub(super) holed_shadow_ranges: Vec<MaterialRange>,
}

/// A span of the shared index buffer that a pass binding no material draws in
/// one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MoverIndexRange {
    pub(crate) index_start: u32,
    pub(crate) index_count: u32,
}

/// One material's span of a mover ([`KinematicLevelState::material_spans`]).
pub(in crate::render) struct MoverMaterialSpan {
    /// The world material the span binds.
    pub(in crate::render) material_index: usize,
    pub(in crate::render) indices: std::ops::Range<u32>,
    /// Whether its texture has holes to cut.
    pub(in crate::render) cutout: bool,
}

/// One level's mover geometry, its lookups, and the group-2 light bind
/// groups over that level's light buffers. Lives in the level's resource set.
pub(crate) struct KinematicLevelState {
    pub(super) vertex_buffer: GpuBuffer,
    pub(super) index_buffer: GpuBuffer,
    pub(super) index_count: u32,
    pub(super) movers: Vec<UploadedMoverDraw>,
    /// Whether any mover has a cutout face.
    pub(super) has_cutouts: bool,
    pub(super) mover_lookup: HashMap<u32, usize>,
    /// Every mover's glass faces, one sorted unit each, by mover then face.
    pub(super) panes: Vec<MoverPane>,
    /// Each uploaded mover's local geometry bounds, parallel to `movers`: a
    /// ghost of it sorts among the frame's ghosts by these bounds under its
    /// model transform.
    pub(super) mover_bounds: Vec<Aabb>,
    /// Every uploaded mover's triangles in its local space, three positions
    /// each (36 bytes a triangle), one mover's after another; each mover's
    /// span is parallel to `movers`. CPU-only: the ghost sort asks which of a
    /// carrying mover's surfaces lie between the eye and its rider. Replaced
    /// at its exact size on every geometry install.
    mover_triangles: Vec<[glam::Vec3; 3]>,
    mover_triangle_spans: Vec<std::ops::Range<usize>>,
    /// Group 2 over this level's light buffers, main view and mirror.
    pub(super) light_groups: LevelLightGroups,
}

impl KinematicLevelState {
    /// Upload one level's mover geometry beside the light groups built over
    /// its light buffers. `surfaces` is the level's texture table.
    pub(crate) fn install(
        device: &GpuDevice,
        geometry: Option<&postretro_level_loader::KinematicGeometry>,
        material_count: usize,
        surfaces: &[TextureSurface],
        light_groups: LevelLightGroups,
    ) -> Self {
        let level_movers = geometry.map_or(&[][..], |geometry| geometry.movers.as_slice());
        let mut movers = Vec::new();
        let mut mover_lookup = HashMap::new();
        let mut panes = Vec::new();
        let mut mover_bounds = Vec::new();
        let mut mover_triangles = Vec::new();
        mover_triangles.reserve_exact(
            level_movers
                .iter()
                .filter(|mover| !mover.vertices.is_empty())
                .map(|mover| mover.indices.len() / 3)
                .sum(),
        );
        let mut mover_triangle_spans = Vec::new();

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for mover in level_movers {
            if mover.vertices.is_empty() || mover.indices.is_empty() {
                continue;
            }

            let vertex_base = vertices.len() as u32;
            let index_base = indices.len() as u32;
            vertices.extend(mover.vertices.iter().map(pack_vertex));
            indices.extend(mover.indices.iter().map(|index| vertex_base + *index));

            let faces = ClassedFaces::new(
                &mover.indices,
                &mover.face_meta,
                surfaces,
                material_count,
                index_base,
            );
            let draw_index = movers.len();
            mover_lookup.insert(mover.mover_id, draw_index);
            panes::collect(
                &mut panes,
                draw_index,
                &mover.vertices,
                &mover.indices,
                &faces,
                index_base,
            );
            movers.push(UploadedMoverDraw {
                mover_id: mover.mover_id,
                opaque_ranges: faces.material_ranges(SurfaceClass::Opaque),
                cutout_ranges: faces.material_ranges(SurfaceClass::Cutout),
                glass_ranges: faces.material_ranges(SurfaceClass::Translucent),
                opaque_runs: faces.opaque_runs(),
                solid_runs: faces.solid_runs(),
                shadow_runs: faces.shadow_runs(),
                holed_shadow_ranges: faces.holed_shadow_ranges(),
            });
            let (min, max) = mover.vertices.iter().fold(
                (glam::Vec3::INFINITY, glam::Vec3::NEG_INFINITY),
                |(min, max), vertex| {
                    let position = glam::Vec3::from_array(vertex.position);
                    (min.min(position), max.max(position))
                },
            );
            mover_bounds.push(Aabb { min, max });
            let first = mover_triangles.len();
            for corners in mover.indices.as_chunks::<3>().0 {
                if let Some(triangle) = triangle_positions(&mover.vertices, corners) {
                    mover_triangles.push(triangle);
                }
            }
            mover_triangle_spans.push(first..mover_triangles.len());
        }

        // The buffers come last, from the packed arrays: a level that
        // uploaded no mover binds the one-element placeholders instead.
        let (vertex_buffer, index_buffer, index_count) =
            if vertices.is_empty() || indices.is_empty() {
                let (vertex_buffer, index_buffer) = empty_geometry_buffers(device);
                (vertex_buffer, index_buffer, 0)
            } else {
                let vertex_bytes = cast_world_vertices_to_bytes(&vertices);
                let index_bytes = bytemuck_cast_slice_u32(&indices);
                let vertex_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Kinematic Brush Vertex Buffer"),
                    contents: &vertex_bytes,
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let index_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Kinematic Brush Index Buffer"),
                    contents: &index_bytes,
                    usage: wgpu::BufferUsages::INDEX,
                });
                (vertex_buffer, index_buffer, indices.len() as u32)
            };
        Self {
            vertex_buffer,
            index_buffer,
            index_count,
            has_cutouts: movers.iter().any(|mover| !mover.cutout_ranges.is_empty()),
            movers,
            mover_lookup,
            panes,
            mover_bounds,
            mover_triangles,
            mover_triangle_spans,
            light_groups,
        }
    }

    /// Replace this level's mover geometry, every texture opaque, keeping its
    /// light groups: a test seam for fixtures that add movers to an installed
    /// level.
    #[cfg(test)]
    pub(crate) fn replace_geometry(
        &mut self,
        device: &GpuDevice,
        geometry: &postretro_level_loader::KinematicGeometry,
        material_count: usize,
    ) {
        self.replace_geometry_wearing(device, geometry, material_count, &[]);
    }

    /// [`Self::replace_geometry`] with the level's texture table `surfaces`.
    /// The caller prepares the pipelines its classes need, as a level build
    /// does ([`super::SeeThroughMoverPipelines::prepare`]).
    #[cfg(test)]
    pub(crate) fn replace_geometry_wearing(
        &mut self,
        device: &GpuDevice,
        geometry: &postretro_level_loader::KinematicGeometry,
        material_count: usize,
        surfaces: &[TextureSurface],
    ) {
        let light_groups = LevelLightGroups {
            light: self.light_groups.light.clone(),
            mirror: self.light_groups.mirror.clone(),
        };
        *self = Self::install(
            device,
            Some(geometry),
            material_count,
            surfaces,
            light_groups,
        );
    }

    /// Shared position-bearing vertex buffer. The rigid depth path consumes
    /// only location 0 while retaining this buffer's world-vertex stride.
    pub(crate) fn shared_vertex_buffer(&self) -> &GpuBuffer {
        &self.vertex_buffer
    }

    /// Shared geometry index buffer used by both mover beauty and depth draws.
    pub(crate) fn shared_index_buffer(&self) -> &GpuBuffer {
        &self.index_buffer
    }

    /// One uploaded mover's geometry bounds, in the space its model matrix
    /// maps from. `None` for a mover id this level did not upload.
    pub(in crate::render) fn mover_bounds(&self, mover_id: u32) -> Option<Aabb> {
        Some(self.mover_bounds[*self.mover_lookup.get(&mover_id)?])
    }

    /// One uploaded mover's triangles, in the space its model matrix maps
    /// from; empty for a mover id this level did not upload.
    pub(in crate::render) fn mover_triangles(&self, mover_id: u32) -> &[[glam::Vec3; 3]] {
        let span = self
            .mover_lookup
            .get(&mover_id)
            .and_then(|&draw_index| self.mover_triangle_spans.get(draw_index));
        match span {
            Some(span) => self.mover_triangles.get(span.clone()).unwrap_or(&[]),
            None => &[],
        }
    }

    /// Resolve a game-side mover id through this level's uploaded mover list
    /// to the draw index that keys active instances and shadow runs.
    pub(crate) fn mover_draw_index_for_mover_id(&self, mover_id: u32) -> Option<usize> {
        self.mover_lookup.get(&mover_id).copied()
    }

    /// One uploaded mover's per-material index spans in the shared index
    /// buffer, every class of texture: what a draw path that binds world
    /// materials itself (the ghost pass) records per instance. Cutouts come
    /// last, since they alone may take a pipeline of their own. `None` for a
    /// mover id this level did not upload.
    pub(in crate::render) fn material_spans(
        &self,
        mover_id: u32,
    ) -> Option<impl Iterator<Item = MoverMaterialSpan> + '_> {
        fn spans(
            ranges: &[MaterialRange],
            cutout: bool,
        ) -> impl Iterator<Item = MoverMaterialSpan> + '_ {
            ranges.iter().map(move |range| MoverMaterialSpan {
                material_index: range.material_index,
                indices: range.indices(),
                cutout,
            })
        }
        let mover = &self.movers[*self.mover_lookup.get(&mover_id)?];
        Some(
            spans(&mover.opaque_ranges, false)
                .chain(spans(&mover.glass_ranges, false))
                .chain(spans(&mover.cutout_ranges, true)),
        )
    }
}

/// The one-vertex, one-index placeholder buffers a level without movers
/// binds, so the mover vertex and index slots are never empty.
fn empty_geometry_buffers(device: &GpuDevice) -> (GpuBuffer, GpuBuffer) {
    let vertex_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Kinematic Brush Vertex Buffer"),
        contents: &[0u8; postretro_render_data::geometry::WorldVertex::STRIDE],
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Kinematic Brush Index Buffer"),
        contents: &[0u8; 4],
        usage: wgpu::BufferUsages::INDEX,
    });
    (vertex_buffer, index_buffer)
}

pub(super) fn pack_vertex(
    vertex: &postretro_level_format::geometry::Vertex,
) -> postretro_render_data::geometry::WorldVertex {
    postretro_render_data::geometry::WorldVertex {
        position: vertex.position,
        base_uv: vertex.uv,
        normal_oct: vertex.normal_oct,
        tangent_packed: vertex.tangent_packed,
        lightmap_uv: vertex.lightmap_uv,
        lightmap_block: vertex.lightmap_block,
        // Movers never sample the animated lightmap atlas.
        animated_block: 0,
    }
}

/// One triangle's local positions; `None` when an index falls past the
/// mover's vertices.
pub(super) fn triangle_positions(
    vertices: &[postretro_level_format::geometry::Vertex],
    corners: &[u32],
) -> Option<[glam::Vec3; 3]> {
    let position = |slot: usize| {
        let vertex = vertices.get(*corners.get(slot)? as usize)?;
        Some(glam::Vec3::from_array(vertex.position))
    };
    Some([position(0)?, position(1)?, position(2)?])
}

pub(super) fn material_index(texture_index: u32, material_count: usize) -> usize {
    if texture_index == postretro_level_format::geometry::NO_TEXTURE {
        return 0;
    }
    let index = texture_index as usize;
    if index < material_count { index } else { 0 }
}
