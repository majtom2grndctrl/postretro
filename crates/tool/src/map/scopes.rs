//! The map's groups as the compiler's name lookup walks them, so that the
//! tool finds what a name reaches as a build does. They are the compiler's,
//! not the view's: TrenchBroom drops a group with no name, and the compiler
//! drops one whose id a group or layer shares.
//!
//! See: context/lib/build_pipeline.md §Map groups

use std::collections::{HashMap, HashSet};

use postretro_level_compiler::name_scope::{Group, GroupId, GroupTree, authored_group_name};

use super::document::{Document, Entity};
use super::view::containers::{GROUP_CLASS, GROUP_KEY, ID_KEY, LINK_KEY, TB_NAME_KEY, TYPE_KEY};

/// What `_tb_type` holds on a layer.
const LAYER_TYPE: &str = "_tb_layer";

/// The groups of one map. A layer is none.
pub(super) struct Scopes<'d> {
    pub(super) tree: GroupTree,
    by_id: HashMap<&'d str, GroupId>,
}

impl<'d> Scopes<'d> {
    pub(super) fn of(document: &'d Document) -> Self {
        let ids = marker_ids(document);
        let markers: Vec<(&str, &Entity)> = document
            .entities
            .iter()
            .filter(|entity| entity.classname() == GROUP_CLASS)
            .filter(|entity| {
                entity
                    .property(TYPE_KEY)
                    .is_none_or(|kind| kind.trim() != LAYER_TYPE)
            })
            .filter_map(|entity| Some((entity.property(ID_KEY)?.trim(), entity)))
            .filter(|(id, _)| ids.contains(id))
            .collect();
        let numbered = markers.iter().enumerate();
        let by_id: HashMap<&str, GroupId> =
            numbered.map(|(at, (id, _))| (*id, GroupId(at))).collect();
        let groups = markers.iter().map(|(id, marker)| Group {
            label: (*id).to_string(),
            name: marker.property(TB_NAME_KEY).and_then(authored_group_name),
            link_id: marker
                .property(LINK_KEY)
                .map(str::trim)
                .filter(|link| !link.is_empty())
                .map(str::to_string),
            parent: stated(&by_id, marker),
        });
        let tree = GroupTree::new(groups.collect());
        Self { tree, by_id }
    }

    /// The innermost group that holds `entity`.
    pub(super) fn around(&self, entity: &Entity) -> Option<GroupId> {
        stated(&self.by_id, entity)
    }

    /// The group whose own entity `marker` is.
    pub(super) fn group(&self, marker: &Entity) -> Option<GroupId> {
        self.by_id.get(marker.property(ID_KEY)?.trim()).copied()
    }

    /// Whether `group` holds `entity`, at any depth.
    pub(super) fn holds(&self, group: GroupId, entity: &Entity) -> bool {
        self.tree.holds(group, self.around(entity))
    }
}

fn stated(by_id: &HashMap<&str, GroupId>, entity: &Entity) -> Option<GroupId> {
    by_id.get(entity.property(GROUP_KEY)?.trim()).copied()
}

/// The ids that lead a member to a group in the compiler: those one marker
/// alone holds.
pub(super) fn marker_ids(document: &Document) -> HashSet<&str> {
    let mut once = HashSet::new();
    let mut again = HashSet::new();
    let ids = document
        .entities
        .iter()
        .filter(|entity| entity.classname() == GROUP_CLASS)
        .filter_map(|entity| entity.property(ID_KEY));
    for id in ids.map(str::trim).filter(|id| !id.is_empty()) {
        if !once.insert(id) {
            again.insert(id);
        }
    }
    &once - &again
}
