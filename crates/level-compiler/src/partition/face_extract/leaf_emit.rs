// Face extraction's emission: list a face piece in one leaf, with coplanar
// dedup against the faces that leaf already lists.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::DVec3;

use super::CoplanarConflict;
use super::convex::{convex_contains, convex_overlaps, convex_subtract};
use super::planes::planes_match_oriented;
use super::side_record::SideRecord;
use crate::map_data::Face;
use crate::partition::types::BspTree;

/// Emit `polygon`, a piece of `record`'s side, as faces listed in leaf
/// `idx`: every face of one pocket is listed in the same leaf, so coplanar
/// dedup runs over the pocket.
pub(super) fn emit_into_leaf(
    tree: &mut BspTree,
    idx: usize,
    polygon: &[DVec3],
    record: &SideRecord,
    faces: &mut Vec<Face>,
    conflicts: &mut Vec<CoplanarConflict>,
) {
    if polygon.len() < 3 {
        return;
    }
    // Coplanar dedup uses containment, not brush index order.
    //
    // Two coplanar sides can reach the same leaf with different clipped
    // shapes. A naive "lower index wins, overwrite" tiebreak trades a
    // large polygon for a small one and punches holes in the world.
    //
    // Containment rule:
    //   • Incoming inside existing → drop incoming (existing covers it).
    //   • Existing inside incoming → unlink existing, emit incoming.
    //   • Partial overlap → the existing face keeps the overlap; emit
    //     incoming minus existing. Overlapping brushes are ordinary
    //     authoring (corner overlaps), and both faces drawn on one plane
    //     z-fight. Convex minus convex is a chain of edge-plane splits,
    //     so no general polygon union is needed.
    //   • Disjoint or edge-sharing → emit both.
    //
    // Unlinked entries stay in `faces` as orphans until
    // `compact_unlinked_faces` drops them after the walk, so indices
    // already on other leaves stay valid mid-walk.
    let coplanar_existing: Vec<usize> = tree.leaves[idx]
        .face_indices
        .iter()
        .copied()
        .filter(|&fi| {
            planes_match_oriented(
                faces[fi].normal,
                faces[fi].distance,
                record.plane_normal,
                record.plane_distance,
            )
        })
        .collect();

    for &existing_idx in &coplanar_existing {
        if convex_contains(&faces[existing_idx].vertices, polygon, record.plane_normal) {
            if faces[existing_idx].texture != record.texture {
                conflicts.push(CoplanarConflict {
                    winner_brush: faces[existing_idx].brush_index,
                    loser_brush: record.brush_index,
                    winner_texture: faces[existing_idx].texture.clone(),
                    loser_texture: record.texture.clone(),
                });
            }
            return;
        }
    }

    let mut newly_orphaned: Vec<usize> = Vec::new();
    for &existing_idx in &coplanar_existing {
        if convex_contains(polygon, &faces[existing_idx].vertices, record.plane_normal) {
            if faces[existing_idx].texture != record.texture {
                conflicts.push(CoplanarConflict {
                    winner_brush: record.brush_index,
                    loser_brush: faces[existing_idx].brush_index,
                    winner_texture: record.texture.clone(),
                    loser_texture: faces[existing_idx].texture.clone(),
                });
            }
            newly_orphaned.push(existing_idx);
        }
    }
    if !newly_orphaned.is_empty() {
        tree.leaves[idx]
            .face_indices
            .retain(|fi| !newly_orphaned.contains(fi));
    }

    let mut pieces = vec![polygon.to_vec()];
    for &existing_idx in &coplanar_existing {
        if newly_orphaned.contains(&existing_idx)
            || !convex_overlaps(&faces[existing_idx].vertices, polygon, record.plane_normal)
        {
            continue;
        }
        if faces[existing_idx].texture != record.texture {
            conflicts.push(CoplanarConflict {
                winner_brush: faces[existing_idx].brush_index,
                loser_brush: record.brush_index,
                winner_texture: faces[existing_idx].texture.clone(),
                loser_texture: record.texture.clone(),
            });
        }
        pieces = pieces
            .iter()
            .flat_map(|piece| {
                convex_subtract(piece, &faces[existing_idx].vertices, record.plane_normal)
            })
            .collect();
    }

    for piece in pieces {
        let face_idx = faces.len();
        faces.push(Face {
            vertices: piece,
            normal: record.plane_normal,
            distance: record.plane_distance,
            texture: record.texture.clone(),
            tex_projection: record.tex_projection.clone(),
            brush_index: record.brush_index,
            source_side: record.source_side,
        });
        tree.leaves[idx].face_indices.push(face_idx);
    }
}
