// Brush-side face extraction: faces per (brush side, interior pocket). Each
// side clips through the occluder tier's nodes only; inside a tier leaf every
// brush that buries part of it subtracts its cross-section; each convex piece
// left is listed in one leaf of the pocket in front of it.
//
// Plane-equality routing avoids epsilon failures when a polygon sits exactly
// on a splitting plane. The splitter pool is built from the same brush-side
// planes the walker compares against, so equivalence is exact rather than
// approximate.
//
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

mod burying;
mod convex;
mod leaf_emit;
mod planes;
mod pocket_listing;
mod side_record;
mod tier_clip;

use std::collections::{BTreeSet, HashSet};

use super::InteriorPockets;
use super::types::*;
use crate::map_data::{BrushVolume, Face};
use burying::BuryingBrushes;
use leaf_emit::{DedupLosses, emit_into_leaf};
use pocket_listing::{Listing, list_piece};
use side_record::{SideRecord, collect_side_records};
use tier_clip::{TierFragment, TierNodes, clip_side_by_tier};

/// Emitted when coplanar dedup drops a brush side with a mismatched texture.
/// Surfaces overlapping brushes that would otherwise produce non-deterministic z-fighting.
#[derive(Debug, Clone)]
pub struct CoplanarConflict {
    pub winner_brush: usize,
    pub loser_brush: usize,
    pub winner_texture: String,
    pub loser_texture: String,
}

/// A brush and texture with surface that faces only the exterior: extraction
/// emits no face for it. Area-light exposure reads it to tell a light whose
/// `_e` faces all face the void from one with none.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExteriorSide {
    pub brush_index: usize,
    pub texture: String,
}

/// Output of `extract_faces`. Callers log conflicts; tests inspect the vec directly.
#[derive(Debug, Default)]
pub struct FaceExtractionResult {
    pub faces: Vec<Face>,
    pub coplanar_conflicts: Vec<CoplanarConflict>,
    /// Brush and texture pairs whose visible surface faces only exterior
    /// space, ascending, once each.
    pub exterior_sides: Vec<ExteriorSide>,
}

/// What a face is cut against and listed by: the occluder tier's nodes,
/// the interior pockets of its leaves, and the exterior flood.
pub struct PocketScope<'a> {
    /// Per full-tree node, whether it is an occluder-tier node. Sides clip
    /// through these alone; below them the tree only classifies.
    pub node_is_tier: &'a [bool],
    /// The pocket each interior full-tree leaf belongs to.
    pub pockets: &'a InteriorPockets,
    /// Exterior full-tree leaves: a piece facing them emits no face.
    pub exterior: &'a HashSet<usize>,
    /// Per brush, whether it is see-through: outside the tree, so it buries
    /// no opaque side, while its own sides project and are cut as any
    /// other's, and by a see-through brush wearing their texture all over.
    pub see_through: &'a [bool],
}

/// Extract faces from a one-tier tree: every node is a tier node, every
/// leaf its own pocket, and nothing is exterior, so each face is a side's
/// fragment in one open leaf. Unit fixtures and the one-tier partition read
/// this; the pipeline extracts per pocket ([`extract_pocket_faces`]).
pub fn extract_faces(tree: &mut BspTree, brushes: &[BrushVolume]) -> FaceExtractionResult {
    let node_is_tier = vec![true; tree.nodes.len()];
    let pockets = InteriorPockets::new((0..tree.leaves.len()).collect());
    let exterior = HashSet::new();
    extract_pocket_faces(
        tree,
        brushes,
        &PocketScope {
            node_is_tier: &node_is_tier,
            pockets: &pockets,
            exterior: &exterior,
            see_through: &vec![false; brushes.len()],
        },
    )
}

