//! One entity's keys, side against side.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::BTreeSet;

use crate::map::document::Entity;
use crate::map::edit::ids::SORT_INDEX_KEY;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY};

/// Whether `key` says where an object is in TrenchBroom's tree, by ids that
/// mean nothing in another map. The merge writes those itself.
pub(super) fn is_tree(key: &str) -> bool {
    [ID_KEY, LINK_KEY, GROUP_KEY, LAYER_KEY, TRANSFORMATION_KEY].contains(&key)
}

/// The keys `a` and `b` hold otherwise, but for those of the tree.
pub(super) fn differing(a: &Entity, b: &Entity) -> BTreeSet<String> {
    let names = a.properties.iter().chain(&b.properties);
    names
        .map(|(key, _)| key.as_str())
        .filter(|key| !is_tree(key) && a.property(key) != b.property(key))
        .map(str::to_string)
        .collect()
}

/// What three versions of an entity's keys come to.
#[derive(Debug, Default)]
pub(super) struct Merged {
    /// Those to take from `theirs`.
    pub(super) theirs: BTreeSet<String>,
    /// Those the two changed unlike.
    pub(super) apart: BTreeSet<String>,
}

pub(super) fn merged(base: Option<&Entity>, ours: &Entity, theirs: &Entity) -> Merged {
    let mut merged = Merged::default();
    for key in differing(ours, theirs) {
        let held = base.and_then(|base| base.property(&key));
        let (ours, theirs) = (ours.property(&key), theirs.property(&key));
        if ours == held {
            merged.theirs.insert(key);
        } else if theirs != held && !(base.is_none() && key == SORT_INDEX_KEY) {
            merged.apart.insert(key);
        }
    }
    merged
}
