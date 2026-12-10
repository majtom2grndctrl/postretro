// Bounds of the faces a probe binds and of runtime cells: id-17 world faces, id-52 fluid faces, and the box-to-box distance the world-face fit reads.
// See: context/lib/resource_management.md §5.3

use glam::Vec3;
use postretro_level_format::cells::CellRecord;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;

use crate::geometry::GeometryResult;

/// An axis-aligned box in engine space, metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FaceBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl FaceBounds {
    /// The box holding every point, or `None` for none.
    pub(crate) fn of_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        Some(points.fold(
            Self {
                min: first,
                max: first,
            },
            |bounds, p| Self {
                min: bounds.min.min(p),
                max: bounds.max.max(p),
            },
        ))
    }

    /// A runtime cell's stored bounds.
    pub(crate) fn of_cell(cell: &CellRecord) -> Self {
        Self {
            min: Vec3::from(cell.bounds_min),
            max: Vec3::from(cell.bounds_max),
        }
    }

    /// Whether the boxes touch, faces and edges included: the test the
    /// runtime fluid collector culls volumes against visible cells with.
    pub(crate) fn touches(&self, other: &Self) -> bool {
        self.min.cmple(other.max).all() && self.max.cmpge(other.min).all()
    }

    /// The Euclidean gap between the boxes, 0 when they touch.
    pub(crate) fn distance_to(&self, other: &Self) -> f32 {
        let gap = (other.min - self.max)
            .max(self.min - other.max)
            .max(Vec3::ZERO);
        gap.length()
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(min: [f32; 3], max: [f32; 3]) -> FaceBounds {
        FaceBounds {
            min: Vec3::from(min),
            max: Vec3::from(max),
        }
    }

    #[test]
    fn box_distance_is_the_gap_between_boxes_and_zero_when_touching() {
        let cell = bounds([0.0, 0.0, 0.0], [4.0, 3.0, 4.0]);
        // Shares the cell's +X face.
        let flush = bounds([4.0, 0.0, 0.0], [6.0, 0.0, 2.0]);
        assert_eq!(cell.distance_to(&flush), 0.0);
        assert!(cell.touches(&flush));
        // 6 m along X past the cell, 8 m along Z: a 10 m diagonal gap.
        let diagonal = bounds([10.0, 1.0, 12.0], [11.0, 1.0, 13.0]);
        assert!((cell.distance_to(&diagonal) - 10.0).abs() < 1e-5);
        assert!((diagonal.distance_to(&cell) - 10.0).abs() < 1e-5);
        assert!(!cell.touches(&diagonal));
    }
}
