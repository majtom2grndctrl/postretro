// Pass 2 of face extraction: walk each visible hull back through the tree and
// emit faces into empty leaves, with coplanar dedup at the leaf.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::DVec3;

use super::CoplanarConflict;
use super::convex::{convex_contains, convex_overlaps, convex_subtract};
use super::planes::{PlaneMatch, SPLIT_EPSILON, classify_plane_vs_node, planes_match_oriented};
use super::side_record::SideRecord;
use crate::geometry_utils::split_polygon;
use crate::map_data::Face;
use crate::partition::types::{BspChild, BspTree};

/// Pass 2: emit one `Face` per empty-leaf fragment. Routing mirrors Pass 1.
pub(super) fn put_hull_into_areas(
    tree: &mut BspTree,
    child: BspChild,
    polygon: &[DVec3],
    record: &SideRecord,
    faces: &mut Vec<Face>,
    conflicts: &mut Vec<CoplanarConflict>,
) {
    if polygon.len() < 3 {
        return;
    }

    match child {
        BspChild::Leaf(idx) => {
            if tree.leaves[idx].is_solid {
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
        BspChild::Node(idx) => {
            // Snapshot before recursing so the immutable borrow on `tree.nodes`
            // is released before `put_hull_into_areas` takes `&mut tree`.
            let node_normal;
            let node_distance;
            let node_front;
            let node_back;
            {
                let node = &tree.nodes[idx];
                node_normal = node.plane_normal;
                node_distance = node.plane_distance;
                node_front = node.front.clone();
                node_back = node.back.clone();
            }

            match classify_plane_vs_node(
                record.plane_normal,
                record.plane_distance,
                node_normal,
                node_distance,
            ) {
                PlaneMatch::Same => {
                    put_hull_into_areas(tree, node_front, polygon, record, faces, conflicts);
                }
                PlaneMatch::Opposite => {
                    put_hull_into_areas(tree, node_back, polygon, record, faces, conflicts);
                }
                PlaneMatch::Different => {
                    let (front, back) =
                        split_polygon(polygon, node_normal, node_distance, SPLIT_EPSILON);
                    if let Some(front_poly) = front {
                        put_hull_into_areas(
                            tree,
                            node_front,
                            &front_poly,
                            record,
                            faces,
                            conflicts,
                        );
                    }
                    if let Some(back_poly) = back {
                        put_hull_into_areas(tree, node_back, &back_poly, record, faces, conflicts);
                    }
                }
            }
        }
    }
}
