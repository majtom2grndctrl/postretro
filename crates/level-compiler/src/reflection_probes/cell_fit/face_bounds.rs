// Bounds of the faces a probe binds: id-17 world faces and id-52 fluid faces. The box and its distance test live in level-format, shared with the runtime's demand.
// See: context/lib/resource_management.md §5.3

use glam::Vec3;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;

use crate::geometry::GeometryResult;

/// A face's or a cell's box. Level-format owns it and the box-to-box
/// distance, so the fit and the runtime's demand read one test.
pub(crate) use postretro_level_format::reflection_probes::ProbeBounds as FaceBounds;

/// The bounds of static world face `face` (id-17 numbering): every vertex
/// its triangles index.
pub(crate) fn world_face_bounds(
    geometry: &GeometryResult,
    face: u32,
) -> anyhow::Result<FaceBounds> {
    let range = geometry
        .face_index_ranges
        .get(face as usize)
        .ok_or_else(|| anyhow::anyhow!("world face {face} is past the geometry's faces"))?;
    let start = range.index_offset as usize;
    let section = &geometry.geometry;
    let indices = section
        .indices
        .get(start..start + range.index_count as usize)
        .ok_or_else(|| anyhow::anyhow!("world face {face}'s indices are past the index buffer"))?;
    let positions = indices
        .iter()
        .map(|&i| {
            section
                .vertices
                .get(i as usize)
                .map(|v| Vec3::from(v.position))
                .ok_or_else(|| {
                    anyhow::anyhow!("world face {face} indexes vertex {i}, past the buffer")
                })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    FaceBounds::of_points(positions)
        .ok_or_else(|| anyhow::anyhow!("world face {face} has no triangle"))
}

/// The bounds of fluid face `face` of volume `volume` (id-52 numbering).
pub(crate) fn fluid_face_bounds(
    volumes: &EnvironmentVolumesSection,
    (volume, face): (u32, u32),
) -> anyhow::Result<FaceBounds> {
    let polygon = volumes
        .volumes
        .get(volume as usize)
        .and_then(|v| v.surface_faces.get(face as usize))
        .ok_or_else(|| anyhow::anyhow!("fluid face ({volume}, {face}) is past id 52"))?;
    FaceBounds::of_points(polygon.vertices.iter().map(|v| Vec3::from(v.position)))
        .ok_or_else(|| anyhow::anyhow!("fluid face ({volume}, {face}) has no vertex"))
}
