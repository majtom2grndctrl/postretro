// The map groups of the installed level, and the one around each entity.
// See: context/lib/entity_model.md §Components · context/lib/scripting.md §12

use std::collections::HashMap;

use super::{EntityId, EntityRegistry};

/// One group an author made in the map editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapGroup {
    /// Empty when the author gave none.
    pub name: String,
    /// The group around this one, always at a lower index.
    pub parent: Option<u32>,
}

/// The level's groups, in map order with a parent before its children, and the
/// innermost one around each entity. Machine-local: a client reads its own copy
/// of the level, so nothing here replicates.
#[derive(Debug, Clone, Default)]
pub struct MapGroups {
    groups: Vec<MapGroup>,
    of_entity: HashMap<EntityId, u32>,
}

impl MapGroups {
    pub fn new(groups: Vec<MapGroup>) -> Self {
        debug_assert!(
            groups.iter().enumerate().all(|(index, group)| {
                group.parent.is_none_or(|parent| (parent as usize) < index)
            })
        );
        Self {
            groups,
            of_entity: HashMap::new(),
        }
    }

    /// Put an entity in its innermost group.
    pub fn assign(&mut self, entity: EntityId, group: u32) {
        debug_assert!((group as usize) < self.groups.len());
        self.of_entity.insert(entity, group);
    }

    pub fn groups(&self) -> &[MapGroup] {
        &self.groups
    }

    /// The innermost group that holds an entity; `None` for an ungrouped one.
    pub fn group_of(&self, entity: EntityId) -> Option<u32> {
        self.of_entity.get(&entity).copied()
    }

    /// Whether an entity stands in `group`, directly or in a group inside it.
    pub fn holds(&self, group: u32, entity: EntityId) -> bool {
        std::iter::successors(self.group_of(entity), |&inner| {
            self.groups.get(inner as usize)?.parent
        })
        .any(|around| around == group)
    }

    pub(super) fn forget(&mut self, entity: EntityId) {
        self.of_entity.remove(&entity);
    }
}

impl EntityRegistry {
    pub fn map_groups(&self) -> &MapGroups {
        &self.map_groups
    }

    /// Replace the level's groups. Level install calls it once, after every
    /// entity a level script can ask for has spawned and before the script
    /// runs. A level with no groups installs an empty set, and level unload
    /// clears it.
    pub fn set_map_groups(&mut self, groups: MapGroups) {
        self.map_groups = groups;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Transform;

    fn group(name: &str, parent: Option<u32>) -> MapGroup {
        MapGroup {
            name: name.to_owned(),
            parent,
        }
    }

    #[test]
    fn a_group_holds_what_stands_in_it_at_any_depth_and_nothing_else() {
        let mut registry = EntityRegistry::new();
        let [plate, launcher, loose] =
            std::array::from_fn(|_| registry.spawn(Transform::default()));
        let mut groups = MapGroups::new(vec![
            group("room", None),
            group("trap", Some(0)),
            group("trap", Some(0)),
        ]);
        groups.assign(plate, 0);
        groups.assign(launcher, 1);
        assert_eq!(groups.group_of(launcher), Some(1));
        for (held, entity, by) in [
            (true, plate, 0),
            (true, launcher, 0),
            (true, launcher, 1),
            (false, launcher, 2),
            (false, plate, 1),
            (false, loose, 0),
        ] {
            assert_eq!(groups.holds(by, entity), held, "{entity:?} in {by}");
        }
    }

    #[test]
    fn despawn_and_level_unload_leave_no_group_behind() {
        let mut registry = EntityRegistry::new();
        let first = registry.spawn(Transform::default());
        let second = registry.spawn(Transform::default());
        let mut groups = MapGroups::new(vec![group("trap", None)]);
        groups.assign(first, 0);
        groups.assign(second, 0);
        registry.set_map_groups(groups);

        registry.despawn(first).unwrap();
        assert_eq!(registry.map_groups().group_of(first), None);
        assert_eq!(registry.map_groups().group_of(second), Some(0));

        registry.clear_for_level_unload();
        assert!(registry.map_groups().groups().is_empty());
        assert_eq!(registry.map_groups().group_of(second), None);
    }
}
