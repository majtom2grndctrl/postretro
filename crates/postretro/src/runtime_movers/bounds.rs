// Where a mover's geometry is: in its own frame, and posed.
// See: context/lib/entity_model.md §7

use glam::Vec3;
use postretro_entities::Transform;
use postretro_level_loader::{KinematicGeometry, LoadedKinematicMover};
use postretro_render_data::cone_frustum::Aabb;

use super::{SpawnStateMovers, transform_matrix};
use crate::collision::moving::MoverPoseSource;

pub(super) fn mover_local_bounds(mover: &LoadedKinematicMover) -> Option<Aabb> {
    if mover.indices.is_empty() {
        return None;
    }
    let first = mover.vertices.first()?;
    let mut min = Vec3::from(first.position);
    let mut max = min;
    for vertex in &mover.vertices[1..] {
        let pos = Vec3::from(vertex.position);
        min = min.min(pos);
        max = max.max(pos);
    }
    if !min.is_finite() || !max.is_finite() || min.x > max.x || min.y > max.y || min.z > max.z {
        return None;
    }
    Some(Aabb { min, max })
}

/// The world bounds of each of `geometry`'s movers that has any, where `movers`
/// spawns it.
pub(crate) fn bounds_at_spawn(
    geometry: &KinematicGeometry,
    movers: &SpawnStateMovers,
) -> Vec<Aabb> {
    let bounds = |mover: &LoadedKinematicMover| {
        let pose = movers.pose(mover.mover_id)?;
        Some(mover_local_bounds(mover)?.transformed(&transform_matrix(pose.transform)))
    };
    geometry.movers.iter().filter_map(bounds).collect()
}

/// A loaded mover's local bounds center, in its origin-relative frame: where
/// it visibly is once posed, for sounds and ghost membership alike. `None` for
/// a mover with no geometry.
pub(crate) fn mover_local_bounds_center(mover: &LoadedKinematicMover) -> Option<Vec3> {
    mover_local_bounds(mover).map(|bounds| (bounds.min + bounds.max) * 0.5)
}

/// A local bounds center carried to world space by a mover pose.
pub(crate) fn bounds_center_under(local_center: Vec3, pose: Transform) -> Vec3 {
    transform_matrix(pose).transform_point3(local_center)
}
