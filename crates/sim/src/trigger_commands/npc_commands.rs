//! `updateNpcState` execution at the fixed-tick seam; `equipNpc` / `wieldNpc` queue inline in `trigger_commands.rs`.
//! See: context/lib/scripting.md §12.

use super::*;

pub(super) fn apply_npc_state(
    registry: &mut EntityRegistry,
    target: &BoundTarget,
    aggro: Option<bool>,
) {
    let targets: Vec<_> = match target {
        BoundTarget::Tag(tag) => registry
            .query_by_component_and_tag(ComponentKind::Brain, Some(tag))
            .map(|(entity, _)| entity)
            .collect(),
        BoundTarget::Group(group) => resolve_group(registry, group),
        BoundTarget::Entity(_)
        | BoundTarget::Activators
        | BoundTarget::FiredTrigger
        | BoundTarget::FiredTeleporter
        | BoundTarget::FiredSeam
        | BoundTarget::FiredItemSpawn
        | BoundTarget::EventPlayer => {
            log::warn!(
                "[Trigger] updateNpcState requires a tag or group target; special target is invalid; skipping"
            );
            return;
        }
    };
    if targets.is_empty() {
        log::debug!("[Trigger] updateNpcState: empty Brain match, no-op");
        return;
    }
    let args = UpdateNpcStateArgs { aggro };
    for entity in targets {
        apply_update_npc_state_to_brain(registry, entity, &args);
    }
}
