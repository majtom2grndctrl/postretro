// Settling one authoritative tick: what follows its simulation, through the
// tick stamp and the per-tick registration sweeps.
// See: context/lib/entity_model.md §5 · context/lib/networking.md

use glam::Vec3;
use postretro_entities::{DataRegistry, ScriptCtx};
use postretro_sim::sim::cpu_stages::SimStage;
use postretro_sim::sim::hold::HeldTick;
use postretro_stage_timing::StageFrame;

use super::FrameTimes;
use super::fixed_ticks::TickOutcome;
use super::held_steps::HostStep;
use crate::runtime_teleporters::TeleportIdentity;
use crate::{
    App, append_tick_weapon_script_events, resolve_mesh_entity_bindings_for_entities,
    scripting_systems, view_feel,
};

/// A simulated tick, not yet settled.
pub(super) struct SimulatedTick {
    pub(super) index: u32,
    /// The local pawn's teleport state before the tick began.
    pub(super) teleport_before: Option<TeleportIdentity>,
    /// Remote clients' validated shots, each one `impact`.
    pub(super) remote_impacts: Vec<postretro_sim::emission::WeaponEmission>,
    pub(super) events: postretro_sim::sim::TickEvents,
}

/// Settles one tick and appends its events to the frame's outcome.
/// `data_registry` is the borrow the simulation read, held across the tick.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    data_registry: &DataRegistry,
    tick: SimulatedTick,
    sim_cpu: &StageFrame<SimStage>,
    times: &FrameTimes,
    outcome: &mut TickOutcome,
) {
    let FrameTimes { tick_dt, ticks, .. } = *times;
    let SimulatedTick {
        index: tick_index,
        teleport_before,
        mut remote_impacts,
        events: mut tick_events,
    } = tick;
    let descriptors = &data_registry.entities;
    let session = app.session.as_mut().expect("running session installed");
    // Advance timed-reaction countdowns for this tick. Position
    // relative to `evaluate_slot_accumulators` is not
    // behaviourally load-bearing: landings execute at the
    // frame-end drain, after every tick's accumulator pass. An
    // instance enrolled this frame is skipped via its stamp.
    // This tick's paired-trigger Exit fires cancel matching
    // interruptible instances before the countdown advances,
    // so an Exit on the exact landing tick wins.
    // Each call is one fixed tick of the scheduler's tick count, which
    // chained `wait` segments anchor to: run exactly once per fixed tick.
    session
        .scripting
        .scheduler
        .evaluate(&tick_events.trigger_exit_fires);
    // A runtime-spawned host enemy receives a mesh only
    // after the install-time whole-registry clip resolve.
    // Drain its one-shot queue now: its archetype model and
    // clip table were preloaded from the map spawner, so this
    // is solely an animation-index fill, never a GPU upload.
    let mut spawned_meshes = session
        .scripting
        .spawn_context
        .take_pending_mesh_clip_resolves();
    spawned_meshes.extend(tick_events.dropped_item_meshes.iter().copied());
    resolve_mesh_entity_bindings_for_entities(
        &mut script_ctx.registry.borrow_mut(),
        &session.mesh_clip_tables,
        &session.hit_zone_store,
        spawned_meshes,
    );
    let held = HeldTick::of(&script_ctx.registry.borrow());
    // Equips, hand swaps and spawns mark NPC mounts changed inside
    // the tick. Rebind them before it ends, change-only, so Render
    // never presents a stale hand. A reload commit drains its own
    // changes, so a frame with no tick still presents them.
    if held.runs(HostStep::NpcMounts) {
        postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes(
            &mut script_ctx.registry.borrow_mut(),
            descriptors,
            &session.mesh_clip_tables,
            &session.hit_zone_store,
        );
    }
    // Runtime descriptor spawns can carry dynamic lights.
    // Enroll them after the fixed tick; the renderer still
    // receives only the bridge's CPU-packed update.
    app.presentation
        .light_bridge
        .absorb_dynamic_lights(&script_ctx.registry.borrow());
    // Session player counts from this tick's trigger-stage capture,
    // after the trigger stage settles and before accumulators and the
    // frame's crossing detection read them.
    session.session_players.publish_tick(
        session.seat_table.as_mut(),
        &script_ctx.registry.borrow(),
        crate::netcode::session_players::CapturedPawns {
            captured: &tick_events.trigger_stage_pawns.captured,
            counted: &tick_events.trigger_stage_pawns.counted,
        },
        &mut script_ctx.slot_table.borrow_mut(),
    );
    if held.runs(HostStep::Occupancy) {
        session.occupancy_families.publish_tick(
            session.session_players.session_level(),
            &script_ctx.registry.borrow(),
            &tick_events.trigger_stage_pawns.occupied_volumes,
            &mut script_ctx.slot_table.borrow_mut(),
        );
    }
    scripting_systems::slot_accumulators::evaluate_slot_accumulators(
        &mut session.scripting.slot_accumulator_bindings,
        tick_dt,
    );
    app.host_settle_switches();
    app.host_record_activation_progress(&tick_events.remote_activation_progress);
    app.host_record_authorized_shots(&tick_events.authorized_shots);
    app.host_spawn_projectile_presentations(
        &script_ctx.registry,
        &tick_events.remote_projectile_presentation_launches,
        &tick_events.local_projectile_spawns,
        &tick_events.enemy_projectile_spawns,
        &tick_events.trap_projectile_spawns,
    );
    app.host_note_local_projectile_contacts(&tick_events.local_projectile_contacts);
    let (remote_deaths, remote_progress) =
        if app.host_flush_pending_hit_declarations(&mut remote_impacts) {
            app.host_run_remote_hit_death_sweep()
        } else {
            (Vec::new(), Vec::new())
        };
    outcome.death_events.extend(remote_deaths);
    if let Some(session) = app.session.as_ref() {
        if held.runs(HostStep::NpcLifeStates) {
            session.scripting.dispatch_npc_life_state_entries();
        }
        session.scripting.dispatch_npc_progress(
            std::mem::take(&mut tick_events.npc_progress)
                .into_iter()
                .chain(remote_progress),
        );
    }
    // The tick has settled: every hit this tick authorized, its death
    // sweep and the accumulators have landed. This tick's assists,
    // takes, shots and sales apply first, then what its players asked
    // for, so the snapshot sees their writes; player events then read
    // that snapshot and apply their in-tick commands.
    {
        let _scope = sim_cpu.scope(SimStage::PlayerEvents);
        app.player_events.run_tick(
            script_ctx,
            (&tick_events).into(),
            &mut outcome.player_event_residuals,
        );
        let armed = script_ctx.sales.borrow_mut().take_armed();
        outcome.repointed_pawns.extend(armed);
    }
    // A `spawnFromSpawner` in a player event's fire list runs at the
    // seam above, after the drains earlier in this tick. Repeat them
    // so its spawn resolves its mesh clips and enrolls its dynamic
    // lights this tick, as trigger spawns do, not a tick late. Both
    // are no-ops when nothing new was spawned. The mount drain need
    // not repeat: a spawn composes its own mounts.
    {
        let session = app.session.as_mut().expect("running session installed");
        let spawned_meshes = session
            .scripting
            .spawn_context
            .take_pending_mesh_clip_resolves();
        if !spawned_meshes.is_empty() {
            resolve_mesh_entity_bindings_for_entities(
                &mut script_ctx.registry.borrow_mut(),
                &session.mesh_clip_tables,
                &session.hit_zone_store,
                spawned_meshes,
            );
        }
        app.presentation
            .light_bridge
            .absorb_dynamic_lights(&script_ctx.registry.borrow());
    }
    app.host_advance_projectile_presentations(&script_ctx.registry, tick_dt, &mut remote_impacts);
    app.publish_observer_weapon_cues(&tick_events);
    // Each tick, ahead of the drain that takes its weapon events: a state that
    // begins and ends inside one frame leaves no trace after it.
    app.observe_weapon_tick(&tick_events, tick_dt);
    outcome.movement_events.extend(tick_events.movement);
    outcome
        .movement_edges
        .extend(
            tick_events
                .movement_edges
                .into_iter()
                .map(|edge| view_feel::TimedMovementEdge {
                    edge,
                    age: (ticks - tick_index - 1) as f32 * tick_dt,
                }),
        );
    outcome.ai_events.extend(tick_events.ai);
    append_tick_weapon_script_events(
        &mut outcome.weapon_script_events,
        tick_events.weapon,
        tick_events.reload,
    );
    outcome.weapon_script_events.append(&mut remote_impacts);
    outcome.mover_events.extend(tick_events.mover);
    outcome.repointed_pawns.extend(tick_events.repointed_pawns);
    outcome.death_events.extend(tick_events.death);
    outcome
        .trigger_residuals
        .extend(tick_events.trigger_residuals);
    outcome
        .teleport_residuals
        .extend(tick_events.teleport_residuals);
    outcome.seam_residuals.extend(tick_events.seam_residuals);
    outcome
        .item_taken_residuals
        .extend(tick_events.item_taken_residuals);

    crate::runtime_teleporters::push_local_traveller_cues(
        &mut app.pending_teleport_sounds,
        &app.collision_world.teleporters,
        script_ctx.registry.borrow().local_player_movement_pawn(),
        &tick_events.teleports,
    );
    if crate::runtime_teleporters::local_teleported_since(
        &script_ctx.registry.borrow(),
        teleport_before,
    ) {
        crate::runtime_teleporters::hold_local_arrival(
            &app.camera,
            &mut app.frame_timing,
            &mut app.mover_yaw_carry_ground,
        );
    } else {
        let endpoint = crate::local_eye::eye_endpoint(
            app.camera.position,
            &script_ctx.registry.borrow(),
            &app.kinematic_mover_tick_states,
            Vec3::ZERO,
        );
        app.frame_timing.push_state(endpoint);
    }
    // Fix B: capture each connected-client pawn's authoritative pose
    // for this tick before the tick stamp advances, so the buffered
    // sample is keyed to the tick whose end-of-tick pose it carries.
    app.host_record_client_pawn_poses();
    // Host-seat observer cues for client pawns, drained per recorded
    // tick: each tick is one host sample, so each generation change
    // it records plays its own cue.
    crate::runtime_teleporters::host_observed_arrival_cues(
        app.session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut()),
        &app.collision_world.teleporters,
        &mut app.pending_teleport_sounds,
    );
    app.host_advance_fixed_sim_tick(&mut outcome.host_snapshot_due);
    // Link history is stamped with the post-increment tick.
    app.record_ghost_link_history();
    // Unconditional per-tick registration sweeps, not gated on "did a spawn
    // happen this tick": they catch runtime enemies and component-driven
    // world-item acquisition/drop changes before post-loop serialization.
    app.host_register_descriptor_entities_after_fixed_sim_tick();
}
