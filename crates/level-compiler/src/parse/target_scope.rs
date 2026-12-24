// What a trigger's `target_tag` reaches from its map group: the checks behind
// `target_scope`, and the warning for a copy that lacks it.
// See: context/lib/build_pipeline.md §Map groups

use postretro_level_format::assemblies::AssemblyTable;
use postretro_level_format::trigger_volumes::TargetScope;

use crate::map_data::{MapEntityRecord, MapKinematicMover, MapTriggerVolume};
use crate::member_groups::MemberGroups;
use crate::name_scope::{GroupId, GroupTree};
use crate::script_light_membership::{
    ATTACK_POOL_CLASSNAME, ENTITY_SPAWNER_CLASSNAME, PROJECTILE_TRAP_CLASSNAME,
};

/// An entity a trigger's command can drive.
struct Target<'a> {
    tags: &'a [String],
    group: Option<GroupId>,
}

/// Check every trigger's reach against the map's groups. `labels` names each
/// trigger as its author finds it. A trigger that states the scope with no
/// group around it, as in a prefab file opened alone, falls back to the map.
pub(super) fn resolve_target_scopes(
    triggers: &mut [MapTriggerVolume],
    labels: &[String],
    movers: &[MapKinematicMover],
    map_entities: &[MapEntityRecord],
    groups: &MemberGroups,
) -> anyhow::Result<()> {
    debug_assert_eq!(triggers.len(), labels.len());
    let tree = &groups.tree;
    let movers = movers
        .iter()
        .zip(groups.of_table(AssemblyTable::Movers))
        .map(|(mover, &group)| Target {
            tags: &mover.tags,
            group,
        });
    let placed = map_entities
        .iter()
        .zip(groups.of_table(AssemblyTable::MapEntities))
        .filter(|(entity, _)| {
            [
                PROJECTILE_TRAP_CLASSNAME,
                ENTITY_SPAWNER_CLASSNAME,
                ATTACK_POOL_CLASSNAME,
            ]
            .contains(&entity.classname.as_str())
        })
        .map(|(entity, &group)| Target {
            tags: &entity.tags,
            group,
        });
    let targets: Vec<Target<'_>> = movers.chain(placed).collect();

    for ((trigger, label), &group) in triggers
        .iter_mut()
        .zip(labels)
        .zip(groups.of_table(AssemblyTable::Triggers))
    {
        let tag = trigger.target_tag.as_str();
        let reached: Vec<Option<GroupId>> = targets
            .iter()
            .filter(|target| target.tags.iter().any(|carried| carried == tag))
            .map(|target| target.group)
            .collect();
        match (trigger.target_scope, group) {
            (TargetScope::Group, Some(group)) => {
                if !reached.iter().any(|&target| tree.holds(group, target)) {
                    anyhow::bail!(
                        "{label} states `target_scope` `group`, but {} holds no kinematic_mover, projectile_trap, entity_spawner or ai_attack_pool tagged `{tag}`",
                        tree.label(group)
                    );
                }
            }
            (TargetScope::Group, None) => {
                log::warn!(
                    "[Compiler] {label} states `target_scope` `group` but is in no group; its `target_tag` `{tag}` reaches the whole map"
                );
                trigger.target_scope = TargetScope::Map;
            }
            (TargetScope::Map, _) => {
                if let Some((own, copy)) = reach_into_a_copy(tree, group, &reached) {
                    log::warn!(
                        "[Compiler] {label} has `target_tag` `{tag}`, which reaches targets in {} and in its copy, {}; state `target_scope` `group` to stay in its own group, or move it out of the group if it means to reach every copy",
                        tree.label(own),
                        tree.label(copy)
                    );
                }
            }
        }
    }
    Ok(())
}

/// The innermost group around a trigger that holds a target while a copy of it
/// holds one too, with that copy.
fn reach_into_a_copy(
    tree: &GroupTree,
    trigger: Option<GroupId>,
    reached: &[Option<GroupId>],
) -> Option<(GroupId, GroupId)> {
    tree.around(trigger).find_map(|own| {
        if !reached.iter().any(|&target| tree.holds(own, target)) {
            return None;
        }
        reached
            .iter()
            .flat_map(|&target| tree.around(target))
            .find(|&other| tree.are_copies(own, other))
            .map(|copy| (own, copy))
    })
}

#[cfg(test)]
#[path = "target_scope/tests.rs"]
mod tests;