/// Extract the world face list per (brush side, interior pocket).
///
/// Sides go in content order. Each clips through the tier's nodes only;
/// inside a tier leaf with a sub-tree, every other solid brush covering part
/// of the fragment from the front subtracts its cross-section, in brush content
/// order, at the BSP's classification tolerance; each convex piece left is
/// listed in the leaf naming the pocket in front of it, where coplanar dedup
/// runs. A tier leaf that is a single full-tree leaf needs no subtraction
/// for an opaque brush's side: its solidity is the tree's answer. The tree
/// knows no see-through brush, so a see-through brush's side is subtracted
/// from there too. Pieces facing exterior space emit no
/// face. So a face changes only where a tier split, a brush burying it, or
/// a coplanar neighbour does; pocket membership moves only its listing.
/// See-through brushes' sides go after every opaque brush's, so the opaque
/// brushes' faces are the ones they emit with no see-through brush present.
///
/// `leaves[i].face_indices` are populated in place; the returned vec owns
/// the faces, every one listed in exactly one leaf.
pub fn extract_pocket_faces(
    tree: &mut BspTree,
    brushes: &[BrushVolume],
    scope: &PocketScope<'_>,
) -> FaceExtractionResult {
    if tree.leaves.is_empty() {
        return FaceExtractionResult::default();
    }
    for leaf in tree.leaves.iter_mut() {
        leaf.face_indices.clear();
    }

    // Sides go in content order, so which of two coplanar sides arrives
    // first and keeps their overlap, and the order faces are emitted in,
    // follow the brush set's geometry and never its brush or side order.
    let mut side_records = collect_side_records(brushes);
    side_records.sort_by(SideRecord::content_order);
    side_records.sort_by_key(|record| scope.see_through[record.brush_index]);
    let burying = BuryingBrushes::new(brushes, scope.see_through);

    let mut faces: Vec<Face> = Vec::new();
    let mut losses = DedupLosses::default();
    let mut exterior_sides: BTreeSet<ExteriorSide> = BTreeSet::new();
    let mut fragments: Vec<TierFragment> = Vec::new();
    for record in &side_records {
        let plane = (record.plane_normal, record.plane_distance);
        let see_through = scope.see_through[record.brush_index];
        fragments.clear();
        clip_side_by_tier(
            TierNodes {
                tree,
                node_is_tier: scope.node_is_tier,
            },
            &tree_root(tree),
            record.source_polygon(),
            plane,
            see_through,
            &mut fragments,
        );
        for TierFragment { subtree, polygon } in fragments.drain(..) {
            let pieces = match subtree {
                BspChild::Leaf(leaf) if tree.leaves[leaf].is_solid => continue,
                BspChild::Leaf(_) if !see_through => vec![polygon],
                _ => burying.subtract(record.brush_index, &record.texture, polygon, plane),
            };
            for piece in pieces {
                match list_piece(tree, &subtree, &piece, plane, see_through, scope) {
                    Listing::Pocket(leaf) => emit_into_leaf(
                        tree,
                        leaf,
                        &piece,
                        record,
                        scope.see_through,
                        &mut faces,
                        &mut losses,
                    ),
                    Listing::Exterior => {
                        exterior_sides.insert(ExteriorSide {
                            brush_index: record.brush_index,
                            texture: record.texture.clone(),
                        });
                    }
                    Listing::Buried => {}
                }
            }
        }
    }

    let faces = compact_unlinked_faces(tree, faces);

    for conflict in &losses.conflicts {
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
    for (face_texture, side_texture) in &losses.yielded {
        log::warn!(
            "A see-through brush's side wearing '{side_texture}' lies on the same plane as \
             an opaque brush's '{face_texture}' surface and overlaps it. The opaque surface \
             is drawn there and the see-through brush's is not. Move the see-through brush \
             so the two do not share a plane.",
        );
    }

    FaceExtractionResult {
        faces,
        coplanar_conflicts: losses.conflicts,
        exterior_sides: exterior_sides.into_iter().collect(),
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
mod see_through_tests;
#[cfg(test)]
mod tests;
