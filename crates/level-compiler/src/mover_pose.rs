// Mover brush posing, for the mover light gate and the navmesh bake.
// See: context/lib/build_pipeline.md §Navigation bake; §Compiler pipeline step 12 (Mover light gate)

use glam::DVec3;

use crate::map_data::BrushVolume;
use crate::partition::Aabb;

/// One authored brush moved to a pose. Inside is where every
/// `normal · p − distance` is at most zero, as for [`BrushVolume`].
#[derive(Debug, Clone)]
pub(crate) struct PosedBrush {
    pub(crate) planes: Vec<(DVec3, f64)>,
    pub(crate) bounds: Aabb,
}

impl PosedBrush {
    pub(crate) fn translated(brush: &BrushVolume, offset: DVec3) -> Self {
        Self {
            planes: brush
                .planes
                .iter()
                .map(|plane| (plane.normal, plane.distance + plane.normal.dot(offset)))
                .collect(),
            bounds: Aabb {
                min: brush.aabb.min + offset,
                max: brush.aabb.max + offset,
            },
        }
    }
}
