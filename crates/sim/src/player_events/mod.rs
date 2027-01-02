//! Host-only player events (`players().on`): per-player state edges, evaluated
//! once per authoritative tick after the tick settles, and the discrete
//! sources, applied before that evaluation: `assistReceived` / `assistGiven`
//! from the tick's assist completions, `pickedUp` from its takes, `shotFired`
//! from its shots, `transacted` and `refused` from its sales, and `requested`
//! from what its players asked for.
//! See: context/lib/scripting.md §12 (Player events, Assist)

mod ask_sources;
#[cfg(test)]
mod assist_ordering_tests;
mod assist_sources;
#[cfg(test)]
mod assist_sources_tests;
#[cfg(test)]
mod attack_mode_slot_tests;
mod evaluate;
mod install;
#[cfg(test)]
pub(crate) mod life_state_ordering_tests;
mod play_sources;
#[cfg(test)]
mod play_sources_tests;
mod sale_sources;
#[cfg(test)]
mod semantics_tests;
#[cfg(test)]
mod swim_slot_tests;
#[cfg(test)]
pub(crate) mod tests;
mod validate;
#[cfg(test)]
pub(crate) use validate::player_event_refuses;
pub use validate::{
    reachable_machine_local_reactions, reachable_machine_local_reactions_from_residual,
};
#[cfg(test)]
mod validation_tests;

use std::cell::RefCell;

use postretro_entities::{EntityId, PlayerKey, ScriptCtx, WeaponEmission};
use postretro_foundation::{BoundProgram, IrNode};
use postretro_scripting_core::data_descriptors::{PlayerEventEdge, PlayerEventSource};
use postretro_scripting_core::ir_player_scope::PlayerConditionScope;
use postretro_scripting_core::ir_scopes::DispatchScope;
use postretro_scripting_core::reaction_dispatch::PrepartitionedReactionStep;

use crate::mover_commands::MoverCommandDiagnostics;
use crate::sim::TickEvents;
use crate::sim::assist::AssistCompletion;
use crate::sim::touch::ItemTaken;
use crate::spawner::SpawnContext;
use crate::trigger_commands::{BoundTriggerCommand, TriggerFireContext};

/// What happened in one tick that a discrete source fires on.
#[derive(Debug, Clone, Copy, Default)]
pub struct TickOccurrences<'a> {
    pub assist_completions: &'a [AssistCompletion],
    pub items_taken: &'a [ItemTaken],
    /// The tick's weapon events, its players' shots among them.
    pub weapon: &'a [WeaponEmission],
}

impl<'a> From<&'a TickEvents> for TickOccurrences<'a> {
    fn from(events: &'a TickEvents) -> Self {
        Self {
            assist_completions: &events.assist_completions,
            items_taken: &events.items_taken,
            weapon: &events.weapon,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlayerEventResidualHandle(usize);

/// Frame-end work one player-event fire leaves for the app drain, in fire
/// order. `player` is the internal target the fire's presentation routes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerEventResidual {
    pub handle: PlayerEventResidualHandle,
    pub player: PlayerKey,
    pub pawn: EntityId,
}

struct BoundPlayerEvent {
    /// The entry's provenance, for diagnostics.
    source: PlayerEventSource,
    trigger: BoundTrigger,
    commands: Vec<BoundTriggerCommand>,
    residual: Option<PlayerEventResidualHandle>,
}

/// What a bound player event fires on.
enum BoundTrigger {
    /// `becomes` / `ceases`: fired by the per-tick snapshot evaluation.
    Edge {
        /// Content key, with `edge`, for carrying edge memory across a
        /// recompose.
        condition: IrNode,
        edge: PlayerEventEdge,
        program: BoundProgram<PlayerConditionScope>,
        /// The per-player scope inputs the condition reads.
        inputs: Vec<usize>,
        /// The condition's last value for every player observed last tick,
        /// in player order. An absent player counts as false.
        memory: Vec<(PlayerKey, bool)>,
    },
    /// `assistReceived()`: fired per applied completion on its target.
    AssistReceived,
    /// `assistGiven()`: fired per applied completion on its helper.
    AssistGiven,
    /// `pickedUp(item?)`: fired per take, for the taker.
    PickedUp { item: Option<String> },
    /// `shotFired(weapon?)`: fired per shot or swing, for who made it.
    ShotFired { weapon: Option<String> },
    /// `transacted(transaction?)`: fired per sale, for who paid.
    Transacted { transaction: Option<String> },
    /// `refused(what?)`: fired per try that sold nothing, for who tried.
    Refused {
        transaction: Option<String>,
        item: Option<String>,
    },
    /// `requested(request, { when? })`: fired as the ask is handled, for who
    /// asked.
    Requested {
        request: String,
        when: Option<BoundWhen>,
    },
}

/// A Bool over one player, read when something happens to them.
struct BoundWhen {
    program: BoundProgram<PlayerConditionScope>,
    /// The per-player scope inputs it reads.
    inputs: Vec<usize>,
}

/// The installed player events of one level, with their edge memory.
#[derive(Default)]
pub struct PlayerEventTable {
    events: Vec<BoundPlayerEvent>,
    scope: Option<PlayerConditionScope>,
    /// Fire-list programs bind once and share this scope, reseeded per fire.
    dispatch_scope: Option<RefCell<DispatchScope>>,
    residuals: Vec<Vec<PrepartitionedReactionStep>>,
    command_diagnostics: MoverCommandDiagnostics,
    spawn_context: SpawnContext,
    scratch: evaluate::Scratch,
}

impl std::fmt::Debug for PlayerEventTable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PlayerEventTable")
            .field(
                "events",
                &self
                    .events
                    .iter()
                    .map(|event| event.source.to_string())
                    .collect::<Vec<_>>(),
            )
            .field("residuals", &self.residuals)
            .finish()
    }
}

