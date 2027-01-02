//! Trigger volumes, level seams, pre-drop mode selection, and world item touch.
//! See: context/lib/entity_model.md §7e · context/lib/items.md §5

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor};

#[cfg(test)]
use super::super::TriggerCommandFire;
use super::super::hold::{HeldTick, TickStep};
use super::super::touch::{Look, Looks, TouchInputs, TouchPresses, TouchSystem, TouchTickEvents};
use super::super::{RemotePawnCommand, SimCommand, TriggerTickContext, player_life, weapon_stage};
use crate::collision::moving::CombinedCollisionWorld;
use crate::item_taken::ItemPointTable;
use crate::seam_stage::SeamCapsule;
use crate::trigger_bindings::TriggerResidualHandle;
use crate::trigger_commands::TriggerFireContext;
#[cfg(test)]
use crate::trigger_system::TriggerEvent;
use crate::trigger_system::{AuthoritativePlayer, PlayerId, a_trigger_answers_use};

pub(super) struct TriggersAndTouchInputs<'a, 'b> {
    pub(super) remote_present: &'a [(u64, EntityId)],
    pub(super) remote_pawn_commands: &'a mut Cow<'b, [RemotePawnCommand]>,
    pub(super) remote_player_aims: &'a HashMap<EntityId, Look>,
    pub(super) local_aim: Look,
    pub(super) command: &'a SimCommand,
    pub(super) touch_system: &'a mut TouchSystem,
    pub(super) descriptors: &'a [EntityTypeDescriptor],
    pub(super) presses: &'a TouchPresses,
    pub(super) trigger_context: Option<TriggerTickContext<'a>>,
    pub(super) hold: HeldTick,
    pub(super) tick_dt: f32,
}

pub(super) struct TriggersAndTouchOutput {
    pub(super) players: Vec<AuthoritativePlayer>,
    pub(super) trigger_stage_pawns: player_life::TriggerStagePawns,
    pub(super) trigger_residuals: Vec<(TriggerResidualHandle, EntityId, PlayerId, Vec<PlayerId>)>,
    pub(super) trigger_exit_fires: Vec<(EntityId, PlayerId)>,
    pub(super) seam_residuals: Vec<crate::seam_system::SeamArriveResidual>,
    pub(super) local_activation: crate::weapon::execution::ActivationCommand,
    /// `Some` when the pre-drop pass owned the local selection; the inner is its
    /// cue.
    pub(super) drop_tick_selection: Option<Option<crate::emission::WeaponEmission>>,
    pub(super) touch_events: TouchTickEvents,
    pub(super) item_taken_residuals: Vec<crate::item_taken::ItemTakenResidual>,
    #[cfg(test)]
    pub(super) trigger_fires: Vec<TriggerEvent>,
    #[cfg(test)]
    pub(super) trigger_command_fires: Vec<TriggerCommandFire>,
}

