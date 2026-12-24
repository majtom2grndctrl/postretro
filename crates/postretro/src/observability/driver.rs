// Headless batch-mode driver: parse a runspec, load a real `.prl` map, run the
// requested fixed ticks with scripted commands, and emit a deterministic JSON
// state dump to stdout — no window, GPU, or display server. This is the runtime
// sibling of `prl-build` for content CI and the agent-facing engine harness.
//
// Contract: stdout carries ONLY the JSON document; every log line and every
// diagnostic goes to stderr. On any failure the process exits non-zero and no
// partial JSON reaches stdout (the document is fully built in memory, then
// printed once).
// See: context/lib/boot_sequence.md §3, context/plans/done/agentic-observability

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result, anyhow, bail};
use glam::{Vec2, Vec3};

use postretro_entities::EntityRegistry;
#[cfg(test)]
use postretro_entities::Transform;
use postretro_entities::components::weapon::{ReloadFeedbackConsumer, WeaponComponent};
use postretro_level_loader::{LevelWorld, PrlLoadError};

use crate::collision::CollisionWorld;
use crate::movement::MovementInput;
use crate::scene_presentation::PresentationState;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::scripting_systems::trigger_volume_bridge::TriggerVolumeBridge;
use crate::session::{HeadlessSession, require_headless_mod_manifest};
use crate::sim::{PostMovementCommand, SimCommand, simulate_tick_with_presentation_aim};
use crate::startup::StartupTimings;
use crate::startup::lifecycle::{
    WorldInstallHandles, bind_installed_first_player, install_world_cpu,
    install_world_gravity_and_nav, level_light_seed, populate_level_lights,
};
use crate::trigger_pools::TriggerPoolSeedPolicy;
use crate::weapon::FireButtonState;
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use postretro_scripting_core::state_crossings::CrossingDetector;

#[cfg(feature = "capture")]
use super::capture_run::{
    CaptureRun, RendererInstall, SimulatedTick, check_capture_outputs, load_capture_level,
};
use super::{
    AimCommand, CommandEntry, RunSpec, TickEventRecord, build_output_document,
    build_player_summary, parse_runspec, slot_dump, to_deterministic_json,
};

/// Fixed game-logic tick length. Pinned to `1/60` s exactly (NOT
/// `TICK_DURATION.as_secs_f32()`, whose rounded value diverges) so headless runs
/// match the determinism-test reference `DT`.
const TICK_DT: f32 = 1.0 / 60.0;

/// Entry point wired from `startup::build_session` behind `--headless`. Runs the
/// whole batch synchronously and terminates the process with an exit code — it
/// never returns a `BootSession`, so `main` never drives a windowless event loop.
/// Success prints the JSON document to stdout and exits 0; any failure prints a
/// diagnostic to stderr and exits non-zero with no stdout output. `baked_root`
/// is `--baked-root`'s directory, which only a capture run reads.
pub(crate) fn run_headless(
    runspec_arg: Option<&str>,
    trigger_pool_policy: TriggerPoolSeedPolicy,
    baked_root: Option<&Path>,
) -> ! {
    match run_headless_inner(runspec_arg, trigger_pool_policy, baked_root) {
        Ok(json) => {
            // stdout carries ONLY the document; a single write after the full
            // build guarantees no partial JSON on any earlier failure.
            println!("{json}");
            crate::telemetry::end_run_before_exit(0, "headless");
            std::process::exit(0);
        }
        Err(err) => {
            eprintln!("[Headless] {err:#}");
            crate::telemetry::end_run_before_exit(1, &format!("headless: {err:#}"));
            std::process::exit(1);
        }
    }
}

