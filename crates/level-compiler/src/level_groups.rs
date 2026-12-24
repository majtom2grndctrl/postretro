// The groups a level knows: one tree for the level file and for the build's own
// run of the level script, so both answer a script alike.
// See: context/lib/build_pipeline.md §Map groups

use std::collections::BTreeSet;

use postretro_level_format::assemblies::{
    AssembliesSection, AssemblyMember, AssemblyRecord, AssemblyTable,
};

use crate::map_data::MapEntityRecord;
use crate::member_groups::MemberGroups;
use crate::name_scope::{GroupId, GroupTree};
use crate::script_light_membership::is_script_member_classname;

/// A map's groups as its level has them.
#[derive(Debug, Clone)]
pub(crate) struct RecordedGroups {
    /// Absent when no recorded entity is in a group.
    pub(crate) section: Option<AssembliesSection>,
    index: Vec<Option<u32>>,
}

impl RecordedGroups {
    /// A group's index in the level's tree; `None` when the level leaves it
    /// out.
    pub(crate) fn index_of(&self, group: Option<GroupId>) -> Option<u32> {
        self.index[group?.0]
    }

    /// The names only groups the level leaves out have, each once: they hold
    /// nothing a level script can reach.
    pub(crate) fn unreached_names(&self, tree: &GroupTree) -> Vec<String> {
        let names = |recorded: bool| -> BTreeSet<&str> {
            (0..tree.len())
                .map(GroupId)
                .filter(|&group| self.index_of(Some(group)).is_some() == recorded)
                .filter_map(|group| tree.name(group))
                .collect()
        };
        names(false)
            .difference(&names(true))
            .map(|&name| name.to_owned())
            .collect()
    }
}

/// The groups a level knows, from `runtime_lights`: for each light the
/// level keeps, in its order, that light's index in the parsed map.
pub(crate) fn recorded_groups(
    groups: &MemberGroups,
    map_entities: &[MapEntityRecord],
    runtime_lights: &[usize],
) -> RecordedGroups {
    let tree = &groups.tree;
    let lights = groups.of_table(AssemblyTable::Lights);
    let members: Vec<(AssemblyTable, usize, GroupId)> = AssemblyTable::ALL
        .into_iter()
        .flat_map(|table| {
            let group_of_each: Vec<Option<GroupId>> = match table {
                AssemblyTable::Lights => {
                    runtime_lights.iter().map(|&light| lights[light]).collect()
                }
                AssemblyTable::MapEntities => groups
                    .of_table(table)
                    .iter()
                    .zip(map_entities)
                    .map(|(&group, entity)| {
                        group.filter(|_| is_script_member_classname(&entity.classname))
                    })
                    .collect(),
                _ => groups.of_table(table).to_vec(),
            };
            group_of_each
                .into_iter()
                .enumerate()
                .filter_map(move |(position, group)| Some((table, position, group?)))
        })
        .collect();

    let mut holds_a_member = vec![false; tree.len()];
    for &(_, _, group) in &members {
        for around in tree.around(Some(group)) {
            holds_a_member[around.0] = true;
        }
    }
    // Map order, but a marker may stand before the one around it.
    let mut order = Vec::new();
    let mut index = vec![None; tree.len()];
    for group in (0..tree.len()).map(GroupId) {
        if !holds_a_member[group.0] {
            continue;
        }
        let mut inward: Vec<GroupId> = tree.around(Some(group)).collect();
        inward.reverse();
        for group in inward {
            if index[group.0].is_none() {
                index[group.0] = Some(order.len() as u32);
                order.push(group);
            }
        }
    }
    let section = (!order.is_empty()).then(|| AssembliesSection {
        assemblies: order
            .iter()
            .map(|&group| AssemblyRecord {
                name: tree.name(group).unwrap_or_default().to_owned(),
                parent: tree.parent(group).and_then(|parent| index[parent.0]),
            })
            .collect(),
        members: members
            .iter()
            .filter_map(|&(table, position, group)| {
                Some(AssemblyMember {
                    table,
                    position: position as u32,
                    assembly: index[group.0]?,
                })
            })
            .collect(),
    });
    RecordedGroups { section, index }
}

#[cfg(test)]
mod tests;