impl PlayerEventTable {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Edge-memory entries across every event: one per observed player.
    #[cfg(test)]
    pub(crate) fn edge_memory_len(&self) -> usize {
        self.events
            .iter()
            .map(|event| match &event.trigger {
                BoundTrigger::Edge { memory, .. } => memory.len(),
                _ => 0,
            })
            .sum()
    }

    /// The frame-end steps a residual handle names.
    pub fn residual(
        &self,
        handle: PlayerEventResidualHandle,
    ) -> Option<&[PrepartitionedReactionStep]> {
        self.residuals.get(handle.0).map(Vec::as_slice)
    }

    /// Apply this tick's assist completions, takes, shots and sales, then answer
    /// what its players asked for, then evaluate every condition against the
    /// settled tick, then apply every edge fire's in-tick commands and the sales
    /// those made, then the sales that the last tick's reactions to a sale made,
    /// appending frame-end residuals to `residuals` in that order. Asks are
    /// answered where the level has no player event too.
    ///
    /// Discrete sources apply before the snapshot, so this tick's conditions
    /// see their writes; no edge fire's writes are visible to this tick's
    /// evaluation. With none this is the edge pass alone.
    pub fn run_tick(
        &mut self,
        script_ctx: &ScriptCtx,
        tick: TickOccurrences<'_>,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let mut heard = Vec::new();
        let carried = script_ctx.sales.borrow_mut().take_carried();
        if self.events.is_empty() {
            self.answer_asks(script_ctx, &mut heard, residuals);
            let mut sales = script_ctx.sales.borrow_mut();
            sales.take_attempts();
            sales.take_put_off();
            return;
        }
        self.apply_assist_completions(script_ctx, tick.assist_completions, residuals);
        self.apply_takes_and_shots(script_ctx, &tick, residuals);
        // What the tick's triggers sold is heard before the first ask.
        self.report_sales(script_ctx, &mut heard, residuals);
        self.answer_asks(script_ctx, &mut heard, residuals);
        {
            let registry = script_ctx.registry.borrow();
            let slot_table = script_ctx.slot_table.borrow();
            self.evaluate(&registry, &slot_table);
        }
        self.apply(script_ctx, residuals);
        self.report_sales(script_ctx, &mut heard, residuals);
        self.report_carried(script_ctx, carried, &heard, residuals);
    }

    fn apply(&self, script_ctx: &ScriptCtx, residuals: &mut Vec<PlayerEventResidual>) {
        let Some(dispatch_scope) = self.dispatch_scope.as_ref() else {
            return;
        };
        let mut dispatch_scope = dispatch_scope.borrow_mut();
        let mut registry = script_ctx.registry.borrow_mut();
        for fire in &self.scratch.fires {
            self.fire_event(
                fire.event,
                fire.player,
                fire.pawn,
                script_ctx,
                &mut registry,
                &mut dispatch_scope,
                residuals,
            );
        }
    }

    /// Run one event's in-tick commands with `on.player` bound to `pawn`,
    /// and queue its frame-end residual for `player`.
    #[allow(clippy::too_many_arguments)]
    fn fire_event(
        &self,
        event: usize,
        player: PlayerKey,
        pawn: EntityId,
        script_ctx: &ScriptCtx,
        registry: &mut postretro_entities::EntityRegistry,
        dispatch_scope: &mut DispatchScope,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let event = &self.events[event];
        let fire_context = TriggerFireContext {
            event_player: Some(pawn),
            ..TriggerFireContext::default()
        };
        for command in &event.commands {
            command.execute_with_script_ctx(
                registry,
                script_ctx,
                dispatch_scope,
                &self.command_diagnostics,
                &self.spawn_context,
                &fire_context,
            );
        }
        if let Some(handle) = event.residual {
            residuals.push(PlayerEventResidual {
                handle,
                player,
                pawn,
            });
        }
    }
}