/// The fallible body of the headless run. Returns the serialized JSON document on
/// success; every error path bubbles up here so `run_headless` can map it to a
/// stderr diagnostic and a non-zero exit without ever touching stdout.
fn run_headless_inner(
    runspec_arg: Option<&str>,
    trigger_pool_policy: TriggerPoolSeedPolicy,
    #[cfg_attr(
        not(feature = "capture"),
        allow(unused_variables, reason = "a run without a renderer reads no bake")
    )]
    baked_root: Option<&Path>,
) -> Result<String> {
    let runspec_path =
        runspec_arg.ok_or_else(|| anyhow!("`--headless` requires a runspec JSON path argument"))?;

    // 1. Parse + validate the runspec. Malformed JSON, unknown fields, and a
    //    missing map all surface as a non-zero exit with a stderr diagnostic.
    let text = std::fs::read_to_string(runspec_path)
        .with_context(|| format!("failed to read runspec `{runspec_path}`"))?;
    let runspec = parse_runspec(&text)?;

    let map_path = PathBuf::from(&runspec.map);
    if !map_path.is_file() {
        bail!("map not found: `{}`", runspec.map);
    }
    // Resolve the component filter up front so a bad `dump.component` value fails
    // before the expensive load/tick work rather than after it.
    let _ = runspec.dump.resolve_component()?;
    // A command authored at a tick the run never reaches is a silent no-op —
    // warn so an author notices the dead command rather than assuming it fired.
    warn_unreachable_commands(&runspec.commands, runspec.ticks);
    #[cfg(feature = "capture")]
    if let Some(capture) = &runspec.capture {
        check_capture_outputs(capture, &map_path, Path::new(runspec_path))?;
    }

    // 2. Load the PRL synchronously (no worker thread; headless has no event
    //    loop). The loader owns file IO and validation.
    #[cfg_attr(
        not(feature = "capture"),
        allow(unused_mut, reason = "a renderer takes its share of the level")
    )]
    let mut world =
        load_level(&runspec).with_context(|| format!("failed to load `{}`", runspec.map))?;
    crate::startup::data_script_staleness::report_stale_data_script(
        &map_path,
        world.data_script.as_ref(),
    );

    // 3. Build the reduced headless session (scripting core + classname dispatch;
    //    no audio/input/UI/net/window). This derives the content root from the
    //    map path. A debug build first requires the `scripts-build` sidecar; a
    //    release build has no TypeScript compiler and needs none.
    let mut session = HeadlessSession::build(&map_path)?;
    let content_root = session.content_root.clone();

    // 4. Mod-init, then the manifest-to-DataRegistry drain. `run_mod_init` alone
    //    only parses/stores the manifest — without the drain the archetype sweep
    //    sees an empty entity-type registry and no player pawn spawns. A missing
    //    start-script fails mod-init in release; in debug it leaves a `None`
    //    manifest, rejected here rather than silently producing a pawn-less world.
    session
        .scripting
        .script_runtime
        .run_mod_init(&content_root)
        .context("mod-init failed")?;
    require_headless_mod_manifest(session.scripting.script_runtime.mod_manifest().is_some())?;
    session.scripting.drain_manifest_registrations();

    // 5. World install, segments A then B, with the map lights' entities between
    //    them as in play: they take the first registry ids, so an entity here has
    //    the id it has in play. A looping clip's phase comes from that id. The
    //    model sweep uploads only into a capture run's renderer, and always fills
    //    the clip tables from its own parses, because the sim reads them: an NPC's
    //    animation switches, its aim and every hit zone's pose. Every
    //    session-owned bridge/store the sweep touches is a fresh local instance
    //    here.
    let script_ctx = session.scripting.script_ctx.clone();
    // As first mod init does: the mod's `occupancy` references declare their
    // families before the level binds crossings and accumulators against them.
    let mut occupancy_families = crate::session::occupancy_families::OccupancyFamilies::default();
    {
        let references = crate::session::occupancy_families::mod_scope_references(
            &script_ctx,
            session
                .scripting
                .script_runtime
                .mod_manifest()
                .into_iter()
                .flat_map(|manifest| manifest.ui_trees.iter())
                .map(|registered| &registered.tree),
        );
        occupancy_families.commit_mod(&references, &mut script_ctx.slot_table.borrow_mut());
    }
    let nav_graph = install_world_gravity_and_nav(&world, &script_ctx);

    let mut collision_world =
        CollisionWorld::from_level(&world).context("static collision mesh rejected")?;
    // Built from the level's records exactly as the windowed install builds them,
    // resolving fluid names against the drained manifest's declarations.
    let environment_fluids = postretro_combat_model::FluidMovementTable::from_registry(
        &script_ctx.data_registry.borrow().fluids,
    );
    let environment_volumes = crate::startup::environment_install::build_level_environment_volumes(
        &world,
        environment_fluids.names(),
    );
    // Fluid statuses, as the windowed host installs them.
    {
        let data = script_ctx.data_registry.borrow();
        let statuses: Vec<(String, Option<String>)> = data
            .fluids
            .descriptors()
            .iter()
            .map(|fluid| {
                let status = fluid.status.as_ref().and_then(|status| {
                    status
                        .handle("status")
                        .ok()
                        .and_then(|handle| handle.expect_status().ok().map(str::to_string))
                });
                (fluid.name.clone(), status)
            })
            .collect();
        script_ctx.registry.borrow_mut().set_fluid_statuses(
            statuses
                .iter()
                .map(|(fluid, status)| (fluid.as_str(), status.as_deref())),
        );
    }
    // Only a capture run advances this. In a batch run a script finds and
    // changes the lights, but no light animation advances or settles (declared
    // out-of-frame in the dump).
    let mut presentation = PresentationState::new();
    let mut timings = StartupTimings::new();
    // The renderer half, where play has it: after segment A, before any light
    // entity exists. Without a `capture` section no renderer is ever built.
    #[cfg(feature = "capture")]
    let mut capture_run = runspec
        .capture
        .as_ref()
        .map(|capture| {
            let inputs = RendererInstall {
                capture,
                content_root: &content_root,
                baked_root,
                render_profile: session
                    .scripting
                    .script_runtime
                    .mod_manifest()
                    .map(|manifest| manifest.render)
                    .unwrap_or_default(),
                script_ctx: &script_ctx,
                environment_volumes: &environment_volumes,
                environment_fluids: &environment_fluids,
            };
            CaptureRun::install(inputs, &mut world, &mut presentation, &mut timings)
        })
        .transpose()?;
    #[cfg(feature = "capture")]
    let scripted_samples = capture_run
        .as_ref()
        .map_or(0, CaptureRun::scripted_sample_float_count);
    #[cfg(not(feature = "capture"))]
    let scripted_samples = 0;
    populate_level_lights(
        &mut presentation.light_bridge,
        &mut script_ctx.registry.borrow_mut(),
        level_light_seed(&world, scripted_samples),
    );
    // Trigger volumes are populated for parity with the windowed install, but the
    // tick loop passes no `TriggerTickContext`, so the trigger system never
    // evaluates them headless (declared out-of-frame in the dump).
    let mut trigger_volume_bridge = TriggerVolumeBridge::new();
    // The sweep plumbing requires a modal-stack handle even though headless has no
    // UI; the level-scope tree registrations it receives are simply never rendered.
    let mut modal_stack = postretro_ui::modal_stack::ModalStack::new();
    // `progress_tracker` persists across ticks (it drives the death sweep), so it
    // is owned here for the whole run, not per-tick.
    let mut progress_tracker = ProgressTracker::new();
    let mut crossing_detector = CrossingDetector::new();
    let mut mesh_clip_tables = MeshClipTables::new();
    let mut hit_zone_store = HitZoneStore::new();
    // Runspecs address raw map paths, not catalog ids. Preserve the raw-path
    // contract: direct `.prl` loads never inherit catalog classification tags.
    let active_level_tags = active_level_tags_for_headless_install();

    let products = {
        // The registry keeps the pawn's seat; nothing reads the table after it.
        let mut seats = crate::netcode::SeatTable::local_only();
        let handles = WorldInstallHandles {
            world: &world,
            script_ctx: &script_ctx,
            command_diagnostics: session.scripting.command_diagnostics.clone(),
            mover_auto_close_ms: session.scripting.mover_auto_close_ms,
            spawn_context: session.scripting.spawn_context.clone(),
            content_root: content_root.as_path(),
            active_level_tags: &active_level_tags,
            nav_graph: nav_graph.as_ref(),
            fog_volume_bridge: &mut presentation.fog_volume_bridge,
            emissive_volume_bridge: &mut presentation.emissive_volume_bridge,
            trigger_volume_bridge: &mut trigger_volume_bridge,
            classname_dispatch: &session.classname_dispatch,
            script_runtime: &session.scripting.script_runtime,
            sequence_registry: &session.scripting.sequence_registry,
            reaction_registry: &session.scripting.reaction_registry,
            system_registry: &session.scripting.system_registry,
            modal_stack: &mut modal_stack,
            progress_tracker: &mut progress_tracker,
            crossing_detector: &mut crossing_detector,
            slot_accumulator_bindings: &mut session.scripting.slot_accumulator_bindings,
            system_reaction_ir_bindings: &session.scripting.system_reaction_ir_bindings,
            impact_policy_runtime: &mut session.scripting.impact_policy_runtime,
            mesh_clip_tables: &mut mesh_clip_tables,
            hit_zone_store: &mut hit_zone_store,
            occupancy_families: &mut occupancy_families,
            trigger_pool_policy,
            suppress_host_replicated: false,
            suppress_boot_pawn: false,
            frontend_backdrop: false,
            local_carried_loadout: None,
            spawn_checkpoint: None,
            spawn_checkpoint_seam: false,
        };
        install_world_cpu(
            handles,
            &mut timings,
            |models, clip_tables| {
                #[cfg(feature = "capture")]
                if let Some(run) = capture_run.as_mut() {
                    return run.upload_models(models, clip_tables);
                }
                for model in models {
                    crate::startup::lifecycle::model_clip_entry(&model.result)
                        .insert_into(clip_tables, &model.handle);
                }
                crate::scripting_systems::hit_zones::ModelLoadWarningOwner::GameSide
            },
            |first_player| {
                bind_installed_first_player(
                    &mut seats,
                    &mut script_ctx.registry.borrow_mut(),
                    first_player,
                )
            },
        )
    };

    crate::runtime_teleporters::bind_loaded_teleporters(
        &mut collision_world.teleporters,
        &script_ctx.registry.borrow(),
    );
    crate::startup::lifecycle::resolve_carried_light_bindings_after_mover_spawn(
        &world.kinematic_geometry,
        &products.spawned_mover_entities,
        &presentation.light_bridge,
        &mut script_ctx.registry.borrow_mut(),
    );
    let mover_colliders = products.mover_colliders;
    let mut mover_tick_states = products.mover_tick_states;
    let mut nav_graph = nav_graph;
    if let Some(graph) = nav_graph.as_mut() {
        postretro_sim::nav::install_mover_records(
            graph,
            &script_ctx.registry.borrow(),
            &mut mover_tick_states,
        );
    }

    // 6. Tick loop. Persistent per-run state: the registry handle, the progress
    //    tracker (above), the AI-warning set, the mover tick states, item touch
    //    and assist, and presentation's animation clock advanced by dt each tick.
    let registry = script_ctx.registry.clone();
    let mut ai_runtime = postretro_ai::AiRuntime::new();
    let mut touch_system = crate::sim::touch::TouchSystem::default();
    let mut assist_state = crate::sim::assist::AssistState::default();
    // As the level install does, once the level's descriptors are in place.
    assist_state.rebind(&script_ctx);
    let mod_block_during_reload = session
        .scripting
        .script_runtime
        .mod_manifest()
        .map(|manifest| manifest.switching)
        .unwrap_or_default()
        .block_during_reload;
    // The runspec has no use or drop verb.
    let no_player_edges = HashMap::new();
    let mut prev_fire_active = false;
    let mut events: Vec<TickEventRecord> = Vec::new();
    // Deferred removals report after a tick's game-logic event collection, so
    // their progress events become observable in the following tick's dump.
    let mut pending_death_events: Vec<String> = Vec::new();

    // Stamp the installed level's states before a tick changes one, as a windowed
    // reveal that draws before its first tick does. A switch out of an unstamped
    // state cuts where it should fade.
    postretro_entities::components::mesh::resolve_pending_animation_stamps(
        &mut registry.borrow_mut(),
        presentation.anim_time,
    );

    #[cfg(feature = "capture")]
    let presentation_world = crate::scene_presentation::PresentationWorld {
        script_ctx: &script_ctx,
        level: Some(&world),
        mesh_clip_tables: &mesh_clip_tables,
        hit_zone_store: &hit_zone_store,
        environment_volumes: &environment_volumes,
        environment_fluids: &environment_fluids,
    };
    #[cfg(feature = "capture")]
    if let Some(run) = capture_run.as_mut() {
        run.install_presentation(&content_root, &mut presentation, &world, presentation_world);
        run.present_installed_level(&mut presentation, presentation_world)?;
    }

    for tick in 0..runspec.ticks {
        #[cfg(feature = "capture")]
        if capture_run.is_some() {
            CaptureRun::begin_tick(tick, &mut presentation, &script_ctx);
        }
        // Keeps the windowed tick's order, but schedules nothing: the session
        // gives the scheduler no role, so it refuses every `wait`.
        session.scripting.scheduler.begin_frame();
        session.scripting.dispatch_npc_life_state_entries();
        let mut death_events_for_tick = std::mem::take(&mut pending_death_events);
        // Sparse command timeline: the active entry is the last one whose tick has
        // arrived; the effective aim is the most recent aim among arrived entries
        // (aim carries no neutral — it persists until overridden).
        let active = active_command_at(&runspec.commands, tick);
        let effective_aim = effective_aim_at(&runspec.commands, tick);
        // Re-read every tick (a `Cell<f32>`, cheap) so a mid-run `setGravity`
        // reaction is observed the same tick as the windowed loop (`main.rs`),
        // rather than only at level-load time.
        let environment = postretro_collision::EnvironmentView::new(
            script_ctx.gravity.get(),
            &environment_volumes,
            environment_fluids.viscosities(),
        );

        // Play passes its camera's; here the runspec's aim is the player's view.
        // Movement reads it as the facing, and the drawn pose of the player's body
        // as where they look.
        let camera_aim = camera_aim_at(&runspec.commands, tick);

        let movement = match active {
            Some(entry) => entry.movement_input(camera_aim),
            None => neutral_movement(camera_aim),
        };
        // `fire` is a held/level signal: `active` is this tick's level, `pressed`
        // is the rising edge across consecutive ticks.
        let fire_active = active.map(|entry| entry.fire).unwrap_or(false);
        let fire_button = fire_button_state(fire_active, prev_fire_active);
        prev_fire_active = fire_active;
        let reload = active.map(|entry| entry.reload).unwrap_or(false);

        let command = SimCommand {
            input_tick: tick,
            secondary_button: postretro_sim::weapon::FireButtonState {
                pressed: false,
                active: false,
            },
            activation: postretro_foundation::ActivationInput::default(),
            movement,
            fire_button,
            reload,
            firing_slot: 0,
            select_slot: None,
            // No "use" verb in the runspec yet; headless drives no trigger stage.
            use_pressed: false,
            drop_pressed: false,
            assist_held: false,
            // No attack-mode verb in the runspec yet; headless never switches modes.
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
        };

        // The post-movement closure returns the runspec's aim (origin + a
        // normalized direction); `simulate_tick` re-normalizes before measuring
        // weapon range, but we normalize here too to honor the documented shape.
        let aim = effective_aim.cloned();
        let post_movement = move |_registry: &Rc<RefCell<EntityRegistry>>| match &aim {
            Some(aim) => PostMovementCommand {
                aim_origin: Vec3::from_array(aim.origin),
                aim_direction: Vec3::from_array(aim.direction).normalize_or_zero(),
            },
            None => PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
        };

        // The mod's own declarations and live overlays, as the windowed tick reads
        // them: both borrows span the tick and end before its reactions run.
        let data_registry = script_ctx.data_registry.borrow();
        let friendly_fire = script_ctx.friendly_fire.borrow();
        let tick_events = simulate_tick_with_presentation_aim(
            registry.clone(),
            &collision_world,
            &hit_zone_store,
            nav_graph.as_ref(),
            environment,
            mod_block_during_reload,
            presentation.anim_time,
            camera_aim,
            &mut progress_tracker,
            postretro_ai::tick_runner!(&mut ai_runtime),
            &mover_colliders,
            &mut mover_tick_states,
            &[], // no remote pawns headless
            &command,
            post_movement,
            TICK_DT,
            &mut touch_system,
            &mut assist_state,
            &data_registry.entities,
            data_registry.entity_types_generation(),
            &data_registry.factions,
            script_ctx.faction_sentiment.as_ref(),
            &friendly_fire,
            data_registry.default_weapon_placement.as_ref(),
            &no_player_edges,
            &no_player_edges,
            // No trigger context headless: trigger volumes are populated but the
            // host-authoritative trigger stage is not driven (no use/overlap
            // routing), so triggers stay inert. The tick also takes script respawns,
            // teleporter commands and mover auto-close timers from the context,
            // so none of those run. All are declared out-of-frame in the dump.
            None,
            |_, _, _| {}, // no remote hits headless
            |registry| session.scripting.evaluate_pending_in_tick_impacts(registry),
            crate::sim::TimingGate::OFF,
        );
        drop(friendly_fire);
        // As the windowed tick does: meshes spawned this tick bind their clips,
        // then NPC mounts follow this tick's equips and hand swaps.
        bind_spawned_mesh_clips(
            &registry,
            &session.scripting.spawn_context,
            &mesh_clip_tables,
            &hit_zone_store,
            &tick_events.dropped_item_meshes,
        );
        postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes(
            &mut registry.borrow_mut(),
            &data_registry.entities,
            &mesh_clip_tables,
            &hit_zone_store,
        );
        drop(data_registry);
        run_headless_post_tick_reactions(
            &mut session.scripting,
            tick_events.npc_progress.iter().cloned(),
        );
        // A `spawnFromSpawner` in one of those reactions binds its clips on
        // this tick too.
        bind_spawned_mesh_clips(
            &registry,
            &session.scripting.spawn_context,
            &mesh_clip_tables,
            &hit_zone_store,
            &[],
        );
        // Ahead of the frame-end impacts and removals, as in play.
        publish_player_slots(&mut session.scripting);
        // Script impacts that landed after the tick evaluate before the
        // removal pass, as the frame loop's do.
        session.scripting.settle_frame_end_impacts(false);
        run_headless_frame_end_removals(
            &registry,
            &mut progress_tracker,
            &mut pending_death_events,
        );
        death_events_for_tick.extend(
            tick_events
                .death
                .iter()
                .chain(&tick_events.npc_progress)
                .cloned(),
        );

        // Skip building/pushing the owned-string record entirely when the dump
        // won't emit events — `build_output_document` discards this vec wholesale
        // for `dump.events == false`, so buffering it per tick is pure wasted
        // allocation (and an OOM vector on a large `ticks` with `events: false`).
        if runspec.dump.events {
            let mut weapon_events: Vec<String> = tick_events
                .weapon
                .iter()
                .map(|emission| emission.address.to_string())
                .collect();
            weapon_events.extend(
                tick_events
                    .reload_deliveries
                    .iter()
                    .map(|delivery| delivery.outcome.event_name().to_string()),
            );
            events.push(TickEventRecord {
                tick,
                movement: tick_events
                    .movement
                    .iter()
                    .map(|emission| emission.address.to_string())
                    .collect(),
                // An entry with no authored `onEnter` fires nothing, so it has
                // no event name to record.
                ai: tick_events
                    .ai
                    .iter()
                    .filter_map(|emission| emission.address.as_deref().map(str::to_string))
                    .collect(),
                weapon: weapon_events,
                death: death_events_for_tick,
            });
        }

        // In play the frame that draws this tick stamps the states it entered,
        // at the tick's own clock. Without the stamp a clip never leaves its
        // first frame, and the hit zones posed from it never move.
        postretro_entities::components::mesh::resolve_pending_animation_stamps(
            &mut registry.borrow_mut(),
            presentation.anim_time,
        );
        #[cfg(feature = "capture")]
        if let Some(run) = capture_run.as_mut() {
            let simulated = SimulatedTick {
                tick,
                dt: TICK_DT,
                aim_pitch: camera_aim.0,
                weapon_events: &tick_events.weapon,
                movement_events: &tick_events.movement,
                repointed_pawns: &tick_events.repointed_pawns,
                collision_world: &collision_world,
                mover_colliders: &mover_colliders,
                mover_tick_states: &mover_tick_states,
            };
            run.end_tick(simulated, &mut presentation, presentation_world)?;
        }
        presentation.anim_time += TICK_DT as f64;
    }

    // 7. Settle the `player.*` slots for the dump: past any reload endpoint still
    //    unread, and with what the last tick's frame end changed. A `ticks: 0`
    //    run publishes only here.
    while publish_player_slots(&mut session.scripting) {}

    // 8. Serialize. Build the player summary and full document, then emit through
    //    the deterministic serializer so two identical runs are byte-identical.
    let player = {
        let registry_ref = registry.borrow();
        // The last tick's heading; a `ticks: 0` run reports tick 0's.
        let (_, facing_yaw) = camera_aim_at(&runspec.commands, runspec.ticks.saturating_sub(1));
        build_player_summary(&registry_ref, facing_yaw)
    };
    let mut doc = {
        let registry_ref = registry.borrow();
        build_output_document(
            runspec.map.clone(),
            runspec.ticks,
            &registry_ref,
            &runspec.dump,
            &world,
            events,
            player,
        )?
    };
    if runspec.dump.slots {
        doc.slots = Some(slot_dump(&script_ctx.slot_table.borrow()));
    }
    #[cfg(feature = "capture")]
    if runspec.capture.is_some() {
        doc.mark_capture_run();
    }
    Ok(to_deterministic_json(&doc)?)
}

