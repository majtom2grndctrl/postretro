//! What a take from an item point fires: its `on_taken`, then the reactions a
//! level script binds with `on("taken", …)`. The gives have landed by then.
//! See: context/lib/items.md §3 · context/lib/scripting.md §12 (Item events)

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, FireOrigin, FireSubject, ScriptCtx,
    SystemCommandFireContext,
};
use postretro_foundation::Seat;
use postretro_scripting_core::data_descriptors::SubjectToken;
use postretro_scripting_core::group_resolution::group_commands_apply_here;
use postretro_scripting_core::ir_scopes::DispatchScope;
use postretro_scripting_core::reaction_dispatch::{
    PrepartitionedReactionStep, ResidualOrigin, fire_prepartitioned_reactions_with_sequences,
};

use crate::mover_commands::MoverCommandDiagnostics;
use crate::residual_drain::ResidualRegistries;
use crate::scripting_systems::reaction_scheduler::ReactionScheduler;
use crate::sim::touch::ItemTaken;
use crate::spawner::SpawnContext;
use crate::subject_fire::reads_beyond_its_fire;
use crate::trigger_bindings::{BindSite, partition_direct_reaction};
use crate::trigger_commands::{BoundTriggerCommand, TriggerFireContext};
use crate::trigger_system::PlayerId;

#[derive(Default)]
struct Binding {
    commands: Vec<BoundTriggerCommand>,
    residual: Vec<PrepartitionedReactionStep>,
}

/// The level's item points, by entity, with what makes their items. Built at
/// install and recomposition.
#[derive(Default)]
pub struct ItemPointTable {
    bindings: BTreeMap<EntityId, Binding>,
    scope: Option<RefCell<DispatchScope>>,
    diagnostics: MoverCommandDiagnostics,
    spawn_context: SpawnContext,
}

/// Presentation and `wait` work of one take, for the frame-end drain. The
/// taker is named while the pawn is known to be theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemTakenResidual {
    pub point: EntityId,
    pub pawn: EntityId,
    pub player: PlayerId,
    /// `None` for a pawn nobody holds a seat for. A single player holds one.
    pub seat: Option<Seat>,
}

impl ItemPointTable {
    /// No point is bound: the default table a level unload leaves.
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// What the points make their items with.
    pub(crate) fn spawn_context(&self) -> &SpawnContext {
        &self.spawn_context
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
        for (id, value) in registry.iter_with_kind(ComponentKind::ItemSpawn) {
            let ComponentValue::ItemSpawn(point) = value else {
                continue;
            };
            let mut names: Vec<&str> = Vec::new();
            if !point.on_taken.is_empty() {
                names.push(&point.on_taken);
            }
            let mut bound_by_script = HashSet::new();
            let events = data.item_events().iter();
            for name in events
                .filter(|event| event.item_spawn == id)
                .flat_map(|event| &event.fire)
            {
                if bound_by_script.insert(name) {
                    names.push(name);
                } else {
                    log::warn!(
                        "[ItemSpawn] duplicate `taken` binding for {id:?} reaction `{name}`; binding once"
                    );
                }
            }
            let mut binding = Binding::default();
            for name in names {
                bind(ctx, id, name, &mut binding);
            }
            table.bindings.insert(id, binding);
        }
        for event in data.item_events() {
            if registry
                .get_component::<ItemSpawnComponent>(event.item_spawn)
                .is_err()
            {
                log::warn!(
                    "[ItemSpawn] member binding target {:?} is not a live item point; skipping",
                    event.item_spawn
                );
            }
        }
        table.scope = Some(RefCell::new(DispatchScope::script(ctx.clone(), &[])));
        table
    }

    /// Run what one take does to the level, in the tick it settled. A script
    /// impact is evaluated right after its damage applies. Host and single
    /// player only.
    pub(crate) fn execute(
        &self,
        registry: &mut EntityRegistry,
        ctx: &ScriptCtx,
        taken: &ItemTaken,
        on_impact: &mut dyn FnMut(&mut EntityRegistry),
    ) -> Option<ItemTakenResidual> {
        if !group_commands_apply_here(ctx) {
            return None;
        }
        let point = taken.point?;
        let binding = self.bindings.get(&point)?;
        let fire = TriggerFireContext {
            fired_item_spawn: Some(point),
            activator: Some(taken.pawn),
            ..TriggerFireContext::default()
        };
        let mut scope = self.scope.as_ref()?.borrow_mut();
        for command in &binding.commands {
            command.execute_with_script_ctx(
                registry,
                ctx,
                &mut scope,
                &self.diagnostics,
                &self.spawn_context,
                &fire,
            );
            if command.produces_impacts() {
                on_impact(registry);
            }
        }
        (!binding.residual.is_empty()).then(|| ItemTakenResidual {
            point,
            pawn: taken.pawn,
            player: taken.player,
            seat: registry.seat_for_pawn(taken.pawn),
        })
    }
}

fn bind(ctx: &ScriptCtx, point: EntityId, name: &str, binding: &mut Binding) {
    let data = ctx.data_registry.borrow();
    let slots = ctx.slot_table.borrow();
    let reactions = data.reactions.iter().filter(|r| r.name == name);
    let mut found = false;
    for (ordinal, reaction) in reactions.enumerate() {
        found = true;
        if reads_beyond_its_fire(&reaction.descriptor, SubjectToken::FiredItemSpawn) {
            log::warn!(
                "[ItemSpawn] reaction `{name}` reads an input a take does not publish or retains a token after wait; not binding"
            );
            continue;
        }
        partition_direct_reaction(
            reaction,
            ordinal,
            BindSite::ItemTaken,
            &data,
            &slots,
            Some(ctx),
            &mut binding.commands,
            &mut binding.residual,
        );
    }
    if !found {
        log::warn!("[ItemSpawn] `taken` on {point:?} names missing reaction `{name}`; skipping");
    }
}

/// Drain the saved presentation and `wait` work at frame end.
pub fn drain_item_taken_residuals(
    residuals: &[ItemTakenResidual],
    points: &ItemPointTable,
    scheduler: &ReactionScheduler,
    registries: ResidualRegistries<'_>,
    ctx: &ScriptCtx,
    follow_ups: &mut Vec<(String, FireOrigin)>,
) {
    if !group_commands_apply_here(ctx) {
        return;
    }
    for residual in residuals {
        let Some(binding) = points.bindings.get(&residual.point) else {
            continue;
        };
        // A seated player who left before the drain has nobody to present to;
        // skip rather than let the default recipient route to the host screen.
        if residual.seat.is_some()
            && ctx.registry.borrow().seat_for_pawn(residual.pawn) != residual.seat
        {
            continue;
        }
        let _origin = scheduler.begin_origin(residual.point, residual.player, false);
        let previous = ctx
            .system_commands
            .replace_fire_context(SystemCommandFireContext {
                source: format!("item:{:?}", residual.point),
                origin: FireOrigin::HostOnly(FireSubject::ItemTaken {
                    player: residual.seat,
                    item_spawn: residual.point,
                }),
                ..SystemCommandFireContext::default()
            });
        follow_ups.extend(fire_prepartitioned_reactions_with_sequences(
            &binding.residual,
            registries.sequence,
            registries.reaction,
            registries.system,
            ctx,
            ResidualOrigin::TriggerBinding,
        ));
        ctx.system_commands.replace_fire_context(previous);
    }
}
