// Bounds of the world faces id 54 binds, for the runtime's reflection-distance demand test: the same per-face boxes the compiler's fit reads.
// See: context/lib/resource_management.md §5.3 · rendering_pipeline.md §4 (Lightmap cell-block residency)

use glam::Vec3;
use postretro_level_format::reflection_probes::{ProbeBounds, ReflectionProbeWorldBinding};
use postretro_render_data::geometry::{BvhLeaf, WorldVertex};

use crate::prl_face_ranges::face_index_ranges;

/// Per world binding, in binding order, the box of every vertex its face's
/// triangles index. The compiler's fit boxes the same id-17 vertices of the
/// same face range, so the runtime's reflection-distance test reads exactly
/// the boxes the fit read. Faces are recovered from the BVH leaves as the
/// world probe stream recovers them; a binding past `face_count` or a face
/// whose range names a vertex past `vertices` fails by name.
pub fn reflection_world_face_bounds(
    vertices: &[WorldVertex],
    indices: &[u32],
    leaves: &[BvhLeaf],
    face_count: usize,
    bindings: &[ReflectionProbeWorldBinding],
) -> Result<Vec<ProbeBounds>, String> {
    if bindings.is_empty() {
        return Ok(Vec::new());
    }
    let ranges = face_index_ranges(leaves, face_count, indices.len())?;
    bindings
        .iter()
        .map(|binding| {
            let face = binding.face as usize;
            let range = ranges
                .get(face)
                .ok_or_else(|| format!("face {face} is outside the {} faces", ranges.len()))?;
            let positions = indices[range.clone()]
                .iter()
                .map(|&index| {
                    vertices
                        .get(index as usize)
                        .map(|vertex| Vec3::from(vertex.position))
                        .ok_or_else(|| {
                            format!(
                                "face {face} names vertex {index} past the {}-vertex Geometry",
                                vertices.len()
                            )
                        })
                })
                .collect::<Result<Vec<_>, String>>()?;
            ProbeBounds::of_points(positions).ok_or_else(|| format!("face {face} has no triangle"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(index_offset: u32, index_count: u32) -> BvhLeaf {
        BvhLeaf {
            aabb_min: [0.0; 3],
            material_bucket_id: 0,
            aabb_max: [1.0; 3],
            index_offset,
            index_count,
            cell_id: 0,
            chunk_range_start: 0,
            chunk_range_count: 0,
        }
    }

    fn vertex(position: [f32; 3]) -> WorldVertex {
        WorldVertex {
            position,
            base_uv: [0.0; 2],
            normal_oct: [0; 2],
            tangent_packed: [0; 2],
            lightmap_uv: [0; 2],
            lightmap_block: 0,
            animated_block: 0,
        }
    }

    fn bind(face: u32, probe: u32) -> ReflectionProbeWorldBinding {
        ReflectionProbeWorldBinding { face, probe }
    }

    // Face 0 is a triangle at x 0..1, face 1 a triangle at x 10..12; the
    // leaves arrive in bucket order, not face order.
    #[test]
    fn each_binding_boxes_its_own_faces_vertices_in_binding_order() {
        let vertices = [
            vertex([0.0, 0.0, 0.0]),
            vertex([1.0, 0.0, 0.0]),
            vertex([0.0, 2.0, 0.0]),
            vertex([10.0, 0.0, 5.0]),
            vertex([12.0, 0.0, 5.0]),
            vertex([10.0, 1.0, 6.0]),
        ];
        let indices = [0, 1, 2, 3, 4, 5];
        let leaves = [leaf(3, 3), leaf(0, 3)];
        let bounds = reflection_world_face_bounds(
            &vertices,
            &indices,
            &leaves,
            2,
            &[bind(1, 0), bind(0, 4)],
        )
        .unwrap();
        assert_eq!(
            bounds,
            [
                ProbeBounds {
                    min: Vec3::new(10.0, 0.0, 5.0),
                    max: Vec3::new(12.0, 1.0, 6.0),
                },
                ProbeBounds {
                    min: Vec3::ZERO,
                    max: Vec3::new(1.0, 2.0, 0.0),
                },
            ]
        );
    }

    #[test]
    fn a_binding_past_the_faces_fails_by_name() {
        let vertices = [vertex([0.0; 3]); 3];
        let error =
            reflection_world_face_bounds(&vertices, &[0, 1, 2], &[leaf(0, 3)], 1, &[bind(1, 0)])
                .unwrap_err();
        assert!(error.contains("face 1"), "{error}");
        assert!(
            reflection_world_face_bounds(&vertices, &[0, 1, 2], &[leaf(0, 3)], 1, &[])
                .unwrap()
                .is_empty()
        );
    }
}