/// Bind clip indices for the meshes spawned since the last call, and for
/// `dropped` items. Every archetype's clip table was filled at install.
fn bind_spawned_mesh_clips(
    registry: &Rc<RefCell<EntityRegistry>>,
    spawn_context: &postretro_sim::spawner::SpawnContext,
    clip_tables: &MeshClipTables,
    hit_zone_store: &HitZoneStore,
    dropped: &[postretro_entities::EntityId],
) {
    let mut spawned = spawn_context.take_pending_mesh_clip_resolves();
    spawned.extend(dropped.iter().copied());
    crate::resolve_mesh_entity_bindings_for_entities(
        &mut registry.borrow_mut(),
        clip_tables,
        hit_zone_store,
        spawned,
    );
}

fn run_headless_post_tick_reactions(
    scripting: &mut crate::session::ScriptingCore,
    npc_progress: impl IntoIterator<Item = String>,
) {
    // No trigger context headless, so no Exit fires cancel a countdown.
    scripting.scheduler.evaluate(&[]);
    crate::scripting_systems::slot_accumulators::evaluate_slot_accumulators(
        &mut scripting.slot_accumulator_bindings,
        TICK_DT,
    );
    // Match the windowed tick boundary: a timer started or reset by an NPC
    // reaction keeps its full value until the following tick's accumulator.
    scripting.dispatch_npc_life_state_entries();
    scripting.dispatch_npc_progress(npc_progress);
}

