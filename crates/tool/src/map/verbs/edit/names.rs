//! What a recipe's names hold after each line: the objects the binding line
//! made, less those a later line took away, a brush a line cut giving way to
//! its pieces.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashSet;

use crate::map::document::{Document, NodeId};
use crate::map::select::bound::Bound;

/// `names` once a line left `after`, having made each of `pieces` from its
/// source.
pub(super) fn carried(names: &Bound, after: &Document, pieces: &[(NodeId, NodeId)]) -> Bound {
    if names.is_empty() {
        return Bound::new();
    }
    let entities = after.entities.iter();
    let standing: HashSet<NodeId> = entities
        .flat_map(|entity| {
            let brushes = entity.brushes.iter().map(|brush| brush.id);
            brushes.chain([entity.id])
        })
        .collect();
    let held_now = |&node: &NodeId| -> Vec<NodeId> {
        if standing.contains(&node) {
            return vec![node];
        }
        let of_node = pieces.iter().filter(|(_, source)| *source == node);
        of_node
            .map(|&(piece, _)| piece)
            .filter(|piece| standing.contains(piece))
            .collect()
    };
    names
        .iter()
        .map(|(name, held)| (name.clone(), held.iter().flat_map(held_now).collect()))
        .collect()
}
