// What a trigger's `target_tag` reaches from its map group: the checks behind
// `target_scope`, and the warning for a copy that lacks it.
// See: context/lib/build_pipeline.md §Map groups

use std::collections::{HashMap, HashSet};

use postretro_level_format::assemblies::AssemblyTable;
use postretro_level_format::trigger_volumes::TargetScope;

use crate::map_data::{MapEntityRecord, MapKinematicMover, MapTriggerVolume};
use crate::member_groups::MemberGroups;
use crate::name_scope::{GroupId, GroupTree};
use crate::script_light_membership::{
    ATTACK_POOL_CLASSNAME, ENTITY_SPAWNER_CLASSNAME, ITEM_SPAWN_CLASSNAME,
    PROJECTILE_TRAP_CLASSNAME,
};

/// What carries one tag, of all that a trigger's command can drive.
#[derive(Default)]
struct Tagged {
    /// The group each target stands in, in map order.
    targets: Vec<Option<GroupId>>,
    /// Every group that holds one, at any depth.
    holders: HashSet<GroupId>,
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
        .map(|(mover, &group)| (&mover.tags, group));
    let placed = map_entities
        .iter()
        .zip(groups.of_table(AssemblyTable::MapEntities))
        .filter(|(entity, _)| {
            [
                PROJECTILE_TRAP_CLASSNAME,
                ENTITY_SPAWNER_CLASSNAME,
                ITEM_SPAWN_CLASSNAME,
                ATTACK_POOL_CLASSNAME,
            ]
            .contains(&entity.classname.as_str())
        })
        .map(|(entity, &group)| (&entity.tags, group));
    let mut by_tag: HashMap<&str, Tagged> = HashMap::new();
    for (tags, group) in movers.chain(placed) {
        for tag in tags {
            let tagged = by_tag.entry(tag).or_default();
            tagged.targets.push(group);
            tagged.holders.extend(tree.around(group));
        }
    }
    let none = Tagged::default();

    for ((trigger, label), &group) in triggers
        .iter_mut()
        .zip(labels)
        .zip(groups.of_table(AssemblyTable::Triggers))
    {
        let tag = trigger.target_tag.as_str();
        let reached = by_tag.get(tag).unwrap_or(&none);
        match (trigger.target_scope, group) {
            (TargetScope::Group, Some(group)) => {
                if !reached.holders.contains(&group) {
                    anyhow::bail!(
                        "{label} states `target_scope` `group`, but {} holds no kinematic_mover, projectile_trap, entity_spawner, item_spawn or ai_attack_pool tagged `{tag}`",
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
                if let Some((own, copy)) = reach_into_a_copy(tree, group, reached) {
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
    reached: &Tagged,
) -> Option<(GroupId, GroupId)> {
    tree.around(trigger).find_map(|own| {
        if !reached.holders.contains(&own) {
            return None;
        }
        reached
            .targets
            .iter()
            .flat_map(|&target| tree.around(target))
            .find(|&other| tree.are_copies(own, other))
            .map(|copy| (own, copy))
    })
}

#[cfg(test)]
#[path = "target_scope/tests.rs"]
mod tests;