/// Publish the `player.*` slots, then retire the reload endpoint they showed, as
/// play does each frame. Returns whether they showed one: an endpoint is a
/// one-frame pulse, not the weapon's live state.
fn publish_player_slots(scripting: &mut crate::session::ScriptingCore) -> bool {
    let Some(weapon) = scripting
        .player_hud_state
        .tick_for_role_and_report_sampled_weapon(false, None)
    else {
        return false;
    };
    let mut registry = scripting.script_ctx.registry.borrow_mut();
    let showed_endpoint = registry
        .get_component::<WeaponComponent>(weapon)
        .is_ok_and(|weapon| {
            weapon
                .reload_feedback_sample(ReloadFeedbackConsumer::Hud)
                .endpoint
                .is_some()
        });
    crate::sim::clear_reload_feedback_for_weapon(&mut registry, weapon);
    showed_endpoint
}

fn run_headless_frame_end_removals(
    registry: &Rc<RefCell<EntityRegistry>>,
    progress_tracker: &mut ProgressTracker,
    next_tick_death_events: &mut Vec<String>,
) {
    crate::impact_effects::run_end_of_frame_removal_pass(&mut registry.borrow_mut(), |removal| {
        next_tick_death_events.extend(removal.report_to_progress(progress_tracker))
    });
}

