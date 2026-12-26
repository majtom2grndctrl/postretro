// TrenchBroom groups read into the tree that name lookup walks. Layers stay out.
// See: context/lib/build_pipeline.md §Map groups

use std::collections::HashMap;

use shambler::GeoMap;
use shambler::entity::EntityId;

use super::assemblies::assembly_reference;
use super::get_property;
use crate::map_data::MapAssembly;
use crate::name_scope::{Group, GroupId, GroupTree, authored_group_name};

/// The map's groups, and which one each editor id means.
pub(super) struct MapGroups {
    pub(super) tree: GroupTree,
    by_editor_id: HashMap<String, GroupId>,
}

impl MapGroups {
    /// `markers` are the `func_group` entities behind `assemblies`, in the same
    /// order. A marker `assembly_by_group_id` leaves out has a missing or
    /// repeated id, so nothing can state that it is inside it: its contents
    /// count as ungrouped.
    pub(super) fn from_markers(
        geo_map: &GeoMap,
        markers: &[EntityId],
        assemblies: &[MapAssembly],
        assembly_by_group_id: &HashMap<String, usize>,
    ) -> Self {
        let groups: Vec<(&EntityId, &MapAssembly)> = markers
            .iter()
            .zip(assemblies)
            .enumerate()
            .filter(|(index, (marker, assembly))| {
                assembly_by_group_id.get(&assembly.group_id) == Some(index)
                    && get_property(geo_map, marker, "_tb_type")
                        .is_none_or(|kind| kind.trim() != "_tb_layer")
            })
            .map(|(_, group)| group)
            .collect();
        let by_editor_id: HashMap<String, GroupId> = groups
            .iter()
            .enumerate()
            .map(|(index, (_, assembly))| (assembly.group_id.clone(), GroupId(index)))
            .collect();
        let tree = GroupTree::new(
            groups
                .into_iter()
                .map(|(marker, assembly)| Group {
                    label: group_label(geo_map, marker, assembly),
                    name: get_property(geo_map, marker, "_tb_name")
                        .and_then(|name| authored_group_name(&name)),
                    link_id: assembly.linked_group_id.clone(),
                    parent: stated_group(geo_map, marker, &by_editor_id),
                })
                .collect(),
        );
        Self { tree, by_editor_id }
    }

    /// The innermost group that holds an entity.
    pub(super) fn of(&self, geo_map: &GeoMap, entity: &EntityId) -> Option<GroupId> {
        stated_group(geo_map, entity, &self.by_editor_id)
    }
}

fn stated_group(
    geo_map: &GeoMap,
    entity: &EntityId,
    by_editor_id: &HashMap<String, GroupId>,
) -> Option<GroupId> {
    by_editor_id
        .get(get_property(geo_map, entity, "_tb_group")?.trim())
        .copied()
}

fn group_label(geo_map: &GeoMap, marker: &EntityId, assembly: &MapAssembly) -> String {
    let reference = assembly_reference(assembly);
    match get_property(geo_map, marker, "_tb_name") {
        Some(name) if !name.trim().is_empty() => format!("group `{}` ({reference})", name.trim()),
        _ => format!("an unnamed group ({reference})"),
    }
}
