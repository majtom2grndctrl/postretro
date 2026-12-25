// Which pocket a face piece belongs to: the open space in front of it,
// read from the full tree below its occluder-tier leaf. The walk only
// classifies; it never cuts the piece.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use glam::DVec3;

use super::PocketScope;
use super::convex::polygon_area;
use super::planes::{PlaneMatch, SPLIT_EPSILON, classify_plane_vs_node, route_see_through_side};
use crate::geometry_utils::split_polygon;
use crate::partition::types::{BspChild, BspTree};

/// Where a piece is listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Listing {
    /// In this full-tree leaf: the lowest leaf of the interior pocket in
    /// front of the piece, the leaf that names the pocket.
    Pocket(usize),
    /// The space in front of it is exterior: the piece emits no face.
    Exterior,
    /// Only solid lies in front of it, within tolerance: no face.
    Buried,
}

/// What a fragment of the walk reached, ordered so ties break toward an
/// interior pocket, then the lower pocket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Front {
    Pocket(usize),
    Exterior,
}

/// List `piece`, on `plane` (normal, distance) inside the tier leaf
/// whose sub-tree is `subtree`. The open space in front of a convex visible
/// piece is one pocket or the exterior; where tolerance lets it front more
/// than one, the one fronting the most area wins, ties to the interior and
/// then to the lower pocket, so the listing is a function of geometry alone.
/// `see_through` says whether the piece's brush is.
pub(super) fn list_piece(
    tree: &BspTree,
    subtree: &BspChild,
    piece: &[DVec3],
    plane: (DVec3, f64),
    see_through: bool,
    scope: &PocketScope<'_>,
) -> Listing {
    if let BspChild::Leaf(leaf) = subtree {
        return match front_of_leaf(tree, *leaf, scope) {
            Some(Front::Pocket(pocket)) => Listing::Pocket(pocket),
            Some(Front::Exterior) => Listing::Exterior,
            None => Listing::Buried,
        };
    }
    let mut areas: Vec<(Front, f64)> = Vec::new();
    walk(
        tree,
        subtree,
        piece.to_vec(),
        plane,
        see_through,
        scope,
        &mut areas,
    );
    let best = areas
        .into_iter()
        .max_by(|(a_front, a_area), (b_front, b_area)| {
            a_area.total_cmp(b_area).then_with(|| b_front.cmp(a_front))
        });
    match best {
        Some((Front::Pocket(pocket), _)) => Listing::Pocket(pocket),
        Some((Front::Exterior, _)) => Listing::Exterior,
        None => Listing::Buried,
    }
}

fn front_of_leaf(tree: &BspTree, leaf: usize, scope: &PocketScope<'_>) -> Option<Front> {
    if tree.leaves[leaf].is_solid {
        None
    } else if scope.exterior.contains(&leaf) {
        Some(Front::Exterior)
    } else {
        Some(Front::Pocket(scope.pockets.pocket_of(leaf)))
    }
}

fn walk(
    tree: &BspTree,
    child: &BspChild,
    polygon: Vec<DVec3>,
    plane: (DVec3, f64),
    see_through: bool,
    scope: &PocketScope<'_>,
    areas: &mut Vec<(Front, f64)>,
) {
    if polygon.len() < 3 {
        return;
    }
    let idx = match child {
        BspChild::Leaf(leaf) => {
            if let Some(front) = front_of_leaf(tree, *leaf, scope) {
                let area = polygon_area(&polygon, plane.0);
                match areas.iter_mut().find(|(seen, _)| *seen == front) {
                    Some((_, total)) => *total += area,
                    None => areas.push((front, area)),
                }
            }
            return;
        }
        BspChild::Node(idx) => *idx,
    };
    let node = &tree.nodes[idx];
    let (node_normal, node_distance) = (node.plane_normal, node.plane_distance);
    let matched = if see_through {
        route_see_through_side(plane, &polygon, node_normal, node_distance)
    } else {
        classify_plane_vs_node(plane.0, plane.1, node_normal, node_distance)
    };
    match matched {
        PlaneMatch::Same => walk(tree, &node.front, polygon, plane, see_through, scope, areas),
        PlaneMatch::Opposite => walk(tree, &node.back, polygon, plane, see_through, scope, areas),
        PlaneMatch::Different => {
            let (front, back) = split_polygon(&polygon, node_normal, node_distance, SPLIT_EPSILON);
            if let Some(front) = front {
                walk(tree, &node.front, front, plane, see_through, scope, areas);
            }
            if let Some(back) = back {
                walk(tree, &node.back, back, plane, see_through, scope, areas);
            }
        }
    }
}