fn active_level_tags_for_headless_install() -> Vec<String> {
    Vec::new()
}

/// The active command for `tick`: the last entry whose tick has arrived. `None`
/// for ticks before the first entry (neutral input). Commands are authored in
/// ascending tick order and apply from their tick until the next entry.
fn active_command_at(commands: &[CommandEntry], tick: u32) -> Option<&CommandEntry> {
    commands.iter().rev().find(|entry| entry.tick <= tick)
}

/// The effective aim for `tick`: the most recent aim among arrived entries. Aim
/// carries no neutral, so it persists across later entries that omit `aim`.
fn effective_aim_at(commands: &[CommandEntry], tick: u32) -> Option<&AimCommand> {
    commands
        .iter()
        .filter(|entry| entry.tick <= tick)
        .rev()
        .find_map(|entry| entry.aim.as_ref())
}

/// Derive the weapon fire button from the held/level `fire` signal: `active` is
/// this tick's level, `pressed` is the rising edge relative to the prior tick.
fn fire_button_state(fire_active: bool, prev_fire_active: bool) -> FireButtonState {
    FireButtonState {
        pressed: fire_active && !prev_fire_active,
        active: fire_active,
    }
}

/// Neutral movement intent for ticks before the first command (or gaps the
/// vocabulary treats as neutral), carrying the driver-derived facing.
fn neutral_movement((facing_pitch, facing_yaw): (f32, f32)) -> MovementInput {
    MovementInput {
        wish_dir: Vec2::ZERO,
        jump_pressed: false,
        dash_pressed: false,
        running: false,
        crouch_intent: false,
        use_pressed: false,
        drop_pressed: false,
        facing_yaw,
        facing_pitch,
    }
}

