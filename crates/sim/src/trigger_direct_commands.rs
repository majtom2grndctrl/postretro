//! A trigger's no-script `command`: per-kind acceptance, Enter application, install check.
//! See: context/lib/build_pipeline.md §Custom FGD (trigger_volume) · context/lib/scripting.md §12

use postretro_entities::components::projectile_trap::TrapRequest;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, TriggerCommand, TriggerTargetScope,
    TriggerVolumeComponent,
};

use crate::attack_pools::{AttackPoolVerb, issue_attack_pool_request};
use crate::item_spawner::fire_item_spawn_member;
use crate::kinematic_mover::MoverAutoCloseTimers;
use crate::mover_commands::apply_mover_command_to_known_movers;
use crate::spawner::{SpawnContext, spawn_from_spawner_member};

/// The member kinds a trigger command can reach. A member carrying a brain is
/// never one, whatever its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    Mover,
    Trap,
    Spawner,
    ItemSpawn,
    AttackPool,
}

const COMMAND_KINDS: [(CommandKind, ComponentKind); 5] = [
    (CommandKind::Mover, ComponentKind::KinematicMover),
    (CommandKind::Trap, ComponentKind::ProjectileTrap),
    (CommandKind::Spawner, ComponentKind::Spawner),
    (CommandKind::ItemSpawn, ComponentKind::ItemSpawn),
    (CommandKind::AttackPool, ComponentKind::AttackPool),
];

/// The acceptance table. Movers take their motion commands, traps `fire`,
/// `start` and `stop`, spawners and item points `fire`, attack pools
/// `start` and `stop`.
fn accepts(kind: CommandKind, command: &TriggerCommand) -> bool {
    match kind {
        CommandKind::Mover => !matches!(command, TriggerCommand::Fire),
        CommandKind::Trap => matches!(
            command,
            TriggerCommand::Fire | TriggerCommand::Start | TriggerCommand::Stop
        ),
        CommandKind::Spawner | CommandKind::ItemSpawn => matches!(command, TriggerCommand::Fire),
        CommandKind::AttackPool => {
            matches!(command, TriggerCommand::Start | TriggerCommand::Stop)
        }
    }
}

fn trap_request(command: &TriggerCommand) -> Option<TrapRequest> {
    match command {
        TriggerCommand::Fire => Some(TrapRequest::Fire),
        TriggerCommand::Start => Some(TrapRequest::Start {
            interval_ms: None,
            phase_ms: None,
        }),
        TriggerCommand::Stop => Some(TrapRequest::Stop),
        TriggerCommand::Reverse | TriggerCommand::GoToPathNode(_) => None,
    }
}

fn has_brain(registry: &EntityRegistry, id: EntityId) -> bool {
    matches!(
        registry.has_component_kind(id, ComponentKind::Brain),
        Ok(true)
    )
}

/// The entities a trigger's command is addressed to: those carrying its
/// `target_tag`, anywhere in the map or inside the trigger's own map group.
struct Reach<'a> {
    tag: &'a str,
    /// `None` is the whole map. A scoped trigger always has a group: the level
    /// load refuses one without.
    group: Option<Option<u32>>,
}

impl<'a> Reach<'a> {
    fn of(registry: &EntityRegistry, id: EntityId, trigger: &'a TriggerVolumeComponent) -> Self {
        Self {
            tag: &trigger.target_tag,
            group: match trigger.target_scope {
                TriggerTargetScope::Map => None,
                TriggerTargetScope::Group => Some(registry.map_groups().group_of(id)),
            },
        }
    }

    /// Carriers of the tag with a component of `column`.
    fn carriers(
        &self,
        registry: &'a EntityRegistry,
        column: ComponentKind,
    ) -> impl Iterator<Item = EntityId> + 'a {
        let group = self.group;
        registry
            .query_by_component_and_tag(column, Some(self.tag))
            .map(|(id, _)| id)
            .filter(move |&id| match group {
                None => true,
                Some(own) => own.is_some_and(|own| registry.map_groups().holds(own, id)),
            })
    }
}

/// Brainless members of `kind`'s column in reach, in registry order.
fn reached_members(
    registry: &EntityRegistry,
    column: ComponentKind,
    reach: &Reach<'_>,
) -> Vec<EntityId> {
    let mut members: Vec<EntityId> = reach
        .carriers(registry, column)
        .filter(|&id| !has_brain(registry, id))
        .collect();
    members.sort_unstable();
    members
}

