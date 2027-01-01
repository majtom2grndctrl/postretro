// One authoritative fixed tick, up to the end of its simulation: tick start,
// remote commands, then the shared sim step.
// See: context/lib/entity_model.md §5 · context/lib/networking.md

use glam::Vec3;
use postretro_entities::ScriptCtx;
use postretro_sim::sim::cpu_stages::SimStage;
use postretro_stage_timing::StageFrame;

use super::FrameTimes;
use super::fixed_ticks::{TickCommand, TickOutcome};
use super::host_settle::{self, SimulatedTick};
#[cfg(feature = "dev-tools")]
use crate::update_debug_chase_agent_destination;
use crate::{
    App, build_post_movement_command, follow_camera_to_local_pawn, netcode, sim, trigger_system,
};

/// Simulates and settles one tick on the host or in single player.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    tick: TickCommand,
    sim_cpu: &StageFrame<SimStage>,
    times: &FrameTimes,
    outcome: &mut TickOutcome,
) {
    let FrameTimes {
        tick_dt,
        frame_anim_time,
        ..
    } = *times;
    let TickCommand {
        index: tick_index,
        mut command,
        has_player_pawn,
        mut trigger_use_edges,
        mut touch_drop_edges,
    } = tick;
    // In a held level only the players act, so what this tick spawns is theirs.
    script_ctx.registry.borrow_mut().set_players_spawn(true);
    // Script impacts that landed before this tick (UI presses,
    // `levelLoad`, the previous tick's player events) evaluate first,
    // in landing order, before anything this tick reads health.
    app.evaluate_pending_script_impacts();

    // Host-only ghost-link, Ghost bus and sky steps queued before this tick apply now,
    // at its start, in call order.
    app.apply_pending_ghost_link_commands();
    app.apply_pending_ghost_audio_commands();
    app.apply_pending_sky_controls();

    // Inventory liveness is entity lifecycle, not an input event.
    // Normalize every authoritative pawn even when a remote queue
    // produces no command this tick; active changes reuse the
    // ordinary repoint attachment-dirty path.
    outcome
        .repointed_pawns
        .extend(sim::normalize_wieldable_inventories(
            &mut script_ctx.registry.borrow_mut(),
        ));

    // Freeze the declaration set against the pre-command
    // authorization state. The sim ingests this batch before
    // AI; declarations waiting on this tick's FIRE stay in
    // the pending queue for the existing post-sim drain.
    let mut ready_hit_declarations = app.host_take_ready_hit_declarations();
    // Remote clients' validated shots, each one `impact`.
    let mut remote_impacts: Vec<postretro_sim::emission::WeaponEmission> = Vec::new();

    // Host: resolve remote (owned) pawn inputs up front, then the
    // shared `simulate_tick` runs loaded movers and every player
    // movement consumer against the same combined collision query.
    let teleport_before =
        crate::runtime_teleporters::local_teleport_identity(&script_ctx.registry.borrow());
    let pending_tick = sim::begin_tick(&script_ctx.registry, Some(script_ctx));
    // Seam arms and disarms queued last tick apply beside the
    // teleporters'; a touch seam armed from disarmed admits its
    // unlatched standing occupants this tick.
    {
        let mut newly_armed = Vec::new();
        postretro_sim::seam_commands::apply_pending_seam_mutations(script_ctx, &mut newly_armed);
        app.seam_stage.note_newly_armed(&newly_armed);
    }
    // Recharge right after `begin_tick` and before the tick's game
    // logic, so layer values settle at tick start and every later
    // consumer this tick reads the same recharged value.
    {
        let _scope = sim_cpu.scope(SimStage::DefenseLayers);
        postretro_sim::sim::defense_layers::recharge_defense_layers(
            &mut script_ctx.registry.borrow_mut(),
        );
        postretro_sim::sim::resource_parameters::evaluate_resource_parameters(
            &mut script_ctx.registry.borrow_mut(),
        );
    }
    // Before any lane of this tick can begin a switch or a reload.
    {
        let _scope = sim_cpu.scope(SimStage::WeaponSpeeds);
        postretro_sim::sim::weapon_speeds::evaluate_weapon_speeds(
            &mut script_ctx.registry.borrow_mut(),
        );
    }
    let mut resolved_remote_commands = app.host_resolve_remote_commands(tick_dt);
    let local_pawn = script_ctx.registry.borrow().local_player_movement_pawn();
    let (started_tick, respawn_turns) = sim::finish_tick_start(
        pending_tick,
        &mut script_ctx.registry.borrow_mut(),
        &app.collision_world,
        |pawn| {
            resolved_remote_commands
                .iter()
                .find(|remote| remote.pawn == pawn)
                .map(|remote| remote.command.movement.facing_yaw)
                .or_else(|| (Some(pawn) == local_pawn).then_some(command.movement.facing_yaw))
        },
    );
    // A respawn teleport turns the pawn to its start aim. Apply that
    // yaw delta to the command (local and remote) so the start aim is
    // turned through the teleport frame exactly once; the local sum
    // also rides on the presentation camera aim below.
    let mut local_respawn_yaw = 0.0;
    // Every respawn latches against the seams it lands in, before
    // this tick's trigger stage sees it.
    for turn in &respawn_turns {
        app.seam_stage
            .latch_spawned_in(&script_ctx.registry.borrow(), turn.pawn);
    }
    for turn in respawn_turns {
        if Some(turn.pawn) == local_pawn {
            command.movement.facing_yaw += turn.yaw_delta;
            local_respawn_yaw += turn.yaw_delta;
        }
        for remote in resolved_remote_commands
            .iter_mut()
            .filter(|remote| remote.pawn == turn.pawn)
        {
            remote.command.movement.facing_yaw += turn.yaw_delta;
        }
    }
    let remote_pawn_commands = app.host_prepare_remote_pawn_commands(&resolved_remote_commands);
    trigger_use_edges.extend(remote_pawn_commands.iter().filter_map(|remote| {
        remote.command.use_pressed.then_some((
            trigger_system::PlayerId::Remote(remote.owner_client_id),
            true,
        ))
    }));
    touch_drop_edges.extend(remote_pawn_commands.iter().filter_map(|remote| {
        remote.command.drop_pressed.then_some((
            trigger_system::PlayerId::Remote(remote.owner_client_id),
            true,
        ))
    }));

    // Borrow the two session-owned `simulate_tick` inputs
    // (hit-zone store, progress tracker) and the boot-owned
    // `camera` as disjoint field borrows; the post-movement
    // closure captures these locals (not `app`) so it does not
    // re-borrow `app.session`.
    let data_registry = script_ctx.data_registry.borrow();
    // Written only at the frame-end drain, so one read spans the tick.
    let friendly_fire = script_ctx.friendly_fire.borrow();
    let descriptors = &data_registry.entities;
    let descriptor_generation = data_registry.entity_types_generation();
    let default_weapon_placement = data_registry.default_weapon_placement.as_ref();
    let collision_world = &app.collision_world;
    let environment_volumes = &app.environment_volumes;
    let environment_fluid_viscosity = app.environment_fluids.viscosities();
    let session = app.session.as_mut().expect("running session installed");
    let net_endpoint = &mut session.net_endpoint;
    let remote_present = match net_endpoint.as_ref() {
        Some(netcode::NetEndpoint::Host { owners, .. }) => owners.present_remote_pawns(),
        _ => Vec::new(),
    };
    let hit_zone_store = &session.hit_zone_store;
    let progress_tracker = &mut session.progress_tracker;
    let scripting = &mut session.scripting;
    let overlay_config = scripting.impact_policy_runtime.client_overlay_config();
    let overlay_tracker = &mut session.host_overlay_fact_tracker;
    let (mut host_hit_intake, host_overlay_identities) = match net_endpoint.as_mut() {
        Some(netcode::NetEndpoint::Host {
            server,
            allocator,
            replicable,
            descriptor_entities,
            owners,
            open_shots,
            projectile_presentations,
            tick,
            ..
        }) => (
            Some((server, owners, open_shots, projectile_presentations, *tick)),
            Some(crate::host_overlays::HostOverlayIdentities::new(
                allocator,
                replicable,
                descriptor_entities,
            )),
        ),
        _ => (None, None),
    };
    let trigger_system = &mut session.trigger_system;
    let touch_system = &mut session.touch_system;
    let assist_state = &mut session.assist_state;
    let trigger_volume_bridge = &session.trigger_volume_bridge;
    let trigger_bindings = &app.trigger_bindings;
    let presentation_camera_aim = (app.camera.pitch, app.camera.yaw + local_respawn_yaw);
    let camera = &mut app.camera;
    #[cfg(feature = "dev-tools")]
    let debug_chase_agent = app.debug_chase_agent;
    let tick_events = sim::simulate_started_tick_with_presentation_aim(
        started_tick,
        script_ctx.registry.clone(),
        collision_world,
        hit_zone_store,
        app.nav_graph.as_ref(),
        postretro_collision::EnvironmentView::new(
            script_ctx.gravity.get(),
            environment_volumes,
            environment_fluid_viscosity,
        ),
        app.switching.block_during_reload,
        frame_anim_time,
        presentation_camera_aim,
        progress_tracker,
        postretro_ai::tick_runner!(&mut app.ai_runtime),
        app.level
            .as_ref()
            .zip(app.npc_scheduler.as_mut())
            .map(|(level, scheduler)| postretro_sim::npc_tiers::ScheduleInput { level, scheduler }),
        &app.kinematic_mover_colliders,
        &mut app.kinematic_mover_tick_states,
        &remote_pawn_commands,
        &remote_present,
        &command,
        |registry| {
            // Camera follows the selected local pawn before
            // weapon fire resolves its aim ray.
            if has_player_pawn {
                let registry_ref = registry.borrow();
                crate::runtime_teleporters::apply_local_camera_turn(
                    camera,
                    &registry_ref,
                    teleport_before,
                );
                // Host / single-player: no client-side correction
                // offset (the host pawn is authoritative).
                follow_camera_to_local_pawn(camera, &registry_ref, Vec3::ZERO);
            }

            #[cfg(feature = "dev-tools")]
            {
                let mut registry_ref = registry.borrow_mut();
                update_debug_chase_agent_destination(
                    &mut registry_ref,
                    debug_chase_agent,
                    camera.position,
                );
            }

            build_post_movement_command(camera)
        },
        tick_dt,
        touch_system,
        assist_state,
        descriptors,
        descriptor_generation,
        &data_registry.factions,
        script_ctx.faction_sentiment.as_ref(),
        &friendly_fire,
        default_weapon_placement,
        &trigger_use_edges,
        &touch_drop_edges,
        Some(sim::TriggerTickContext {
            teleporters: Some(&app.teleporter_bindings),
            seams: Some(sim::SeamTickContext {
                stage: &mut app.seam_stage,
                bindings: &app.seam_bindings,
            }),
            system: trigger_system,
            bridge: trigger_volume_bridge,
            bindings: trigger_bindings,
            slot_table: script_ctx.slot_table.clone(),
            script_ctx: Some(script_ctx.clone()),
            auto_close_timers: Some(scripting.auto_close_timers.clone()),
            use_edges: &trigger_use_edges,
        }),
        |registry, projectile_world, on_impact| {
            let Some((server, owners, open_shots, projectile_presentations, tick)) =
                host_hit_intake.as_mut()
            else {
                return;
            };
            let identities = host_overlay_identities
                .as_ref()
                .expect("host HIT intake has canonical identities");
            if overlay_config.is_some()
                && crate::host_overlays::remote_hits_may_land(
                    !ready_hit_declarations.is_empty(),
                    open_shots,
                )
            {
                identities.register_before_remote_hits(
                    registry,
                    &mut script_ctx.presentation_overrides.borrow_mut(),
                );
            }
            let friendly_fire =
                postretro_entities::LiveFriendlyFire::new(&data_registry.factions, &friendly_fire);
            let _ = netcode::host_ingest_ready_hit_declarations(
                server,
                registry,
                friendly_fire,
                projectile_world,
                &identities.allocator(),
                owners,
                open_shots,
                std::mem::take(&mut ready_hit_declarations),
                *tick,
                |registry| on_impact(registry),
                |registry, shot_id, contact| {
                    projectile_presentations.note_contact(registry, shot_id, contact, tick_dt)
                },
                |impact| remote_impacts.push(impact),
            );
            // Client splash shots march here, against this tick's
            // poses, and land before AI and before host projectiles.
            let _ = netcode::host_step_splash_marches(
                server,
                registry,
                friendly_fire,
                projectile_world,
                hit_zone_store,
                frame_anim_time,
                &identities.allocator(),
                open_shots,
                *tick,
                |registry| on_impact(registry),
                |shot_id, release| {
                    projectile_presentations.note_march_release(shot_id, release);
                    projectile_presentations.presentation_for_shot(shot_id)
                },
                |impact| remote_impacts.push(impact),
            );
        },
        |registry| {
            if let Some(identities) = host_overlay_identities.as_ref() {
                scripting.evaluate_pending_in_tick_impacts_with_overlay_sink(
                    registry,
                    |registry, damage| {
                        if let Some(config) = overlay_config.as_ref() {
                            identities.record_damage(
                                registry,
                                damage,
                                &mut script_ctx.presentation_overrides.borrow_mut(),
                                overlay_tracker,
                                config,
                            );
                        }
                    },
                );
            } else {
                scripting.evaluate_pending_in_tick_impacts(registry);
            }
        },
        sim_cpu.gate(),
    );
    sim_cpu.absorb(&tick_events.cpu);
    host_settle::run(
        app,
        script_ctx,
        &data_registry,
        SimulatedTick {
            index: tick_index,
            teleport_before,
            remote_impacts,
            events: tick_events,
        },
        sim_cpu,
        times,
        outcome,
    );
    script_ctx.registry.borrow_mut().set_players_spawn(false);
}