/// The player's view at `tick`, as the camera's `(pitch, yaw)`. An aim with no
/// heading of its own keeps the heading before it, `0.0` when there is none.
pub(super) fn camera_aim_at(commands: &[CommandEntry], tick: u32) -> (f32, f32) {
    let pitch =
        effective_aim_at(commands, tick).map_or(0.0, |aim| pitch_from_direction(aim.direction));
    let yaw = commands
        .iter()
        .filter(|entry| entry.tick <= tick)
        .rev()
        .find_map(|entry| yaw_from_direction(entry.aim.as_ref()?.direction))
        .unwrap_or(0.0);
    (pitch, yaw)
}

/// Derive the engine facing yaw from an aim direction's horizontal projection.
/// Inverts the camera's `forward = (-sin(yaw), 0, -cos(yaw))` mapping, so a
/// direction of `-Z` yields yaw `0`. Purely horizontal — pitch is ignored.
/// `None` for a direction that carries no heading: straight up or down,
/// zero-length, or non-finite. `atan2` would call the first two an arbitrary `-π`.
fn yaw_from_direction(direction: [f32; 3]) -> Option<f32> {
    let dir = Vec3::from_array(direction);
    let vertical = dir.x == 0.0 && dir.z == 0.0;
    (dir.is_finite() && !vertical).then(|| (-dir.x).atan2(-dir.z))
}

