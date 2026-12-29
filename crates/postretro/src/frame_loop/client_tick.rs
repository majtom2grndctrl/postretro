// One connected-client fixed tick: equip, movers, then predicted movement.
// See: context/lib/networking.md

use postretro_entities::ScriptCtx;
use postretro_stage_timing::StageFrame;

use super::FrameTimes;
use super::fixed_ticks::{TickCommand, TickOutcome};
use crate::{App, cpu_timing, view_feel};

/// Predicts one tick of the local pawn and appends what it emitted.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    tick: TickCommand,
    prediction_cpu: &StageFrame<cpu_timing::PredictionStage>,
    times: &FrameTimes,
    outcome: &mut TickOutcome,
) {
    let FrameTimes {
        tick_dt,
        ticks,
        frame_anim_time,
        ..
    } = *times;
    let TickCommand {
        index: tick_index,
        mut command,
        has_player_pawn,
        ..
    } = tick;
    let input_tick = command.input_tick;
    let local_pawn = {
        let registry = script_ctx.registry.borrow();
        registry.local_player_movement_pawn()
    };
    let predict_scope = prediction_cpu.scope(cpu_timing::PredictionStage::Wieldable);
    let equip = {
        let session = app
            .session
            .as_ref()
            .expect("connected client session installed");
        crate::client_weapon::client_equip_tick(
            &script_ctx.registry,
            &app.collision_world,
            &session.hit_zone_store,
            session.net_endpoint.as_ref(),
            local_pawn,
            app.switching.block_during_reload,
            &command,
            frame_anim_time,
            tick_dt,
        )
    };
    drop(predict_scope);
    if let Some(pawn) = equip.repointed {
        outcome.repointed_pawns.push(pawn);
    }
    let declaration = equip
        .accepted_switch
        .and_then(|switch| app.client_declare_switch(switch, input_tick));
    app.client_observe_active_slot_resync(input_tick, tick_dt);
    {
        let _scope = prediction_cpu.scope(cpu_timing::PredictionStage::Movers);
        app.client_predict_loaded_movers_tick(tick_dt);
    }
    let pulls_before = app.client_weapon.due.len();
    // Predict, then turn, follow, decay and hold or push, in that order.
    let prediction_tick = app.run_client_predicted_tick(has_player_pawn, |app| {
        let _scope = prediction_cpu.scope(cpu_timing::PredictionStage::Movement);
        app.predict_client_weapon_command(&mut command, input_tick, tick_dt, equip.hand_lowers());
        let movement = app.client_predict_movement_tick(&command, tick_dt);
        app.predict_client_assist(&command, input_tick);
        movement
    });
    if let Some(prediction_tick) = prediction_tick {
        // Predicted movement sounds from the local pawn, swim
        // entry and exit included. Forward prediction is the
        // client's only route here; reconcile replay emits none.
        if let Some(emitter) = app.session.as_ref().and_then(|session| {
            let registry = session.scripting.script_ctx.registry.borrow();
            registry
                .local_player_movement_pawn()
                .map(|pawn| postretro_sim::emission::entity_emitter(&registry, pawn))
        }) {
            postretro_sim::emission::append_movement_emissions(
                &prediction_tick.movement_events,
                &emitter,
                &mut outcome.movement_events,
            );
        }
        outcome.movement_edges.extend(
            prediction_tick
                .movement_events
                .state_edges
                .iter()
                .copied()
                .map(|edge| view_feel::TimedMovementEdge {
                    edge,
                    age: (ticks - tick_index - 1) as f32 * tick_dt,
                }),
        );
    }
    app.observe_predicted_weapon_tick(equip.accepted_switch, declaration, pulls_before, tick_dt);
    // A client's own-clock `wait` tails count this machine's ticks.
    if let Some(session) = app.session.as_ref() {
        session.scripting.scheduler.evaluate(&[]);
    }
}
