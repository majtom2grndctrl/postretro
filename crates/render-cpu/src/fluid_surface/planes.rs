// A fluid volume's surface split by plane: each plane one flat unit of the
// sorted stage, with the index ranges that draw it.
// See: context/lib/rendering_pipeline.md §7.3a

use glam::Vec3;

use super::FluidMaterialRange;
use crate::sorted_stage::UnitOutline;

/// Two faces this near one plane, metres, lie in it.
const PLANE_DISTANCE: f32 = 1.0e-3;
/// And this near one direction, by the cosine between their normals.
const PLANE_COSINE: f32 = 0.999_999;

/// One volume's surface in one plane.
#[derive(Debug, Clone, PartialEq)]
pub struct FluidSurfacePlane {
    /// The volume's draw slot.
    pub slot: u32,
    pub outline: UnitOutline,
    /// What draws it, in index order, each inside one of the volume's
    /// material ranges. The planes' ranges tile the volume's exactly.
    pub ranges: Vec<FluidMaterialRange>,
}

/// One volume's planes while its faces pack.
#[derive(Default)]
pub(super) struct PlaneGroups {
    groups: Vec<PlaneGroup>,
}

struct PlaneGroup {
    normal: Vec3,
    point: Vec3,
    faces: Vec<Vec<Vec3>>,
    ranges: Vec<FluidMaterialRange>,
}

impl PlaneGroups {
    /// Add a face with outward unit `normal`, drawn by `range`. Faces come in
    /// index order.
    pub(super) fn add(&mut self, normal: Vec3, corners: Vec<Vec3>, range: FluidMaterialRange) {
        let Some(&first) = corners.first() else {
            return;
        };
        // Two faces back to back in one plane never hide each other, so the
        // way they face does not split them.
        let home = self.groups.iter_mut().find(|group| {
            group.normal.dot(normal).abs() >= PLANE_COSINE
                && corners
                    .iter()
                    .all(|&p| group.normal.dot(p - group.point).abs() <= PLANE_DISTANCE)
        });
        let Some(group) = home else {
            self.groups.push(PlaneGroup {
                normal,
                point: first,
                faces: vec![corners],
                ranges: vec![range],
            });
            return;
        };
        group.faces.push(corners);
        match group.ranges.last_mut() {
            Some(last)
                if last.material_index == range.material_index
                    && last.index_start + last.index_count == range.index_start =>
            {
                last.index_count += range.index_count;
            }
            _ => group.ranges.push(range),
        }
    }

    pub(super) fn finish(self, slot: u32) -> impl Iterator<Item = FluidSurfacePlane> {
        self.groups.into_iter().filter_map(move |group| {
            let faces = group.faces.iter().map(Vec::as_slice);
            Some(FluidSurfacePlane {
                slot,
                outline: UnitOutline::from_polygons(group.normal, faces)?,
                ranges: group.ranges,
            })
        })
    }
}

#[cfg(test)]
#[path = "planes_tests.rs"]
mod tests;
