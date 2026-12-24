// A union of convex leaves with one tree over their bounds: exact point containment.
// See: context/lib/entity_model.md §7

use glam::Vec3;

use crate::bvh::{AabbTree, TreeEntry};
use crate::leaf::ConvexLeaf;

/// A union of convex leaves, built once at level install. The tree narrows a
/// query to the leaves whose bounds hold the point; their planes decide.
/// Queries allocate nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvexLeafSet {
    leaves: Vec<ConvexLeaf>,
    tree: AabbTree<usize>,
}

impl ConvexLeafSet {
    pub fn build(leaves: Vec<ConvexLeaf>) -> Self {
        let entries = leaves
            .iter()
            .enumerate()
            .map(|(index, leaf)| {
                let (min, max) = leaf.padded_bounds();
                TreeEntry {
                    min,
                    max,
                    payload: index,
                }
            })
            .collect();
        Self {
            leaves,
            tree: AabbTree::build(entries),
        }
    }

    pub fn leaves(&self) -> &[ConvexLeaf] {
        &self.leaves
    }

    /// Whether any leaf contains `point`; a face counts as inside. A non-finite
    /// point misses.
    pub fn contains(&self, point: Vec3) -> bool {
        if !point.is_finite() {
            return false;
        }
        let mut inside = false;
        self.tree.visit_point(point, |&leaf| {
            if !inside {
                inside = self.leaves[leaf].contains_point(point);
            }
        });
        inside
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::axis_box;

    #[test]
    fn a_leaf_set_contains_the_union_of_its_leaves() {
        let set = ConvexLeafSet::build(vec![
            axis_box(Vec3::ZERO, Vec3::ONE),
            axis_box(Vec3::new(4.0, 0.0, 0.0), Vec3::new(5.0, 1.0, 1.0)),
        ]);
        assert!(set.contains(Vec3::splat(0.5)));
        assert!(set.contains(Vec3::new(4.5, 0.5, 0.5)));
        assert!(!set.contains(Vec3::new(2.5, 0.5, 0.5)), "between the two");
        assert!(!set.contains(Vec3::splat(f32::NAN)));
        assert!(!ConvexLeafSet::build(Vec::new()).contains(Vec3::ZERO));
    }
}
