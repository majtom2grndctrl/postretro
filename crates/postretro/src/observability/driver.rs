// Headless batch-mode driver: parse a runspec, load a real `.prl` map, run the
// requested fixed ticks with scripted commands, and emit a deterministic JSON
// state dump to stdout. No window or display server, and no GPU unless the
// runspec has a `capture` section. This is the runtime sibling of `prl-build`
// for content CI and the agent-facing engine harness.
//
// Contract: stdout carries ONLY the JSON document; every log line and every
// diagnostic goes to stderr. On any failure the process exits non-zero and no
// partial JSON reaches stdout (the document is fully built in memory, then
// printed once).
// See: context/lib/boot_sequence.md §3, context/plans/done/agentic-observability

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use postretro_level_loader::{LevelWorld, PrlLoadError};

use crate::level_load::LevelCollision;
use crate::scene_presentation::PresentationState;
use crate::scripted_input::warn_unreachable_commands;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::scripting_systems::trigger_volume_bridge::TriggerVolumeBridge;
use crate::session::{HeadlessSession, require_headless_mod_manifest};
use crate::startup::StartupTimings;
use crate::startup::lifecycle::{
    WorldInstallHandles, install_world_cpu, install_world_gravity_and_nav, populate_level_lights,
};
use crate::startup::surface_report::{self, InstalledSurfaces};
use crate::trigger_pools::TriggerPoolSeedPolicy;
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use postretro_scripting_core::state_crossings::CrossingDetector;

#[cfg(feature = "capture")]
use super::capture_run::{
    CaptureRun, RendererInstall, check_capture_encoder, check_capture_outputs, load_capture_level,
};
use super::tick_loop::{TICK_DT, TickInputs, TickLoop, publish_player_slots};
use super::{
    RunSpec, build_output_document, build_player_summary, parse_runspec, slot_dump,
    to_deterministic_json,
};

