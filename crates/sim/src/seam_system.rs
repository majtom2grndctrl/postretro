//! Authoritative level-seam event bindings: `arrive`, which runs in-tick and
//! leaves its presentation to the frame-end drain, and the door's `waiting`,
//! `ready` and `cancelled`, which run whole in that drain.
//! See: context/lib/entity_model.md §7e (Level Seams) · context/lib/scripting.md §12

use std::cell::RefCell;
use std::collections::HashSet;

use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, FireOrigin, FireSubject, ReactionDescriptor,
    ScriptCtx, SeamComponent, SeamEvent, SequenceTarget, SystemCommandFireContext,
};
use postretro_foundation::Seat;
use postretro_scripting_core::group_resolution::group_commands_apply_here;
use postretro_scripting_core::ir_scopes::DispatchScope;
use postretro_scripting_core::player_event_scope::{
    reaction_uses_event_player, reads_dispatch_input,
};
use postretro_scripting_core::reaction_dispatch::{
    PrepartitionedReactionStep, ResidualOrigin, fire_prepartitioned_reactions_with_sequences,
};

use crate::mover_commands::MoverCommandDiagnostics;
use crate::residual_drain::ResidualRegistries;
use crate::scripting_systems::reaction_scheduler::ReactionScheduler;
use crate::spawner::SpawnContext;
use crate::trigger_bindings::{BindSite, partition_direct_reaction};
use crate::trigger_commands::{BoundTriggerCommand, TriggerFireContext};
use crate::trigger_system::PlayerId;

/// What one event of one seam runs.
#[derive(Default)]
struct EventBinding {
    commands: Vec<BoundTriggerCommand>,
    residual: Vec<PrepartitionedReactionStep>,
}

#[derive(Default)]
struct Binding {
    entity: Option<EntityId>,
    /// By [`SeamEvent`], in its order.
    events: [EventBinding; SeamEvent::ALL.len()],
}

/// Indexed by the baked seam index. Built at install and recomposition.
#[derive(Default)]
pub struct SeamBindingTable {
    bindings: Vec<Binding>,
    scope: Option<RefCell<DispatchScope>>,
    diagnostics: MoverCommandDiagnostics,
    spawn_context: SpawnContext,
}

/// Presentation/wait work saved at fire time for the frame-end drain. The
/// arriving player's identity is captured while the pawn is known to be
/// theirs, as a teleport's is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeamArriveResidual {
    pub index: u16,
    pub seam: EntityId,
    pub pawn: EntityId,
    pub player: PlayerId,
    /// `None` for a pawn nobody holds a seat for. A single player holds one.
    pub seat: Option<Seat>,
}

/// What came of the wait at a seam's door this frame, for its drain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeamDoorEvent {
    pub index: u16,
    /// Any but `arrive`.
    pub event: SeamEvent,
    /// The pawn of every player inside the seam, who are `on.activators`. None
    /// is there once it empties.
    pub activators: Vec<EntityId>,
}

/// Whether a reaction reads `on.seam`, which only a seam's events publish.
pub(crate) fn reaction_uses_seam(descriptor: &ReactionDescriptor) -> bool {
    match descriptor {
        ReactionDescriptor::Primitive(p) => p.target.as_deref() == Some("@seam"),
        ReactionDescriptor::Sequence(steps) => steps
            .iter()
            .any(|s| matches!(s.id, SequenceTarget::FiredSeam)),
        ReactionDescriptor::Progress(_) => false,
    }
}

/// What a seam event's binding rejects: exactly what a teleport event rejects,
/// with the teleporter token in place of the seam's.
fn invalid_scope(descriptor: &ReactionDescriptor) -> bool {
    fn invalid_args(args: &serde_json::Value) -> bool {
        ["@occupancy", "@rising", "@dt"]
            .iter()
            .any(|name| reads_dispatch_input(args, name))
            || matches!(
                args.get("audience").and_then(serde_json::Value::as_str),
                Some("@trigger" | "@player")
            )
    }
    if reaction_uses_event_player(descriptor) {
        return true;
    }
    match descriptor {
        ReactionDescriptor::Primitive(p) => {
            matches!(p.target.as_deref(), Some("@trigger" | "@teleporter")) || invalid_args(&p.args)
        }
        ReactionDescriptor::Sequence(steps) => {
            let mut waited = false;
            steps.iter().any(|step| {
                if matches!(step.id, SequenceTarget::Wait) {
                    waited = true;
                    return step
                        .args
                        .get("interruptible")
                        .and_then(serde_json::Value::as_bool)
                        == Some(true);
                }
                invalid_args(&step.args)
                    || matches!(
                        step.id,
                        SequenceTarget::FiredTrigger
                            | SequenceTarget::FiredTeleporter
                            | SequenceTarget::EventPlayer
                    )
                    || (waited
                        && matches!(
                            step.id,
                            SequenceTarget::Activators | SequenceTarget::FiredSeam
                        ))
            })
        }
        ReactionDescriptor::Progress(_) => false,
    }
}

