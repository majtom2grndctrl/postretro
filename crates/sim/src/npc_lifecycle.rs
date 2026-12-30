//! Settled deaths and the host's bounded corpse retention.
//! See: context/lib/entity_model.md §7c.

use std::collections::HashSet;

use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;

use crate::{impact_effects::mark_terminal_despawn, npc_tiers::ScheduleInput};

const DEFAULT_CORPSE_BUDGET: u32 = 8;
const MAX_CORPSE_BUDGET: u32 = 16;

pub(crate) fn sweep(
    registry: &mut EntityRegistry,
    progress: &mut ProgressTracker,
    mut schedule: Option<ScheduleInput<'_>>,
) -> Vec<String> {
    // Every NPC is the level's, and none dies while it is held.
    if registry.is_level_held() {
        return Vec::new();
    }
    let current = registry.take_npc_death_order();
    let mut corpses = registry.take_counted_corpses();
    corpses.retain(|&id| takes_slot(registry, id));
    let previously_counted: HashSet<_> = corpses.iter().copied().collect();
    let mut dead: Vec<_> = registry
        .iter_with_kind(ComponentKind::Brain)
        .filter_map(|(id, _)| registry.npc_is_dead(id).then_some(id))
        .collect();
    dead.sort_by_key(|id| (current.get(id).copied().unwrap_or(u64::MAX), *id));

    let mut events = Vec::new();
    for id in dead {
        events.extend(progress.on_entity_killed(id));
        if takes_slot(registry, id) && !previously_counted.contains(&id) {
            corpses.push(id);
        }
    }

    let budget = registry.corpse_budget(DEFAULT_CORPSE_BUDGET, MAX_CORPSE_BUDGET);
    if corpses.len() > budget {
        let mut to_evict = corpses.len() - budget;
        if let Some(schedule) = schedule.as_mut() {
            corpses.retain(|&id| {
                if to_evict == 0 {
                    return true;
                }
                let perceived = registry
                    .get_component::<Transform>(id)
                    .map_or(true, |pose| {
                        schedule.scheduler.perception.npc_perceived(
                            schedule.level,
                            id,
                            pose.position,
                        )
                    });
                if !perceived {
                    mark_terminal_despawn(registry, id);
                    to_evict -= 1;
                }
                perceived
            });
        }
        for id in corpses.drain(..to_evict) {
            mark_terminal_despawn(registry, id);
        }
    }
    registry.store_counted_corpses(corpses);
    events
}

fn takes_slot(registry: &EntityRegistry, id: EntityId) -> bool {
    registry.npc_is_dead(id) && !registry.keep_corpse(id) && !registry.is_leaving_frame(id)
}

/// Validate subscriptions against the composed vocabulary at install/reload.
pub fn warn_unknown_event_states(ctx: &postretro_entities::ScriptCtx) {
    if !postretro_scripting_core::group_resolution::group_commands_apply_here(ctx) {
        return;
    }
    let data = ctx.data_registry.borrow();
    for event in data.npc_events.iter().chain(&data.level_npc_events) {
        let postretro_entities::NpcEventSource::EntersLifeState { state } = &event.source;
        if data.life_state_names.binary_search(state).is_err() {
            data.report_fault(
                log::Level::Warn,
                format_args!("[LifeState] npcEvents entersLifeState names unknown state `{state}`"),
            );
        }
    }
}

/// Drain the entries captured while the bodies still held their entry tags.
/// Each entry gets an independent dispatch, including consecutive entries
/// to the same state by different NPCs in one tick.
pub fn dispatch_entries(
    ctx: &postretro_entities::ScriptCtx,
    sequence_registry: &postretro_scripting_core::sequence::SequencedPrimitiveRegistry,
    reaction_registry: &postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry,
    system_registry: &postretro_scripting_core::reaction_registry::SystemReactionRegistry,
) {
    let entries = ctx.registry.borrow_mut().take_npc_life_state_entries();
    if entries.is_empty()
        || !postretro_scripting_core::group_resolution::group_commands_apply_here(ctx)
    {
        return;
    }
    let data = ctx.data_registry.borrow();
    for entry in entries {
        let names = data
            .npc_events
            .iter()
            .chain(&data.level_npc_events)
            .filter(|event| {
                let postretro_entities::NpcEventSource::EntersLifeState { state } = &event.source;
                *state == entry.state
                    && event
                        .tag
                        .as_ref()
                        .is_none_or(|tag| entry.tags.contains(tag))
            })
            .flat_map(|event| event.fire.iter().cloned())
            .map(|name| {
                (
                    name,
                    postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
                )
            });
        postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences(
            names,
            &data,
            sequence_registry,
            reaction_registry,
            system_registry,
            ctx,
        );
    }
}

#[cfg(test)]
mod tests;
