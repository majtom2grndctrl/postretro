//! A reload rewrites how a live NPC's body moves, as it does a live player's.
//! See: context/lib/entity_model.md §7b, §7c

use postretro_foundation::SharedMovementParams;

use super::*;
use crate::components::agent::AgentComponent;

/// Stage a live NPC's `movement` block, whole: an entry or block the reload
/// drops returns to its default. A reload that drops `behavior` describes no
/// NPC, so the live one keeps its body, as it keeps its items. Fields in
/// `behavior`, `moveSpeed` included, wait for the next spawn.
pub(super) fn plan_npc_movement(
    entity: EntityId,
    descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    let Ok(agent) = registry.get_component::<AgentComponent>(entity) else {
        return;
    };
    if !registry.is_npc(entity) || descriptor.behavior.is_none() {
        return;
    }
    let movement = descriptor.npc_shared_movement();
    if !agent.moves_by(&movement) {
        plan.actions
            .push(DescriptorRefreshAction::NpcMovement { entity, movement });
    }
}

pub(super) fn apply_npc_movement(
    registry: &mut EntityRegistry,
    entity: EntityId,
    movement: &SharedMovementParams,
) -> Result<(), RegistryError> {
    let mut agent = registry.get_component::<AgentComponent>(entity)?.clone();
    agent.set_movement(movement);
    registry.set_component(entity, agent)
}