/// Shared handles a trigger's direct command reaches beyond the registry.
#[derive(Debug, Clone, Default)]
pub struct DirectCommandHandles {
    pub auto_close_timers: Option<MoverAutoCloseTimers>,
    /// Absent in fixtures that author no spawner; a spawner `fire` then skips.
    pub spawn_context: Option<SpawnContext>,
}

/// Apply a trigger's command on Enter to every brainless member its
/// `target_tag` reaches whose kind accepts it. Runs only on the authoritative trigger tick,
/// so a trap request here acts on this tick's trap stage and an attack-pool
/// request on this tick's arbitration.
pub(crate) fn apply_direct_trigger_command(
    registry: &mut EntityRegistry,
    id: EntityId,
    trigger: &TriggerVolumeComponent,
    handles: &DirectCommandHandles,
) {
    if trigger.target_tag.is_empty() {
        return;
    }
    let command = &trigger.command;
    let reach = Reach::of(registry, id, trigger);
    for (kind, column) in COMMAND_KINDS {
        if !accepts(kind, command) {
            continue;
        }
        let members = reached_members(registry, column, &reach);
        if members.is_empty() {
            continue;
        }
        match kind {
            CommandKind::Mover => {
                let mover = command
                    .mover_command()
                    .expect("movers accept only commands with a mover form");
                apply_mover_command_to_known_movers(
                    registry,
                    &members,
                    &mover,
                    handles.auto_close_timers.as_ref(),
                );
            }
            CommandKind::Trap => {
                let request = trap_request(command).expect("traps accept only trap requests");
                for trap in members {
                    crate::traps::issue_trap_request(registry, trap, request);
                }
            }
            CommandKind::Spawner => {
                let Some(spawn_context) = handles.spawn_context.as_ref() else {
                    log::debug!("[Trigger] spawner `fire` without a spawn context; skipping");
                    continue;
                };
                for spawner in members {
                    spawn_from_spawner_member(registry, spawner, spawn_context);
                }
            }
            CommandKind::ItemSpawn => {
                let Some(spawn_context) = handles.spawn_context.as_ref() else {
                    log::debug!("[Trigger] item_spawn `fire` without a spawn context; skipping");
                    continue;
                };
                for point in members {
                    fire_item_spawn_member(registry, point, spawn_context);
                }
            }
            CommandKind::AttackPool => {
                let verb = match command {
                    TriggerCommand::Start => AttackPoolVerb::Start,
                    _ => AttackPoolVerb::Stop,
                };
                for pool in members {
                    issue_attack_pool_request(registry, pool, verb);
                }
            }
        }
    }
}

/// Warn once per trigger whose non-empty `target_tag` reaches some entity but
/// no member accepts the trigger's command. An empty or unmatched tag stays
/// silent. Runs at level install, after every map placement materializes.
pub fn warn_unaccepted_trigger_commands(registry: &EntityRegistry) {
    let mut triggers: Vec<(EntityId, TriggerVolumeComponent)> = registry
        .iter_with_kind(ComponentKind::TriggerVolume)
        .filter_map(|(id, _)| {
            registry
                .get_component::<TriggerVolumeComponent>(id)
                .ok()
                .map(|trigger| (id, trigger.clone()))
        })
        .collect();
    triggers.sort_unstable_by_key(|(id, _)| *id);
    for (id, trigger) in triggers {
        let tag = trigger.target_tag.as_str();
        if tag.is_empty() {
            continue;
        }
        let reach = Reach::of(registry, id, &trigger);
        let carried = reach
            .carriers(registry, ComponentKind::Transform)
            .next()
            .is_some();
        let accepted = COMMAND_KINDS.iter().any(|&(kind, column)| {
            accepts(kind, &trigger.command) && !reached_members(registry, column, &reach).is_empty()
        });
        if carried && !accepted {
            let (among, there) = match trigger.target_scope {
                TriggerTargetScope::Map => ("", ""),
                TriggerTargetScope::Group => (" in its own map group", " there"),
            };
            log::warn!(
                "[Trigger] trigger {id}: command `{}` reaches no member tagged `{tag}`{among}; no brainless member carrying the tag{there} accepts it",
                command_name(&trigger.command)
            );
        }
    }
}

fn command_name(command: &TriggerCommand) -> &'static str {
    match command {
        TriggerCommand::Start => "start",
        TriggerCommand::Stop => "stop",
        TriggerCommand::Reverse => "reverse",
        TriggerCommand::GoToPathNode(_) => "go_to_path_node",
        TriggerCommand::Fire => "fire",
    }
}

#[cfg(test)]
mod tests;