impl SeamBindingTable {
    /// No seam is bound: the default table a level unload leaves.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    pub fn build(
        ctx: &ScriptCtx,
        diagnostics: MoverCommandDiagnostics,
        spawn_context: SpawnContext,
    ) -> Self {
        let mut table = Self {
            diagnostics,
            spawn_context,
            ..Self::default()
        };
        if !group_commands_apply_here(ctx) {
            return table;
        }
        let registry = ctx.registry.borrow();
        let data = ctx.data_registry.borrow();
        let slots = ctx.slot_table.borrow();
        let mut manifest_seen = HashSet::new();
        for (id, value) in registry.iter_with_kind(ComponentKind::Seam) {
            let ComponentValue::Seam(seam) = value else {
                continue;
            };
            let index = seam.index as usize;
            table
                .bindings
                .resize_with(table.bindings.len().max(index + 1), Binding::default);
            table.bindings[index].entity = Some(id);
            let mut names: Vec<(SeamEvent, &str)> = SeamEvent::ALL
                .into_iter()
                .map(|event| (event, seam.reactions.named_for(event)))
                .filter(|(_, name)| !name.is_empty())
                .collect();
            for binding in data.seam_events().iter().filter(|event| event.seam == id) {
                let event = binding.event;
                for name in &binding.fire {
                    if manifest_seen.insert((id, event, name.as_str())) {
                        names.push((event, name));
                    } else {
                        log::warn!(
                            "[Seam] duplicate `{}` binding for {id:?} reaction `{name}`; binding once",
                            event.name()
                        );
                    }
                }
            }
            for (event, name) in names {
                let mut found = false;
                for (ordinal, reaction) in
                    data.reactions.iter().filter(|r| r.name == name).enumerate()
                {
                    found = true;
                    if invalid_scope(&reaction.descriptor) {
                        log::warn!(
                            "[Seam] reaction `{name}` reads an input a seam's `{}` does not publish or retains a token after wait; not binding",
                            event.name()
                        );
                        continue;
                    }
                    let binding = &mut table.bindings[index].events[event as usize];
                    partition_direct_reaction(
                        reaction,
                        ordinal,
                        BindSite::Seam,
                        &data,
                        &slots,
                        Some(ctx),
                        &mut binding.commands,
                        &mut binding.residual,
                    );
                }
                if !found {
                    log::warn!(
                        "[Seam] `{}` event on {id:?} names missing reaction `{name}`; skipping",
                        event.name()
                    );
                }
            }
        }
        for event in data.seam_events() {
            if registry.get_component::<SeamComponent>(event.seam).is_err() {
                log::warn!(
                    "[Seam] member binding target {:?} is not a live level seam; skipping",
                    event.seam
                );
            }
        }
        table.scope = Some(RefCell::new(DispatchScope::script(ctx.clone(), &[])));
        table
    }

    /// Call once per arriving pawn, inside the first authoritative tick after
    /// its spawn. Bound commands run now, but a seam `arm`/`disarm` they issue
    /// only enqueues a mutation that applies at the start of the next tick;
    /// every other command applies in-tick. The destination seam's armed state
    /// does not gate its `arrive`. Host and single player only.
    pub fn execute(
        &self,
        ctx: &ScriptCtx,
        index: u16,
        pawn: EntityId,
        player: PlayerId,
    ) -> Option<SeamArriveResidual> {
        if !group_commands_apply_here(ctx) {
            return None;
        }
        if !ctx.registry.borrow().exists(pawn) {
            return None;
        }
        let fire = TriggerFireContext {
            activator: Some(pawn),
            ..TriggerFireContext::default()
        };
        let (entity, binding) = self.run_commands(ctx, index, SeamEvent::Arrive, fire)?;
        let seat = ctx.registry.borrow().seat_for_pawn(pawn);
        (!binding.residual.is_empty()).then_some(SeamArriveResidual {
            index,
            seam: entity,
            pawn,
            player,
            seat,
        })
    }

    /// Run what `event` of the seam `index` does to the level. `None`, doing
    /// nothing, for a seam that no longer stands.
    fn run_commands(
        &self,
        ctx: &ScriptCtx,
        index: u16,
        event: SeamEvent,
        fire: TriggerFireContext,
    ) -> Option<(EntityId, &EventBinding)> {
        let binding = self.bindings.get(index as usize)?;
        let entity = binding.entity?;
        let mut scope = self.scope.as_ref()?.borrow_mut();
        let mut registry = ctx.registry.borrow_mut();
        registry.get_component::<SeamComponent>(entity).ok()?;
        let fire = TriggerFireContext {
            fired_seam: Some(entity),
            ..fire
        };
        let binding = &binding.events[event as usize];
        for command in &binding.commands {
            command.execute_with_script_ctx(
                &mut registry,
                ctx,
                &mut scope,
                &self.diagnostics,
                &self.spawn_context,
                &fire,
            );
        }
        Some((entity, binding))
    }
}

