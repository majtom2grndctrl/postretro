// Editor-group markers read into assemblies, and the members they hold.
// See: context/lib/build_pipeline.md §Map groups

use std::collections::{HashMap, HashSet};

use shambler::GeoMap;
use shambler::entity::EntityId;

use super::get_property;
use crate::map_data::MapAssembly;

/// Transient indices of sibling members recognized by the format adapter.
///
/// Assemblies themselves remain compiler-shaped identity/provenance records;
/// this map exists only while the parser has indices into its typed outputs.
/// A later assembly consumer can use it before those temporary parse vectors
/// are resolved without letting `_tb_group` enter a generic runtime KVP bag.
#[derive(Debug, Default)]
pub(super) struct AssemblyMembers {
    pub(super) light_indices: Vec<usize>,
    pub(super) pending_mover_indices: Vec<usize>,
    pub(super) map_entity_indices: Vec<usize>,
    pub(super) trigger_indices: Vec<usize>,
}

impl AssemblyMembers {
    #[cfg(debug_assertions)]
    pub(super) fn indices_are_in_bounds(
        &self,
        light_count: usize,
        pending_mover_count: usize,
        map_entity_count: usize,
        trigger_count: usize,
    ) -> bool {
        self.light_indices.iter().all(|&index| index < light_count)
            && self
                .pending_mover_indices
                .iter()
                .all(|&index| index < pending_mover_count)
            && self
                .map_entity_indices
                .iter()
                .all(|&index| index < map_entity_count)
            && self
                .trigger_indices
                .iter()
                .all(|&index| index < trigger_count)
    }
}

/// Read a `func_group` marker into the canonical identity the rest of the
/// compiler can use. The editor-specific keys stop at this adapter boundary.
pub(super) fn map_assembly_from_marker(geo_map: &GeoMap, entity_id: &EntityId) -> MapAssembly {
    let group_id = get_property(geo_map, entity_id, "_tb_id")
        .map(|value| value.trim().to_owned())
        .unwrap_or_default();
    let provenance = get_property(geo_map, entity_id, "_tb_name")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            if group_id.is_empty() {
                "group <unnamed>".to_string()
            } else {
                format!("group {group_id}")
            }
        });
    let linked_group_id = get_property(geo_map, entity_id, "_tb_linked_group_id")
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .strip_prefix('{')
                .and_then(|value| value.strip_suffix('}'))
                .unwrap_or(&value)
                .to_owned()
        });

    MapAssembly {
        provenance,
        address: vec![group_id.clone()],
        group_id,
        linked_group_id,
    }
}

/// A marker's place in the editor's group tree: the `_tb_id` its own
/// `_tb_group` names, and its `_tb_name` (empty when absent).
pub(super) struct MarkerTreeLink {
    pub(super) parent_group_id: Option<String>,
    pub(super) name: String,
}

pub(super) fn marker_tree_link(geo_map: &GeoMap, entity_id: &EntityId) -> MarkerTreeLink {
    MarkerTreeLink {
        parent_group_id: get_property(geo_map, entity_id, "_tb_group")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        name: get_property(geo_map, entity_id, "_tb_name")
            .map(|value| value.trim().to_owned())
            .unwrap_or_default(),
    }
}

/// Fill each assembly's sync-stable [`MapAssembly::address`].
///
/// TrenchBroom keeps a group's `_tb_id` across saves, except that editing one
/// instance of a linked group rebuilds every other instance's contents: each
/// group nested inside an instance takes a new `_tb_id`, keeping its name,
/// while the outermost linked instance keeps its own id. So a group with a
/// linked ancestor (or itself linked) is addressed from the outermost linked
/// instance in its chain by name path; any other group by its own id. A
/// parent the marker table cannot resolve (missing or duplicated id) ends the
/// chain; a loop leaves the group at its own id.
pub(super) fn assign_assembly_addresses(
    assemblies: &mut [MapAssembly],
    links: &[MarkerTreeLink],
    assembly_by_group_id: &HashMap<String, usize>,
) {
    debug_assert_eq!(assemblies.len(), links.len());
    let addresses: Vec<Option<Vec<String>>> = (0..assemblies.len())
        .map(|index| {
            // `chain[0]` is this group, the last entry its root.
            let mut chain = vec![index];
            let mut visited = HashSet::from([index]);
            let mut current = index;
            while let Some(parent) = links[current]
                .parent_group_id
                .as_ref()
                .and_then(|id| assembly_by_group_id.get(id).copied())
            {
                if !visited.insert(parent) {
                    return None;
                }
                chain.push(parent);
                current = parent;
            }
            let outermost_linked = chain
                .iter()
                .rposition(|&member| assemblies[member].linked_group_id.is_some())?;
            let mut address = vec![assemblies[chain[outermost_linked]].group_id.clone()];
            address.extend(
                chain[..outermost_linked]
                    .iter()
                    .rev()
                    .map(|&member| links[member].name.clone()),
            );
            Some(address)
        })
        .collect();
    for (assembly, address) in assemblies.iter_mut().zip(addresses) {
        if let Some(address) = address {
            assembly.address = address;
        }
    }
}

/// How a diagnostic names a group after its name: by id when its address is
/// its id, otherwise by the address, which is a name path, not an id.
pub(super) fn assembly_reference(assembly: &MapAssembly) -> String {
    match assembly.address.as_slice() {
        [id] => format!("id `{id}`"),
        address => format!("address `{}`", address.join("/")),
    }
}
