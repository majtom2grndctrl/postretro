// The script drain: the frame's named events, residuals and landings, then the
// slot writes, crossings, options and per-owner save that read them.
// See: context/lib/scripting.md §5, §10

use postretro_entities::{EntityId, ScriptCtx};
use postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences;

use super::fixed_ticks::TickOutcome;
use super::named_drains;
use crate::netcode::frame_order;
use crate::{
    App, maybe_save_connected_client_per_owner_state, netcode, sound_events, trigger_system,
};

/// Dispatches everything the ticks and presentation raised, then takes the
/// commands those reactions enqueued in one batch.
pub(super) fn drain_events(
    app: &mut App,
    script_ctx: &ScriptCtx,
    outcome: &TickOutcome,
    mover_edges: Vec<sound_events::MoverEdge>,
) {
    // A mover edge's reactions may play `at: on.emitter`: the mover.
    // An edge with no point publishes no emitter, so such a reaction
    // is skipped, as the edge's own descriptor sound is dropped.
    let pending_mover_events: Vec<_> = mover_edges
        .into_iter()
        .filter_map(|edge| {
            let emitter = edge.reaction_emitter();
            let moment = outcome.moments.mover(edge.event);
            edge.address.map(|address| (address, emitter, moment))
        })
        .collect();
    if let Some(session) = app.session.as_ref() {
        let mut pending_trigger_follow_ups = named_drains::drain_frame_named_events(
            named_drains::NamedFrameEvents {
                movement: &outcome.movement_events,
                ai: &outcome.ai_events,
                observer: &app.observer_weapon_cues,
                weapon: &outcome.weapon_script_events,
                movers: &pending_mover_events,
                deaths: &outcome.death_events,
                moments: &outcome.moments,
            },
            &session.scripting,
            script_ctx,
        );
        postretro_sim::residual_drain::drain_frame_residuals(
            &outcome.trigger_residuals,
            &app.trigger_bindings,
            &session.trigger_system,
            &outcome.player_event_residuals,
            &app.player_events,
            &session.scripting.scheduler,
            postretro_sim::residual_drain::ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            script_ctx,
            &mut pending_trigger_follow_ups,
            |player, registry| match player {
                trigger_system::PlayerId::Local(pawn) => registry.seat_for_pawn(pawn),
                trigger_system::PlayerId::Remote(client_id) => session
                    .seat_table
                    .as_ref()
                    .and_then(|seats| seats.seat_for_client(client_id)),
            },
        );
        postretro_sim::teleporter_system::drain_teleport_residuals(
            &outcome.teleport_residuals,
            &app.teleporter_bindings,
            &session.scripting.scheduler,
            postretro_sim::residual_drain::ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            script_ctx,
            &mut pending_trigger_follow_ups,
        );
        postretro_sim::seam_system::drain_seam_residuals(
            &outcome.seam_residuals,
            &app.seam_bindings,
            &session.scripting.scheduler,
            postretro_sim::residual_drain::ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            script_ctx,
            &mut pending_trigger_follow_ups,
        );
        postretro_sim::item_taken::drain_item_taken_residuals(
            &outcome.item_taken_residuals,
            &app.item_points,
            &session.scripting.scheduler,
            postretro_sim::residual_drain::ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            script_ctx,
            &mut pending_trigger_follow_ups,
        );
        postretro_sim::seam_system::drain_seam_door_events(
            &outcome.seam_door_events,
            &app.seam_bindings,
            postretro_sim::residual_drain::ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            script_ctx,
            &mut pending_trigger_follow_ups,
        );
        if !pending_trigger_follow_ups.is_empty() {
            // Direct residual work has already been partitioned and
            // run above. Follow-up names advance by bounded FIFO
            // hops so authored onComplete order is never flattened.
            dispatch_deferred_named_events_with_sequences(
                pending_trigger_follow_ups,
                &script_ctx.data_registry.borrow(),
                &session.scripting.sequence_registry,
                &session.scripting.reaction_registry,
                &session.scripting.system_registry,
                script_ctx,
            );
        }
        crate::weapon_actions::run_clip_marks(
            app.presentation.weapon_actions.view_emits(),
            postretro_sim::residual_drain::ResidualRegistries {
                sequence: &session.scripting.sequence_registry,
                reaction: &session.scripting.reaction_registry,
                system: &session.scripting.system_registry,
            },
            script_ctx,
        );
        // Resume timed-reaction landings AFTER the trigger follow-up
        // dispatch and OUTSIDE any origin guard: a resumed tail runs
        // where a trigger residual runs, but each landing gets its own
        // deferred-dispatch call so a `fire`-seeded child's depth is
        // attributable per instance. The scheduler owns its tails as
        // `Vec<SequenceStep>` and never mints a `TriggerResidualHandle`,
        // so this never resolves through `app.trigger_bindings`. The
        // drain takes each batch out of the queue before resuming it, so
        // nothing borrows the queue across the block — no need to move it
        // onto `App`.
        //
        // Before draining, drop any interruptible instance whose keyed
        // trigger left the level mid-wait: `paired_enters` retains only
        // live triggers, so a surviving parked interruptible instance
        // absent from it has no Exit to ever cancel on and must not land
        // uncancelled.
        session
            .scripting
            .scheduler
            .drop_orphaned_interruptible_instances(session.trigger_system.paired_enters());
        // A client's `levelLoad` tails land on the host timeline: the host's
        // fixed ticks this level, read from the newest snapshot's level tick
        // plus the local time since it arrived and half the RTT. The level
        // clock counts from this client's reveal, so beside that reading it
        // tells the scheduler which host tick this client joined at.
        if let Some(netcode::NetEndpoint::Client {
            replication,
            time_sync,
            ..
        }) = session.net_endpoint.as_ref()
        {
            let local_time = script_ctx.presentation_script_time.get();
            session.scripting.scheduler.advance_host_clock(
                replication.host_level_tick(local_time, time_sync.rtt_micros()),
                local_time,
            );
        }
        session.scripting.scheduler.drain_landings_resolving_seats(
            &script_ctx.data_registry.borrow(),
            &session.scripting.sequence_registry,
            &session.scripting.reaction_registry,
            &session.scripting.system_registry,
            script_ctx,
            &|player, registry| match player {
                trigger_system::PlayerId::Local(pawn) => registry.seat_for_pawn(pawn),
                trigger_system::PlayerId::Remote(client_id) => session
                    .seat_table
                    .as_ref()
                    .and_then(|seats| seats.seat_for_client(client_id)),
            },
        );
    }

    // System-reaction command drain — runs AFTER every post-tick
    // event drain so commands enqueued by movement/AI/weapon/death
    // reactions (and, later, crossing watchers) are taken in one
    // batch. The typed queue keeps audio/input/UI services out of
    // the scripting surface; the dispatcher routes each command to
    // its subsystem consumer. See: scripting.md §10.4.
    // NOTE: a SECOND drain runs later this frame, after the state
    // crossings fire (see `settle_slots`), so
    // crossing-enqueued commands land this frame, not the next.
    app.dispatch_system_commands();
}