pub(super) fn run_triggers_and_touch_stage(
    registry: &Rc<RefCell<EntityRegistry>>,
    combined_collision: &CombinedCollisionWorld<'_>,
    inputs: TriggersAndTouchInputs<'_, '_>,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) -> TriggersAndTouchOutput {
    let TriggersAndTouchInputs {
        remote_present,
        remote_pawn_commands,
        remote_player_aims,
        local_aim,
        command,
        touch_system,
        descriptors,
        presses,
        mut trigger_context,
        hold,
        tick_dt,
    } = inputs;

    // Presence is every owned remote pawn, not only those with a command this
    // tick: a joiner's pawn presses plates and collects pickups from spawn, while
    // movement above stays command-gated and holds its pose.
    let mut players: Vec<AuthoritativePlayer> = remote_present
        .iter()
        .map(|&(owner_client_id, pawn)| AuthoritativePlayer {
            id: PlayerId::Remote(owner_client_id),
            pawn,
        })
        .collect();
    debug_assert!(
        remote_pawn_commands
            .iter()
            .all(|remote| remote_present.contains(&(remote.owner_client_id, remote.pawn))),
        "every commanded remote pawn must be in the present roster"
    );
    let local_player = {
        let registry = registry.borrow();
        registry.local_player_movement_pawn()
    };
    // A defence for owned pawns with no seat, which only fixtures make: the
    // registry cannot see ownership. It keeps presence from listing such a pawn
    // twice; it does not keep host input off it.
    if let Some(pawn) = local_player
        && !players.iter().any(|player| player.pawn == pawn)
    {
        players.push(AuthoritativePlayer {
            id: PlayerId::Local(pawn),
            pawn,
        });
    }

    let mut trigger_residuals = Vec::new();
    let mut trigger_exit_fires: Vec<(EntityId, PlayerId)> = Vec::new();
    #[cfg(test)]
    let mut trigger_fires = Vec::new();
    #[cfg(test)]
    let mut trigger_command_fires = Vec::new();
    let stage_capabilities =
        player_life::TriggerStageCapabilities::capture(&registry.borrow(), &players);
    let mut trigger_stage_pawns = stage_capabilities.stage_pawns();
    // Seams activate after triggers, against the same capture, once the
    // trigger stage's registry borrow ends: an `arrive` reaction writes it. Who
    // is inside one is settled before any trigger fires.
    let mut seam_context = trigger_context
        .as_mut()
        .and_then(|context| context.seams.take());
    if let Some(seams) = seam_context.as_mut() {
        seams.stage.settle(&mut registry.borrow_mut(), &players);
    }
    let item_points = trigger_context
        .as_ref()
        .and_then(|context| context.item_points);
    let script_ctx = trigger_context
        .as_ref()
        .and_then(|context| context.script_ctx.clone());
    let touch_inputs = TouchInputs {
        collision_world: combined_collision,
        descriptors,
        players: &players,
        presses,
        capabilities: &stage_capabilities,
        looks: Looks {
            local: local_player.map(|pawn| (pawn, local_aim)),
            remote: remote_player_aims,
        },
        scripts: script_ctx.as_ref(),
        spawns: item_points.map(ItemPointTable::spawn_context),
        tick_dt,
    };
    let trigger_bridge = trigger_context
        .as_ref()
        .filter(|_| hold.runs(TickStep::Triggers))
        .map(|context| context.bridge);
    touch_system.choose(
        &mut registry.borrow_mut(),
        touch_inputs,
        |registry, player, capsule| {
            let &(pawn, center, radius, half_height) = capsule;
            let triggers = stage_capabilities.permits_use(player)
                && trigger_bridge.is_some_and(|bridge| {
                    a_trigger_answers_use(registry, bridge, capsule, tick_dt)
                });
            triggers
                || (stage_capabilities.permits_seam_use(player)
                    && seam_context.as_ref().is_some_and(|seams| {
                        let capsule = SeamCapsule {
                            center,
                            radius,
                            half_height,
                        };
                        seams.stage.answers_use(registry, pawn, capsule)
                    }))
        },
    );
    // A press that is for an item works nothing else, whoever gets the item.
    let use_edges: HashMap<PlayerId, bool> = trigger_context
        .iter()
        .flat_map(|context| context.use_edges)
        .filter(|&(&player, _)| !touch_system.takes_use(player))
        .map(|(&player, &pressed)| (player, pressed))
        .collect();
    if let Some(trigger_context) = trigger_context.filter(|_| hold.runs(TickStep::Triggers)) {
        let canonical_player_pawns = &stage_capabilities.pawns;
        let alive_players = &stage_capabilities.occupants;
        let mut registry = registry.borrow_mut();
        let bound_edges = trigger_context.bindings.bound_edges();
        if let Some(script_ctx) = trigger_context.script_ctx.as_ref() {
            let dispatch_inputs = crate::trigger_system::TriggerDispatchInputs {
                alive_players,
                bound_edges,
            };
            let _report = trigger_context
                .system
                .run_authoritative_tick_with_capabilities(
                    &mut registry,
                    trigger_context.bridge,
                    crate::trigger_system::TriggerTickInputs {
                        players: &players,
                        use_pressed: &use_edges,
                        tick_dt,
                    },
                    dispatch_inputs,
                    &stage_capabilities,
                    |event, occupancy, occupants, registry| {
                        let fire_context =
                            trigger_fire_context(event, occupancy, canonical_player_pawns);
                        let execution = trigger_context.bindings.execute_evaluating_impacts(
                            event.fire.trigger,
                            event.edge,
                            registry,
                            script_ctx,
                            &fire_context,
                            on_impact,
                        );
                        #[cfg(test)]
                        {
                            trigger_fires.push(event.clone());
                            trigger_command_fires.push(TriggerCommandFire {
                                event: event.clone(),
                                commands: execution.commands.clone(),
                            });
                        }
                        if let Some(handle) = execution.residual() {
                            // Carry the firing origin beside the handle so the
                            // frame-end drain keys each enrolled instance to its
                            // activator; one handle fired by two players yields two
                            // origins, not one collapsed instance.
                            trigger_residuals.push((
                                handle,
                                event.fire.trigger,
                                event.fire.player,
                                occupants.to_vec(),
                            ));
                        }
                        if event.edge == crate::trigger_system::TriggerEventEdge::Exit {
                            trigger_exit_fires.push((event.fire.trigger, event.fire.player));
                        }
                    },
                );
        } else {
            // Literal fixtures only. This borrow spans command application, so
            // a bound `grantLayer` panics here when the registry's layer
            // parameters read this same slot table (an expression capacity).
            // Narrowing it means threading the `RefCell` into bound-command
            // execution; the script-context path borrows per write.
            let mut slot_table = trigger_context.slot_table.borrow_mut();
            let dispatch_inputs = crate::trigger_system::TriggerDispatchInputs {
                alive_players,
                bound_edges,
            };
            let _report = trigger_context
                .system
                .run_authoritative_tick_with_capabilities(
                    &mut registry,
                    trigger_context.bridge,
                    crate::trigger_system::TriggerTickInputs {
                        players: &players,
                        use_pressed: &use_edges,
                        tick_dt,
                    },
                    dispatch_inputs,
                    &stage_capabilities,
                    |event, _occupancy, occupants, registry| {
                        let fire_context = TriggerFireContext::default();
                        let execution = trigger_context.bindings.execute(
                            event.fire.trigger,
                            event.edge,
                            registry,
                            &mut slot_table,
                            &fire_context,
                        );
                        #[cfg(test)]
                        {
                            trigger_fires.push(event.clone());
                            trigger_command_fires.push(TriggerCommandFire {
                                event: event.clone(),
                                commands: execution.commands.clone(),
                            });
                        }
                        if let Some(handle) = execution.residual() {
                            // Carry the firing origin beside the handle so the
                            // frame-end drain keys each enrolled instance to its
                            // activator; one handle fired by two players yields two
                            // origins, not one collapsed instance.
                            trigger_residuals.push((
                                handle,
                                event.fire.trigger,
                                event.fire.player,
                                occupants.to_vec(),
                            ));
                        }
                        if event.edge == crate::trigger_system::TriggerEventEdge::Exit {
                            trigger_exit_fires.push((event.fire.trigger, event.fire.player));
                        }
                    },
                );
        }
        // Who is inside each volume, from the same capture the stage counted
        // with: a player killed later this tick still occupies for it, and
        // leaves on the next.
        trigger_stage_pawns.occupied_volumes = trigger_context
            .system
            .counted_volumes(&registry, &stage_capabilities);
    }
    let mut seam_residuals = Vec::new();
    if let Some(seams) = seam_context {
        // Arrivals spawned since the last tick fire `arrive` inside this one,
        // host-only, as teleport events fire inside theirs.
        if hold.runs(TickStep::SeamArrivals)
            && let Some(ctx) = script_ctx.as_ref()
        {
            for (index, pawn) in seams.stage.take_arrivals() {
                let player = players
                    .iter()
                    .find(|player| player.pawn == pawn)
                    .map_or(PlayerId::Local(pawn), |player| player.id);
                if let Some(residual) = seams.bindings.execute(ctx, index, pawn, player) {
                    seam_residuals.push(residual);
                }
            }
        }
        if hold.runs(TickStep::SeamActivations) {
            seams
                .stage
                .run_tick(&registry.borrow(), &stage_capabilities, &use_edges);
        }
    }
    // A selection pressed on a tick that drops or trades the weapon in hand
    // applies to that weapon, before the touch stage below releases it. That
    // pre-pass, when it runs, owns the tick's selection: the weapon stage gets
    // none.
    let mut local_activation = crate::weapon::execution::ActivationCommand {
        tick: command.input_tick,
        pawn: 0,
        real_command: true,
        input: command.activation,
        controller_starts: true,
        primary: command.fire_button,
        secondary: command.secondary_button,
        quick: command.quick_button,
    };
    let giving_up: BTreeSet<PlayerId> = players
        .iter()
        .map(|player| player.id)
        .filter(|&player| touch_system.may_give_up_weapon(presses, player))
        .collect();
    let drop_tick_selection = weapon_stage::apply_selections_before_drop(
        &mut registry.borrow_mut(),
        local_player.map(|pawn| (pawn, command.attack_mode_selector)),
        &mut local_activation,
        remote_pawn_commands,
        &giving_up,
        tick_dt,
    );
    let mut touch_events = touch_system
        .run_authoritative_tick_with_capabilities(&mut registry.borrow_mut(), touch_inputs);
    let mut item_taken_residuals = Vec::new();
    if let (Some(points), Some(ctx)) = (item_points, script_ctx.as_ref()) {
        let mut registry = registry.borrow_mut();
        for taken in &touch_events.taken {
            item_taken_residuals.extend(points.execute(&mut registry, ctx, taken, on_impact));
        }
    }
    if let Some(ctx) = script_ctx.as_ref() {
        let armed = ctx.sales.borrow_mut().take_armed();
        touch_events.repointed_pawns.extend(armed);
    }

    TriggersAndTouchOutput {
        players,
        trigger_stage_pawns,
        trigger_residuals,
        trigger_exit_fires,
        seam_residuals,
        local_activation,
        drop_tick_selection,
        touch_events,
        item_taken_residuals,
        #[cfg(test)]
        trigger_fires,
        #[cfg(test)]
        trigger_command_fires,
    }
}

pub(in crate::sim) fn trigger_fire_context(
    event: &crate::trigger_system::TriggerEvent,
    occupancy: usize,
    canonical_player_pawns: &BTreeMap<PlayerId, EntityId>,
) -> TriggerFireContext {
    let activator = match event.fire.player {
        PlayerId::Local(pawn) => Some(pawn),
        PlayerId::Remote(_) => canonical_player_pawns.get(&event.fire.player).copied(),
    };
    if activator.is_none() && matches!(event.fire.player, PlayerId::Remote(_)) {
        log::warn!(
            "[Trigger] remote activator {:?} is absent from this tick; @activators is empty",
            event.fire.player
        );
    }
    TriggerFireContext {
        fired_trigger: Some(event.fire.trigger),
        fired_teleporter: None,
        fired_seam: None,
        fired_item_spawn: None,
        activator,
        seam_players: Vec::new(),
        occupancy,
        event_player: None,
    }
}
