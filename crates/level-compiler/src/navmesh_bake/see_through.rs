// What the navmesh bake takes from see-through brushes: their hulls, and their
// part of the stage key. An opaque brush buries the floor's geometry; a
// see-through one buries none.
// See: context/lib/build_pipeline.md §Navigation bake

use super::hull_solid::{Faces, Hull};
use super::stage::{fold_hull, fold_len};
use crate::map_data::BrushVolume;

/// Bump when what see-through brushes do to the bake changes. Only maps that have
/// one fold it, so every other map keeps its entry.
const SEE_THROUGH_VERSION: u32 = 3;

/// The brushes of `brushes` that `see_through` flags, in map order.
pub fn see_through_hulls<'a>(
    brushes: &'a [BrushVolume],
    see_through: &[bool],
) -> Vec<&'a BrushVolume> {
    brushes
        .iter()
        .zip(see_through)
        .filter_map(|(brush, &see_through)| see_through.then_some(brush))
        .collect()
}

pub(super) fn solid_hulls<'a>(brushes: &'a [&BrushVolume]) -> impl Iterator<Item = Hull> + 'a {
    brushes.iter().map(|brush| {
        let planes = brush.planes.iter();
        Hull::new(
            Faces::Drawn,
            brush.aabb.clone(),
            planes.map(|plane| (plane.normal, plane.distance)),
        )
    })
}

/// The see-through brushes' hulls, in map order. A map with none folds nothing,
/// so its key is the one it had before the bake read them. Their textures and
/// `materials.toml` rules stay out: only being in this list changes the bake.
pub(super) fn fold_key(buf: &mut Vec<u8>, see_through: &[&BrushVolume]) {
    if see_through.is_empty() {
        return;
    }
    buf.extend_from_slice(b"see-through");
    buf.extend_from_slice(&SEE_THROUGH_VERSION.to_le_bytes());
    fold_len(buf, see_through.len());
    for brush in see_through {
        fold_hull(buf, brush);
    }
}