/// Present `steps` in the fire context of `seam`, for `players`.
fn present(
    steps: &[PrepartitionedReactionStep],
    seam: EntityId,
    players: Vec<Option<Seat>>,
    registries: ResidualRegistries<'_>,
    ctx: &ScriptCtx,
) -> Vec<(String, FireOrigin)> {
    let previous = ctx
        .system_commands
        .replace_fire_context(SystemCommandFireContext {
            source: format!("seam:{seam:?}"),
            origin: FireOrigin::HostOnly(FireSubject::Seam { players, seam }),
            ..SystemCommandFireContext::default()
        });
    let follow_ups = fire_prepartitioned_reactions_with_sequences(
        steps,
        registries.sequence,
        registries.reaction,
        registries.system,
        ctx,
        ResidualOrigin::TriggerBinding,
    );
    ctx.system_commands.replace_fire_context(previous);
    follow_ups
}

/// Drain the saved presentation/wait work at frame end. The direct commands
/// already ran in-tick, so their next-tick writes cannot be delayed by catch-up.
pub fn drain_seam_residuals(
    residuals: &[SeamArriveResidual],
    bindings: &SeamBindingTable,
    scheduler: &ReactionScheduler,
    registries: ResidualRegistries<'_>,
    ctx: &ScriptCtx,
    follow_ups: &mut Vec<(String, FireOrigin)>,
) {
    if !group_commands_apply_here(ctx) {
        return;
    }
    for residual in residuals {
        let Some(binding) = bindings.bindings.get(residual.index as usize) else {
            continue;
        };
        if binding.entity != Some(residual.seam) {
            continue;
        }
        // A seated player who left before the drain has nobody to present to;
        // skip rather than let the default recipient route to the host screen.
        if residual.seat.is_some()
            && ctx.registry.borrow().seat_for_pawn(residual.pawn) != residual.seat
        {
            continue;
        }
        let _origin = scheduler.begin_origin(residual.seam, residual.player, false);
        follow_ups.extend(present(
            &binding.events[SeamEvent::Arrive as usize].residual,
            residual.seam,
            vec![residual.seat],
            registries,
            ctx,
        ));
    }
}

/// Run each door event whole, in the order the evaluation told them. No tick
/// runs again before a swap, so a `ready` reaches the frame that is the last
/// drawn of its level.
///
/// The event is a seam's and not one player's, so a `wait` in it lands whoever
/// has left since.
pub fn drain_seam_door_events(
    events: &[SeamDoorEvent],
    bindings: &SeamBindingTable,
    registries: ResidualRegistries<'_>,
    ctx: &ScriptCtx,
    follow_ups: &mut Vec<(String, FireOrigin)>,
) {
    if !group_commands_apply_here(ctx) {
        return;
    }
    for door in events {
        let fire = TriggerFireContext {
            seam_players: door.activators.clone(),
            ..TriggerFireContext::default()
        };
        let Some((seam, binding)) = bindings.run_commands(ctx, door.index, door.event, fire) else {
            continue;
        };
        let players = {
            let registry = ctx.registry.borrow();
            let pawns = door.activators.iter();
            pawns.map(|&pawn| registry.seat_for_pawn(pawn)).collect()
        };
        follow_ups.extend(present(&binding.residual, seam, players, registries, ctx));
    }
}

#[cfg(test)]
mod tests;
