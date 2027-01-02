// The authoritative fixed tick: every stage in `entity_model.md` §5 order.
// See: context/lib/entity_model.md §5 · context/lib/networking.md

mod movement_stage;
mod steering_stage;
mod triggers_and_touch;

use super::hold::{HeldTick, TickStep};
use super::*;
use crate::collision::MovingBody;
use movement_stage::run_player_movement_stage;
use steering_stage::{SteeringStageInputs, run_steering_stage};
#[cfg(test)]
pub(super) use triggers_and_touch::trigger_fire_context;
use triggers_and_touch::{TriggersAndTouchInputs, run_triggers_and_touch_stage};

/// Fixed-tick simulation. `presentation_camera_aim` is the local player's view as
/// `(pitch, yaw)`, for the drawn pose of their body and for the item their
/// press takes: play passes the live camera's, a headless run its runspec's
/// aim.
#[allow(clippy::too_many_arguments)]
pub fn simulate_started_tick_with_presentation_aim<AiResult>(
    _started: StartedTick,
    registry: Rc<RefCell<EntityRegistry>>,
    collision_world: &CollisionWorld,
    hit_zone_store: &HitZoneStore,
    nav_graph: Option<&NavGraph>,
    environment: EnvironmentView<'_>,
    mod_block_during_reload: bool,
    anim_time: f64,
    mut presentation_camera_aim: (f32, f32),
    progress_tracker: &mut ProgressTracker,
    mut run_ai: impl FnMut(&mut EntityRegistry, f32, AiStep<'_>, &mut SimAiHost<'_>) -> AiResult,
    schedule: Option<crate::npc_tiers::ScheduleInput<'_>>,
    mover_colliders: &[MoverCollider],
    mover_tick_states: &mut MoverTickStateTable,
    remote_pawn_commands: &[RemotePawnCommand],
    remote_present: &[(u64, EntityId)],
    command: &SimCommand,
    mut post_movement: impl FnMut(&Rc<RefCell<EntityRegistry>>) -> PostMovementCommand,
    tick_dt: f32,
    touch_system: &mut TouchSystem,
    assist_state: &mut assist::AssistState,
    descriptors: &[EntityTypeDescriptor],
    descriptor_generation: u64,
    factions: &FactionRegistry,
    faction_sentiment: &RefCell<FactionSentimentState>,
    friendly_fire: &FriendlyFireState,
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    presses: &TouchPresses,
    trigger_context: Option<TriggerTickContext<'_>>,
    mut ingest_ready_remote_hits: impl FnMut(
        &mut EntityRegistry,
        &CombinedCollisionWorld<'_>,
        &mut dyn FnMut(&mut EntityRegistry),
    ),
    mut on_impact: impl FnMut(&mut EntityRegistry),
    timing: postretro_stage_timing::TimingGate,
) -> TickEvents
where
    AiResult: Into<AiTickResult>,
{
    use cpu_stages::SimStage;
    let hold = HeldTick::of(&registry.borrow());
    let friendly_fire = postretro_entities::LiveFriendlyFire::new(factions, friendly_fire);
    let cpu = postretro_stage_timing::StageFrame::new(timing);
    let tick_scope = cpu.scope(SimStage::Tick);
    // A status application inside the tick counts on this tick; outside it,
    // one latches to the next tick start (`scripting.md` §2).
    registry
        .borrow_mut()
        .set_status_applications_immediate(true);
    // Every environment query this tick goes through `environment`, so a timer
    // attached here sees the player and agent resolves and the hitscan
    // crossings wherever they run. Off, the view carries none and reads no clock.
    let environment_timer = postretro_collision::EnvironmentQueryTimer::new();
    let environment = if timing.is_enabled() {
        environment.timed(&environment_timer)
    } else {
        environment
    };
    // Every body's overlap check this tick reads the level's static world, so
    // its timer spans host movement and agent steering alike.
    collision_world.overlap_timer().begin(timing.is_enabled());

    // This is the fixed-tick queue boundary. Producers run later in this tick
    // (ready remote-hit ingest, AI, and local weapon fire), so every newly
    // queued effect keeps its full authored delay until the next fixed tick,
    // including in headless simulation. The equip and wield queue applies
    // first, ahead of deferred effects and every impact phase.
    {
        let mut registry = registry.borrow_mut();
        if hold.runs(TickStep::NpcEquipment) {
            super::npc_equipment::apply_requests(&mut registry, descriptors);
        }
        crate::impact_effects::tick_deferred_effects(&mut registry, tick_dt);
        super::resource_parameters::tick_carrier_resources(&mut registry, tick_dt);
    }

    let auto_close_timers = trigger_context
        .as_ref()
        .and_then(|context| context.auto_close_timers.clone());
    // The assist pass seeds pair sides from the store after the trigger stage
    // has consumed the context.
    let assist_slot_table = trigger_context
        .as_ref()
        .map(|context| context.slot_table.clone());
    let stage = cpu.scope(SimStage::Movers);
    // Commands applied since the last blocking pass (the frame-end script
    // drain, player-event fire lists) reach the driver only along a course
    // the pin test has seen (`movement.md` §6, Pinned bodies).
    let mut mover_events = Vec::new();
    if hold.runs(TickStep::Movers) {
        let mut registry = registry.borrow_mut();
        let (mover_poses, blocking_state) = mover_tick_states.split_for_blocking();
        kinematic_mover::run_mover_pin_pretest(
            &mut registry,
            collision_world,
            mover_colliders,
            &mover_poses,
            blocking_state,
            tick_dt,
            &mut mover_events,
        );
        kinematic_mover::run_kinematic_mover_tick(&mut registry, mover_tick_states, tick_dt);
        mover_events.extend(mover_tick_states.terminus_events());
        if let Some(auto_close_timers) = auto_close_timers.as_ref() {
            auto_close_timers.arm_opened_termini(&mut registry, &mover_events);
        }
    }
    drop(stage);

    // The host player's fire gate reads its movement at tick start, as the
    // client's and the remote path's do, before this tick's movement runs.
    let local_fire_blocked = {
        let registry = registry.borrow();
        registry
            .local_player_movement_pawn()
            .is_some_and(|pawn| crate::weapon::pawn_gate::pawn_fire_blocked(&registry, pawn))
    };

    let combined_collision = CombinedCollisionWorld::new(
        collision_world,
        mover_colliders,
        mover_tick_states,
        MovingBody::Player,
    );
    let mut remote_pawn_commands = std::borrow::Cow::Borrowed(remote_pawn_commands);
    let stage = cpu.scope(SimStage::Movement);
    let movement_out = run_player_movement_stage(
        &registry,
        &combined_collision,
        environment,
        &command.movement,
        &mut presentation_camera_aim,
        &mut remote_pawn_commands,
        trigger_context.as_ref(),
        hold,
        tick_dt,
        &mut on_impact,
    );
    drop(stage);

    let stage = cpu.scope(SimStage::Triggers);
    let triggers_out = run_triggers_and_touch_stage(
        &registry,
        &combined_collision,
        TriggersAndTouchInputs {
            remote_present,
            remote_pawn_commands: &mut remote_pawn_commands,
            remote_player_aims: &movement_out.remote_player_aims,
            local_aim: presentation_camera_aim,
            command,
            touch_system,
            descriptors,
            presses,
            trigger_context,
            hold,
            tick_dt,
        },
        &mut on_impact,
    );
    drop(stage);
    let players = triggers_out.players;

    // Decay is the first writer in the impact phase. Its mutable overlay
    // borrow ends before ready-hit/projectile impacts and the AI's transient
    // immutable read view, so all same-tick writes remain borrow-safe and
    // deterministic: decay first, impacts next, frame-end reactions last.
    decay_faction_sentiment(factions, faction_sentiment, tick_dt);
    // Remote declarations already authorized at this tick's input boundary
    // land beside authoritative projectile impacts, after deferred-effect aging
    // but before AI snapshots combat perception. A declaration waiting on this
    // tick's FIRE authorization remains queued for App's post-sim drain.
    let stage = cpu.scope(SimStage::Projectiles);
    // Projectiles, the remote intake and its splash marches read the table
    // Movers published this tick, as Ai and Weapons do. The shared borrow
    // ends before SteerAgents' corpse yields.
    let projectile_world = CombinedCollisionWorld::new(
        collision_world,
        mover_colliders,
        &*mover_tick_states,
        MovingBody::Nobody,
    );
    {
        let mut registry = registry.borrow_mut();
        ingest_ready_remote_hits(&mut registry, &projectile_world, &mut on_impact);
    }
    // Advance projectiles after this tick's movement settles but before AI
    // snapshots its facts. An impact therefore reaches the Health chokepoint
    // and attacker ledger in time for same-tick retaliation selection.
    let local_projectile_contacts = projectile_stage::advance(
        &registry,
        friendly_fire,
        &projectile_world,
        hit_zone_store,
        anim_time,
        tick_dt,
        &mut on_impact,
    );
    drop(stage);

    // The NPC tiers: perception, then each NPC's tier, after movement,
    // teleports and projectiles, so a player who teleports into a dormant
    // arena has its NPCs perceived on this tick's AI stage, and damage landed
    // so far moves its NPC up now. Without a level input (headless fixtures)
    // every NPC runs every tick.
    let mut schedule = schedule;
    if let Some(schedule) = schedule.as_mut()
        && hold.runs(TickStep::NpcTiers)
    {
        let registry = registry.borrow();
        let crate::npc_tiers::NpcScheduler { perception, tiers } = &mut *schedule.scheduler;
        perception.step(
            schedule.level,
            &registry,
            players.iter().map(|player| player.pawn),
        );
        tiers.choose(
            &registry,
            perception,
            &crate::npc_tiers::TierInputs {
                level: schedule.level,
                descriptors,
                descriptor_generation,
            },
        );
    }
    let tiers = schedule.as_ref().map(|schedule| &schedule.scheduler.tiers);
    let ai_run = |id| tiers.map_or(crate::ai_host::AiRun::Run, |tiers| tiers.ai_run(id));
    let stage = cpu.scope(SimStage::Ai);
    let (ai_result, strikes_open): (AiTickResult, bool) = if hold.runs(TickStep::Ai) {
        let mut registry = registry.borrow_mut();
        // Attack-pool requests apply after this tick's triggers fired and
        // before arbitration: a trigger-bound start acts on this tick, and
        // every request issued since the last drain applies first, all in
        // issue order.
        crate::attack_pools::apply_attack_pool_requests(&mut registry);
        let mut host = SimAiHost::new(&mut on_impact);
        let result = run_ai(
            &mut registry,
            tick_dt,
            AiStep::Act(AiTickInputs {
                nav_graph,
                mover_nav: crate::nav::MoverNav {
                    gate: crate::nav::NavGate::new(mover_tick_states.docks()),
                    movers: mover_colliders,
                    poses: &*mover_tick_states,
                },
                collision_world: Some(collision_world),
                descriptors,
                descriptor_generation,
                factions,
                faction_sentiment,
                clips: Some(hit_zone_store),
                schedule: crate::ai_host::AiSchedule::scheduled(&ai_run),
                cpu: Some(&cpu),
            }),
            &mut host,
        );
        (result.into(), host.strikes_open())
    } else {
        Default::default()
    };
    let AiTickResult {
        events: ai,
        projectile_spawns: enemy_projectile_spawns,
    } = ai_result;
    if let Some(schedule) = schedule.as_mut()
        && hold.runs(TickStep::NpcTiers)
    {
        schedule.scheduler.tiers.settle_after_ai(&registry.borrow());
    }
    let tiers = schedule.as_ref().map(|schedule| &schedule.scheduler.tiers);
    let replan_rank = |id| tiers.map_or(1, |tiers| tiers.replan_rank(id));
    let agent_step = |id| {
        tiers.map_or(agent_steering::AgentStep::Ticks(1), |tiers| {
            tiers.agent_step(id)
        })
    };
    let may_be_seen = |id| tiers.is_none_or(|tiers| tiers.may_be_seen(id));
    drop(stage);

    // Traps run after this tick's trigger and teleport requests were issued,
    // so those act on this tick; work issued later (player events, the
    // frame-end drain) waits on the trap's pending set for the next one.
    let stage = cpu.scope(SimStage::Traps);
    let trap_output = if hold.runs(TickStep::Traps) {
        crate::traps::run_trap_stage(&mut registry.borrow_mut(), tick_dt)
    } else {
        Default::default()
    };
    drop(stage);
    let post_movement_command = post_movement(&registry);

    let stage = cpu.scope(SimStage::Steering);
    run_steering_stage(
        &mut registry.borrow_mut(),
        &cpu,
        SteeringStageInputs {
            collision_world,
            hit_zone_store,
            nav_graph,
            environment,
            anim_time,
            presentation_camera_aim,
            remote_player_aims: &movement_out.remote_player_aims,
            mover_colliders,
            mover_tick_states,
            auto_close_timers: auto_close_timers.as_ref(),
            hold,
            tick_dt,
            mover_events: &mut mover_events,
        },
        &agent_step,
        &replan_rank,
        &may_be_seen,
        &mut on_impact,
    );
    drop(stage);

    let stage = cpu.scope(SimStage::Weapons);
    // Shots read the table Movers published this tick. The blocking pass
    // above reads it and never rewrites it, so Projectiles, Ai and Weapons
    // all see one pose per mover; a reversal shows from the next tick.
    let shot_world = CombinedCollisionWorld::new(
        collision_world,
        mover_colliders,
        &*mover_tick_states,
        MovingBody::Nobody,
    );
    weapon_stage::tick_weapon_resources(&mut registry.borrow_mut(), tick_dt);
    // Every body has moved: what an NPC swings this tick meets them where a
    // player's swing below does.
    let npc_strike_impacts = if strikes_open && hold.runs(TickStep::Ai) {
        let mut host = SimAiHost::new(&mut on_impact);
        let _ = run_ai(
            &mut registry.borrow_mut(),
            tick_dt,
            AiStep::Sweep(super::strike_stage::StrikeWorld {
                collision: &shot_world,
                hit_zones: hit_zone_store,
                friendly_fire,
                anim_time,
            }),
            &mut host,
        );
        host.into_strike_impacts()
    } else {
        Vec::new()
    };
    let remote_weapon_result = weapon_stage::run_remote_weapon_commands(
        &registry,
        &remote_pawn_commands,
        weapon_stage::RemoteWeaponScene {
            descriptors,
            default_weapon_placement,
            collision_world: &shot_world,
            hit_zone_store,
            friendly_fire,
            anim_time,
            mod_block_during_reload,
        },
        tick_dt,
    );
    let own_pawn = {
        let registry = registry.borrow();
        registry.local_player_movement_pawn()
    };
    let weapon_fire = weapon_stage::weapon_fire_command(command.fire_button, post_movement_command);
    let local_result: weapon_stage::LocalWeaponCommandResult =
        weapon_stage::run_local_weapon_command_with_content(
            &registry,
            own_pawn,
            mod_block_during_reload,
            descriptors,
            default_weapon_placement,
            command.select_slot,
            &weapon_fire,
            command.reload,
            &shot_world,
            environment,
            hit_zone_store,
            friendly_fire,
            anim_time,
            tick_dt,
            &mut on_impact,
            triggers_out
                .drop_tick_selection
                .is_none()
                .then_some(command.attack_mode_selector),
            Some(triggers_out.local_activation),
            local_fire_blocked,
        );
    let mut reload_deliveries = remote_weapon_result.reload_deliveries;
    reload_deliveries.extend(local_result.reload_deliveries);
    let mut reload = remote_weapon_result.reload_emissions;
    reload.extend(local_result.reload_emissions);
    let mut weapon: Vec<_> = triggers_out
        .drop_tick_selection
        .flatten()
        .into_iter()
        .collect();
    weapon.extend(local_result.weapon_events);
    let weapon_fluid_splashes = local_result.fluid_splashes;
    let repointed_pawn = local_result.repointed_pawn;
    #[cfg(test)]
    let weapon_impact_points = local_result.weapon_impact_points;
    weapon.extend(remote_weapon_result.weapon_events);
    weapon.extend(trap_output.emissions);
    weapon.extend(npc_strike_impacts);
    // Projectile contacts fire `impact` as hitscan contacts do, one per
    // shot per tick, whoever fired them.
    weapon.extend(projectile_stage::projectile_impact_emissions(
        &local_projectile_contacts,
    ));
    let mut shot_damaged_pawns = local_result.shot_damaged_pawns;
    for contact in &local_projectile_contacts {
        if let Some(shot) = contact.source_shot {
            shot_damaged_pawns.extend(
                contact
                    .damaged_pawns
                    .iter()
                    .map(|&pawn| super::ShotDamagedPawn { shot, pawn }),
            );
        }
    }
    // AI and weapon stages can both launch after the flight pass. Consume the
    // launch tick's grace without moving those projectiles; next tick's
    // pre-AI flight pass advances them exactly once.
    projectile_stage::finish_spawn_tick(
        &mut registry.borrow_mut(),
        enemy_projectile_spawns
            .iter()
            .chain(&trap_output.projectile_spawns)
            .map(|spawn| spawn.projectile)
            .chain(local_result.projectile_spawns.iter().copied()),
    );
    if let Some(nanos) = environment_timer.fluid_crossing_nanos() {
        cpu.add_nanos(SimStage::WeaponFluidCrossings, nanos);
    }
    drop(stage);
    // Statuses run after every in-tick application and before the sweep, so
    // a lethal tick latches and credits on its own tick.
    let stage = cpu.scope(SimStage::Statuses);
    super::status_stage::run_status_stage(
        &mut registry.borrow_mut(),
        friendly_fire,
        &mut on_impact,
    );
    drop(stage);
    let (death, npc_progress) =
        run_death_sweep_with_progress(&registry, progress_tracker, schedule);
    // The assist accumulator reads the tick after the Weapons stage and the
    // death sweep, so an in-tick self-revive or kill is seen.
    let assist_completions = assist_state.run_host_pass(
        &mut registry.borrow_mut(),
        assist_slot_table
            .as_ref()
            .map(|table| table.borrow())
            .as_deref(),
        command,
        &remote_pawn_commands,
    );

    let mut repointed_pawns = triggers_out.touch_events.repointed_pawns;
    if let Some(pawn) = repointed_pawn {
        repointed_pawns.push(pawn);
    }
    repointed_pawns.sort_unstable();
    repointed_pawns.dedup();
    if let Some(nanos) = environment_timer.body_resolve_nanos() {
        cpu.add_nanos(SimStage::Environment, nanos);
    }
    if let Some(nanos) = collision_world.overlap_timer().finish() {
        cpu.add_nanos(SimStage::OverlapCheck, nanos);
    }
    registry
        .borrow_mut()
        .set_status_applications_immediate(false);
    drop(tick_scope);

    TickEvents {
        cpu,
        movement: movement_out.emissions,
        movement_edges: movement_out.state_edges,
        teleports: movement_out.teleports,
        teleport_residuals: movement_out.teleport_residuals,
        seam_residuals: triggers_out.seam_residuals,
        items_taken: triggers_out.touch_events.taken,
        item_taken_residuals: triggers_out.item_taken_residuals,
        ai,
        weapon,
        weapon_fluid_splashes,
        #[cfg(test)]
        weapon_impact_points,
        mover: mover_events,
        death,
        npc_progress,
        remote_activation_progress: remote_weapon_result.activation_progress,
        authorized_shots: remote_weapon_result.authorized_shots,
        remote_projectile_presentation_launches: remote_weapon_result
            .projectile_presentation_launches,
        rejected_remote_projectile_fires: remote_weapon_result.rejected_projectile_fires,
        local_projectile_spawns: local_result.projectile_spawns,
        enemy_projectile_spawns,
        trap_projectile_spawns: trap_output.projectile_spawns,
        local_projectile_contacts,
        shot_damaged_pawns,
        reload_deliveries,
        reload,
        accepted_switch: local_result.accepted_switch,
        local_shot_weapon: local_result.shot_weapon,
        repointed_pawns,
        dropped_item_meshes: triggers_out.touch_events.dropped_item_meshes,
        trigger_residuals: triggers_out.trigger_residuals,
        trigger_exit_fires: triggers_out.trigger_exit_fires,
        assist_completions,
        trigger_stage_pawns: triggers_out.trigger_stage_pawns,
        #[cfg(test)]
        trigger_fires: triggers_out.trigger_fires,
        #[cfg(test)]
        trigger_command_fires: triggers_out.trigger_command_fires,
    }
}