/// Writes the engine-owned slots, detects this frame's state crossings and
/// lands what they enqueue, then applies options and the per-owner save.
/// Returns the weapon the HUD sampled, whose reload feedback clears at frame end.
pub(super) fn settle_slots(
    app: &mut App,
    script_ctx: &ScriptCtx,
    engine_frame: u64,
    applied: frame_order::SnapshotsApplied,
    options_menu_was_open: bool,
    frame_dt: f32,
) -> Option<EntityId> {
    // Player HUD state: republish engine-owned health/ammo/reload slots
    // after game logic settles and before crossing detection / UI
    // snapshot construction, so same-frame consumers see the
    // settled pawn and weapon state. In-tick impact evaluation has
    // already published health at each fire seam. See:
    // context/lib/scripting.md §5.
    //
    // A connected client skips host-authoritative HUD slot writes
    // (health, ammo, reload): those values arrive through state-slot
    // apply. It still publishes `player.lifeState` locally from its own
    // pawn, and samples a materialized local weapon so reload-feedback
    // acknowledgement cannot accumulate. A missing local weapon is a
    // safe no-op.
    app.settle_press_prompts();
    let is_connected_client = app.is_connected_client();
    let client_life_state_name = app.session.as_ref().and_then(|session| {
        let netcode::NetEndpoint::Client {
            life_state_tables, ..
        } = session.net_endpoint.as_ref()?
        else {
            return None;
        };
        let registry = script_ctx.registry.borrow();
        let pawn = registry.local_player_pawn()?;
        let movement = registry
            .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
            .ok()?;
        Some(life_state_tables.name(movement).to_owned())
    });
    let hud_sampled_weapon = if let Some(session) = app.session.as_mut() {
        session
            .scripting
            .player_hud_state
            .set_charge_presentation_suppression(app.client_weapon.suppressed);
        session
            .scripting
            .player_hud_state
            .tick_for_role_and_report_sampled_weapon(
                is_connected_client,
                client_life_state_name.as_deref(),
            )
    } else {
        None
    };
    // Flash-decay state writes the engine-owned `screen.flash`
    // surface at the same game-logic stage as the HUD publisher, so
    // the UI snapshot freezes this frame's flash color. Runs
    // after the first command drain so a flash started this frame
    // publishes immediately; the crossing drain below may start
    // another, decayed starting next frame.
    if let Some(session) = app.session.as_mut() {
        session.scripting.flash_decay.tick(frame_dt);
        // Vignette- and shake-decay drivers (SE) write the engine-owned
        // `screen.vignette` and `screen.shake` surfaces at the same
        // game-logic stage as `flash_decay.tick`, so the UI snapshot
        // freezes this frame's vignette color and shake offset.
        // Delta-driven from `frame_dt` (not wall-clock) like the flash
        // decay.
        session.scripting.vignette_decay.tick(frame_dt);
        session.scripting.shake_decay.tick(frame_dt);
    }

    // State-crossing detection (M13 HUD dynamics). Runs AFTER the
    // frame's slot writes (game logic + HUD publisher) settle, so
    // it compares the authoritative slot value — distinct from the
    // eased display value styleRanges read mid-tween. Each watched
    // slot's threshold crossing fires its reaction list synchronously
    // through Task 2's shared named-reaction path; any system
    // reactions thereby enqueued are drained immediately below so
    // crossing-fired commands land in this frame, not the next.
    //
    // Consumes this frame's `SnapshotsApplied` witness: on a connected
    // client the replicated slot writes this frame's snapshots carried
    // have already landed, so a crossing fires on the SAME frame its
    // authoritative value arrives, never a frame late.
    let _crossings = frame_order::run_crossing_stage(app, engine_frame, applied);
    app.dispatch_system_commands();
    // Every script level verb this frame has run: a seam activated this
    // frame requests its level change only if none did.
    app.pick_seam_level_request();

    app.update_player_options(frame_dt, options_menu_was_open);
    app.commit_render_extents();

    // A client that has participated holds a character its host sent, so
    // its leave saves it; one that never did keeps its saved character.
    if app
        .session
        .as_ref()
        .and_then(|session| session.net_endpoint.as_ref())
        .and_then(netcode::NetEndpoint::client_per_owner_save_context)
        .is_some_and(|(_, participating, _)| participating)
    {
        app.client_participated = true;
    }

    // Connected-client per-owner persistence runs exactly after the
    // second command drain: every fixed tick and same-frame crossing
    // write has settled, and neither the SlotTable nor registry
    // RefCell is borrowed. Keep this synchronous on the main thread
    // so it cannot race clean exit or the retained state document.
    if let Some(session) = app.session.as_mut() {
        maybe_save_connected_client_per_owner_state(
            session,
            std::time::Duration::from_secs_f32(frame_dt),
        );
    }

    // Script impacts that landed after the frame's last tick evaluate here,
    // before the removal pass reaps any despawn their policies requested.
    app.evaluate_pending_script_impacts();

    hud_sampled_weapon
}