/// The pitch of an aim direction, positive looking up, as the camera's. Neutral
/// for a zero-length or non-finite direction, which carries no aim.
fn pitch_from_direction(direction: [f32; 3]) -> f32 {
    let dir = Vec3::from_array(direction);
    if dir == Vec3::ZERO || !dir.is_finite() {
        return 0.0;
    }
    dir.y.atan2(dir.x.hypot(dir.z))
}

/// The run's level, streaming as the environment says unless the runspec's
/// `capture` section does.
fn load_level(runspec: &RunSpec) -> Result<LevelWorld, PrlLoadError> {
    #[cfg(feature = "capture")]
    if let Some(capture) = &runspec.capture {
        return load_capture_level(&runspec.map, capture);
    }
    postretro_level_loader::load_prl(&runspec.map)
}

/// Warn (stderr) about any command authored at a tick the run never reaches —
/// `tick >= ticks` is a silent no-op the sim never observes. Does not reject:
/// that's the runspec validator's call, out of scope here.
fn warn_unreachable_commands(commands: &[CommandEntry], ticks: u32) {
    let unreachable: Vec<u32> = commands
        .iter()
        .map(|entry| entry.tick)
        .filter(|&tick| tick >= ticks)
        .collect();
    if !unreachable.is_empty() {
        log::warn!(
            "[Headless] command tick(s) {unreachable:?} are >= ticks ({ticks}); these commands never activate"
        );
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