/// Entry point wired from `startup::build_session` behind `--headless`. Runs the
/// whole batch synchronously and terminates the process with an exit code — it
/// never returns a `BootSession`, so `main` never drives a windowless event loop.
/// Success prints the JSON document to stdout and exits 0; any failure prints a
/// diagnostic to stderr and exits non-zero with no stdout output. `core_root`
/// holds the engine's own art. `baked_root` is `--baked-root`'s directory and
/// `ffmpeg` is `--ffmpeg`'s program, which only a capture run reads, or why the
/// flag was refused, which fails any run.
pub(crate) fn run_headless(
    runspec_arg: Option<&str>,
    trigger_pool_policy: TriggerPoolSeedPolicy,
    core_root: &postretro_ui::CoreRoot,
    baked_root: Option<&Path>,
    ffmpeg: Result<Option<PathBuf>>,
) -> ! {
    let run = ffmpeg.and_then(|ffmpeg| {
        run_headless_inner(
            runspec_arg,
            trigger_pool_policy,
            core_root,
            baked_root,
            ffmpeg.as_deref(),
        )
    });
    match run {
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
    core_root: &postretro_ui::CoreRoot,
    #[cfg_attr(
        not(feature = "capture"),
        allow(unused_variables, reason = "a run without a renderer reads no bake")
    )]
    baked_root: Option<&Path>,
    #[cfg_attr(
        not(feature = "capture"),
        allow(unused_variables, reason = "a run without a renderer records nothing")
    )]
    ffmpeg: Option<&Path>,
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
    warn_unreachable_commands("Headless", &runspec.commands, runspec.ticks);
    #[cfg(feature = "capture")]
    if let Some(capture) = &runspec.capture {
        check_capture_outputs(capture, &map_path, Path::new(runspec_path))?;
        check_capture_encoder(capture, ffmpeg)?;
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
    crate::startup::effect_sprites::warn_missing_effect_sprites(
        &session
            .scripting
            .script_ctx
            .data_registry
            .borrow()
            .particles,
        &crate::startup::effect_sprites::sprite_texture_roots(&content_root, core_root),
    );

    // 5. World install, segments A then B, with the map lights' entities between
    //    them as in play: they take the first registry ids, so an entity here has
    //    the id it has in play. A looping clip's phase comes from that id. The
    //    model sweep uploads only into a capture run's renderer, and always fills
    //    the clip tables from its own parses, because the sim reads them: an NPC's
    //    animation switches, its aim and every hit zone's pose. Every
    //    bridge and store the sweep touches is a fresh local instance here.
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

    let LevelCollision {
        static_world: mut collision_world,
        movers: mover_colliders,
        ..
    } = LevelCollision::from_level(&world).context("static collision mesh rejected")?;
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
                ffmpeg,
                ticks: runspec.ticks,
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
        &world,
        scripted_samples,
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
            npc_volumes: collision_world.npc_volumes(),
            world: &world,
            script_ctx: &script_ctx,
            command_diagnostics: session.scripting.command_diagnostics.clone(),
            mover_auto_close_ms: session.scripting.mover_auto_close_ms,
            spawn_context: session.scripting.spawn_context.clone(),
            content_root: content_root.as_path(),
            active_level_tags: &active_level_tags,
            agent_params: nav_graph.as_ref().map(|graph| graph.agent_params()),
            light_bridge: &presentation.light_bridge,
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
            seat_table: Some(&mut seats),
            spawn_checkpoint: None,
            spawn_checkpoint_seam: false,
            run_memory: None,
        };
        install_world_cpu(handles, &mut timings, |models, clip_tables| {
            #[cfg(feature = "capture")]
            if let Some(run) = capture_run.as_mut() {
                return run.upload_models(models, clip_tables);
            }
            for model in models {
                crate::startup::lifecycle::model_clip_entry(&model.result)
                    .insert_into(clip_tables, &model.handle);
            }
            crate::scripting_systems::hit_zones::ModelLoadWarningOwner::GameSide
        })
    };

    crate::runtime_teleporters::bind_loaded_teleporters(
        &mut collision_world.teleporters,
        &script_ctx.registry.borrow(),
    );
    {
        let data = script_ctx.data_registry.borrow();
        presentation.surfaces = InstalledSurfaces::install(&world, &data);
        surface_report::report(&world, &data);
    }
    crate::startup::lifecycle::resolve_carried_light_bindings_after_mover_spawn(
        &world.kinematic_geometry,
        &products.spawned_mover_entities,
        &presentation.light_bridge,
        &mut script_ctx.registry.borrow_mut(),
    );
    let mut mover_tick_states = products.mover_tick_states;
    let mut nav_graph = nav_graph;
    if let Some(graph) = nav_graph.as_mut() {
        postretro_sim::nav::install_mover_records(
            graph,
            &script_ctx.registry.borrow(),
            &mut mover_tick_states,
        );
    }

    // 6. The ticks, over the state and the clocks install left.
    let registry = script_ctx.registry.clone();
    let inputs = TickInputs {
        commands: &runspec.commands,
        records_events: runspec.dump.events,
        #[cfg(feature = "capture")]
        presents: capture_run.is_some(),
        script_ctx: &script_ctx,
        collision_world: &collision_world,
        hit_zone_store: &hit_zone_store,
        mesh_clip_tables: &mesh_clip_tables,
        nav_graph: nav_graph.as_ref(),
        environment_volumes: &environment_volumes,
        environment_fluids: &environment_fluids,
        mover_colliders: &mover_colliders,
    };
    let mut ticks = TickLoop::new(
        inputs,
        &mut session.scripting,
        &mut progress_tracker,
        &mut mover_tick_states,
    );

    // Stamp the installed level's states before a tick changes one, as a windowed
    // commit frame that draws before its first tick does. A switch out of an unstamped
    // state cuts where it should fade.
    postretro_entities::components::mesh::resolve_pending_animation_stamps(
        &mut registry.borrow_mut(),
        presentation.anim_time,
    );

    #[cfg(feature = "capture")]
    let presentation_world = crate::scene_presentation::PresentationWorld {
        script_ctx: &script_ctx,
        level: Some(&world),
        collision: &collision_world,
        movers: &mover_colliders,
        mesh_clip_tables: &mesh_clip_tables,
        hit_zone_store: &hit_zone_store,
        environment_volumes: &environment_volumes,
        environment_fluids: &environment_fluids,
        net_endpoint: None,
    };
    #[cfg(feature = "capture")]
    if let Some(run) = capture_run.as_mut() {
        run.install_presentation(
            &content_root,
            core_root,
            &mut presentation,
            &world,
            presentation_world,
        );
        run.present_installed_level(
            ticks.ai_runtime(),
            ticks.mover_tick_states(),
            &mut presentation,
            presentation_world,
        )?;
    }

    for tick in 0..runspec.ticks {
        #[cfg_attr(
            not(feature = "capture"),
            allow(unused_variables, reason = "only a drawn frame reads them")
        )]
        let tick_events = ticks.run_tick(tick, &mut presentation);
        #[cfg(feature = "capture")]
        if let Some(run) = capture_run.as_mut() {
            let simulated = ticks.simulated(tick, &tick_events);
            run.end_tick(simulated, &mut presentation, presentation_world)?;
        }
        presentation.anim_time += TICK_DT as f64;
    }
    let (_, facing_yaw) = ticks.player_look().pitch_yaw();
    let events = ticks.into_events();

    // 7. Settle the `player.*` slots for the dump: past any reload endpoint still
    //    unread, and with what the last tick's frame end changed. A `ticks: 0`
    //    run publishes only here.
    while publish_player_slots(&mut session.scripting) {}

    // 8. Serialize. Build the player summary and full document, then emit through
    //    the deterministic serializer so two identical runs are byte-identical.
    let player = {
        let registry_ref = registry.borrow();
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
    let json = to_deterministic_json(&doc)?;
    // Last, so a run that fails leaves no video at its output.
    #[cfg(feature = "capture")]
    if let Some(run) = capture_run {
        run.finish()?;
    }
    Ok(json)
}

fn active_level_tags_for_headless_install() -> Vec<String> {
    Vec::new()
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

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
