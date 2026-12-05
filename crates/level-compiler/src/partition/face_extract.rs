// Brush-side face extraction: two-pass BSP walk that builds per-side visible
// hulls then distributes them into empty leaves as emitted faces.
//
// Plane-equality routing avoids epsilon failures when a polygon sits exactly
// on a splitting plane. The splitter pool is built from the same brush-side
// planes the walker compares against, so equivalence is exact rather than
// approximate.
//
// Mirrors id Tech 4 ClipSideByTree_r / PutWindingIntoAreas_r (Doom 3 GPL dmap).
// See: context/lib/build_pipeline.md §PRL Compilation

mod convex;
mod leaf_emit;
mod planes;
mod side_record;
mod visible_hull;

use super::types::*;
use crate::map_data::{BrushVolume, Face};
use leaf_emit::put_hull_into_areas;
use side_record::{SideRecord, collect_side_records};
use visible_hull::clip_side_by_tree;

/// Emitted when coplanar dedup drops a brush side with a mismatched texture.
/// Surfaces overlapping brushes that would otherwise produce non-deterministic z-fighting.
#[derive(Debug, Clone)]
pub struct CoplanarConflict {
    pub winner_brush: usize,
    pub loser_brush: usize,
    pub winner_texture: String,
    pub loser_texture: String,
}

/// Output of `extract_faces`. Callers log conflicts; tests inspect the vec directly.
#[derive(Debug, Default)]
pub struct FaceExtractionResult {
    pub faces: Vec<Face>,
    pub coplanar_conflicts: Vec<CoplanarConflict>,
}

/// Extract the final world face list from a completed BSP tree.
///
/// Pass 1: walk each brush side through the tree, accumulating a visible hull
/// from every fragment that survives into an empty leaf.
/// Pass 2: walk each visible hull back through the tree, emitting one `Face`
/// per empty-leaf fragment and recording its index on that leaf.
///
/// `leaves[i].face_indices` are populated in place; the returned vec owns the faces.
pub fn extract_faces(tree: &mut BspTree, brushes: &[BrushVolume]) -> FaceExtractionResult {
    if tree.leaves.is_empty() {
        return FaceExtractionResult::default();
    }

    // Clear prior face assignments so this pass is authoritative.
    for leaf in tree.leaves.iter_mut() {
        leaf.face_indices.clear();
    }

    // Pass 1: build each brush side's visible hull. Sides go in content
    // order, so which of two coplanar sides arrives first and keeps their
    // overlap, and the order faces are emitted in, follow the brush set's
    // geometry and never its brush or side order.
    let mut side_records = collect_side_records(brushes);
    side_records.sort_by(SideRecord::content_order);
    for record in side_records.iter_mut() {
        let polygon = record.source_polygon();
        clip_side_by_tree(
            tree,
            tree_root(tree),
            &polygon,
            record.plane_normal,
            record.plane_distance,
            &mut record.visible_hull,
        );
    }

    // Pass 2: distribute surviving hulls into empty leaves. Coplanar dedup runs
    // at leaf emission — non-overlapping coplanar sides land in different leaves
    // and never collide, so the rule is correctly scoped.
    let mut faces: Vec<Face> = Vec::new();
    let mut coplanar_conflicts: Vec<CoplanarConflict> = Vec::new();
    for record in &side_records {
        if record.visible_hull.is_empty() {
            continue;
        }
        put_hull_into_areas(
            tree,
            tree_root(tree),
            &record.visible_hull,
            record,
            &mut faces,
            &mut coplanar_conflicts,
        );
    }

    let faces = compact_unlinked_faces(tree, faces);

    for conflict in &coplanar_conflicts {
        log::warn!(
            "Coplanar brush sides with mismatched textures: \
             brush {} (tex '{}') wins over brush {} (tex '{}'). \
             Check brush placement — overlapping coplanar surfaces should \
             carry the same material.",
            conflict.winner_brush,
            conflict.winner_texture,
            conflict.loser_brush,
            conflict.loser_texture,
        );
    }

    FaceExtractionResult {
        faces,
        coplanar_conflicts,
    }
}

/// Drop faces that coplanar dedup unlinked from their leaf, remapping every
/// leaf's indices. The returned vec is then exactly the emitted surface: the
/// watertightness check and any other whole-vec consumer would otherwise count a
/// superseded face that is never drawn as a duplicate surface.
fn compact_unlinked_faces(tree: &mut BspTree, faces: Vec<Face>) -> Vec<Face> {
    const UNLINKED: usize = usize::MAX;
    let mut remap = vec![UNLINKED; faces.len()];
    for leaf in &tree.leaves {
        for &fi in &leaf.face_indices {
            remap[fi] = 0;
        }
    }
    let mut compacted = Vec::with_capacity(faces.len());
    for (old, face) in faces.into_iter().enumerate() {
        if remap[old] != UNLINKED {
            remap[old] = compacted.len();
            compacted.push(face);
        }
    }
    for leaf in tree.leaves.iter_mut() {
        for fi in leaf.face_indices.iter_mut() {
            *fi = remap[*fi];
        }
    }
    compacted
}

/// Returns the root child handle. A no-node tree routes straight to leaf 0.
fn tree_root(tree: &BspTree) -> BspChild {
    if tree.nodes.is_empty() {
        BspChild::Leaf(0)
    } else {
        BspChild::Node(0)
    }
}

#[cfg(test)]
mod tests;
