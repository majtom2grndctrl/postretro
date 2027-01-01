// The level's map groups, handed to the registry once every entity a level
// script can ask for has spawned.
// See: context/lib/build_pipeline.md §PRL section IDs (Assemblies, id 67)

use postretro_entities::components::map_ordinal::MapOrdinal;
use postretro_entities::registry::{MapGroup, MapGroups};
use postretro_entities::{ComponentKind, EntityId, EntityRegistry};
use postretro_level_format::assemblies::{AssembliesSection, AssemblyTable};

/// Read the section's members as entities. `entity_at` answers for every table
/// but map entities, whose entities carry their record's position themselves:
/// `None` is a record whose entity did not spawn. Of those, only the ones
/// `spawned_by_now` answers for join: the groups are what a script asks before
/// the later placements spawn.
pub(super) fn install_map_groups(
    registry: &mut EntityRegistry,
    section: &AssembliesSection,
    entity_at: impl Fn(AssemblyTable, usize) -> Option<EntityId>,
    spawned_by_now: impl Fn(EntityId) -> bool,
) {
    let mut groups = MapGroups::new(
        section
            .assemblies
            .iter()
            .map(|assembly| MapGroup {
                name: assembly.name.clone(),
                parent: assembly.parent,
            })
            .collect(),
    );
    for member in &section.members {
        if let Some(entity) = entity_at(member.table, member.position as usize) {
            groups.assign(entity, member.assembly);
        }
    }
    for (entity, _) in registry.iter_with_kind(ComponentKind::MapOrdinal) {
        if !spawned_by_now(entity) {
            continue;
        }
        let group = registry
            .get_component::<MapOrdinal>(entity)
            .ok()
            .and_then(|ordinal| section.group_of(AssemblyTable::MapEntities, ordinal.0 as usize));
        if let Some(group) = group {
            groups.assign(entity, group);
        }
    }
    registry.set_map_groups(groups);
}
