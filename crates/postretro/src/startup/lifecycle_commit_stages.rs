//! The commit's stages, in order: everything a level load runs once its checks
//! passed. Entity ids follow spawn order and network ids follow registration
//! order, so the order is load-bearing.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_run::CommitState;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_install_presentation::LevelSpritePass;
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use super::{
    lifecycle_world_archetypes as archetypes, lifecycle_world_data_script as data_script,
    lifecycle_world_entities as entities, lifecycle_world_level_load as level_load,
    lifecycle_world_models as models,
};

/// One stage. A call runs it whole, or one unit of it, and leaves nothing
/// borrowed.
pub(super) struct CommitStage {
    pub(super) name: &'static str,
    /// The log-line-C mark that closes with this stage. A stage without one is
    /// measured by the next that has one.
    pub(super) mark: Option<&'static str>,
    pub(super) reach: InstallReach,
    pub(super) body: StageBody,
}

/// How far an install goes; a stage runs in every install that reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum InstallReach {
    /// A renderer-less commit: the level and its collision, and Running.
    Level,
    /// The world the level places. No renderer needed.
    World,
    /// Everything, with the level's set published.
    Presented,
}

pub(super) enum StageBody {
    /// Renderer-free, over the world handles: a headless install runs it too.
    World(fn(&mut WorldInstallHandles<'_>, &mut WorldInstallState)),
    /// As `World`, one unit a call: its work grows with the level's entities.
    WorldUnits(fn(&mut WorldInstallHandles<'_>, &mut WorldInstallState) -> StageProgress),
    /// The model sweep: the one world stage whose models each caller supplies.
    Models,
    App(fn(&mut App, &mut CommitState)),
    /// As `App`, one unit a call.
    AppUnits(fn(&mut App, &mut CommitState) -> StageProgress),
}

const fn world(
    name: &'static str,
    mark: Option<&'static str>,
    run: fn(&mut WorldInstallHandles<'_>, &mut WorldInstallState),
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach: InstallReach::World,
        body: StageBody::World(run),
    }
}

const fn world_units(
    name: &'static str,
    mark: Option<&'static str>,
    run: fn(&mut WorldInstallHandles<'_>, &mut WorldInstallState) -> StageProgress,
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach: InstallReach::World,
        body: StageBody::WorldUnits(run),
    }
}

const fn app(
    name: &'static str,
    mark: Option<&'static str>,
    reach: InstallReach,
    run: fn(&mut App, &mut CommitState),
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach,
        body: StageBody::App(run),
    }
}

const fn app_units(
    name: &'static str,
    mark: Option<&'static str>,
    reach: InstallReach,
    run: fn(&mut App, &mut CommitState) -> StageProgress,
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach,
        body: StageBody::AppUnits(run),
    }
}

use InstallReach::{Level, Presented, World};

pub(super) const COMMIT_STAGES: &[CommitStage] = &[
    // Parity, the join seed and the relevel id publish here, once, unless they
    // went out when the bundle was ready.
    app("identity", None, Level, |app, state| {
        app.install_level_identity(state.pending_world());
        if !state.named_when_ready {
            app.name_installing_level(state.pending_world());
        }
    }),
    app("planar_mirror", None, Level, |app, state| {
        if let Some(view) = state.view.take() {
            app.adopt_bundle_mirror(state.pending_world(), view);
        }
    }),
    app("deferred_descriptors", None, Level, |app, _| {
        app.install_level_deferred_descriptors();
    }),
    app("gravity_and_navigation", None, Level, |app, state| {
        app.install_level_gravity_and_navigation(state.pending_world());
    }),
    app("presentation_resets", None, Level, |app, _| {
        app.reset_level_presentation();
    }),
    app(
        "set_publish",
        Some("set_publish"),
        Presented,
        |app, state| {
            app.publish_committed_set(state);
        },
    ),
    app("level_world", None, Level, |app, state| {
        app.install_level_world(state.take_world());
    }),
    // Light ids before the fog ids the world stages assign.
    app("light_bridge", None, Presented, |app, _| {
        app.install_level_light_bridge();
    }),
    app("collision", None, Level, |app, state| {
        if let Some(collision) = state.collision.take() {
            app.install_level_collision(collision);
        }
    }),
    world("presentation_context", None, |handles, _| {
        entities::reset_presentation_context(handles);
    }),
    world("volumes_and_links", None, |handles, _| {
        entities::spawn_volumes_and_links(handles);
    }),
    world("movers", Some("bridges_populated"), entities::spawn_movers),
    // Every placement's slot is taken here, before one spawns.
    world("placements", None, |handles, state| {
        entities::partition_placements(handles, state);
    }),
    world_units(
        "classname_dispatch",
        Some("classname_dispatch"),
        |handles, state| entities::dispatch_classnames(handles, state),
    ),
    // Before the level script runs, which asks the groups for their members.
    world("map_groups", None, |handles, state| {
        entities::install_groups(handles, state);
    }),
    world("data_script", None, |handles, _| {
        data_script::run_level_data_script(handles);
    }),
    world("trigger_bindings", Some("data_script"), |handles, state| {
        data_script::bind_level_triggers(handles, state)
    }),
    world("descriptors", None, |handles, state| {
        archetypes::read_descriptors(handles, state);
    }),
    world_units("archetype_sweep", None, |handles, state| {
        archetypes::sweep_archetypes(handles, state)
    }),
    world("boot_pawn", None, |handles, state| {
        archetypes::spawn_boot_pawn(handles, state);
    }),
    world_units("spawners", None, |handles, state| {
        archetypes::resolve_spawners(handles, state)
    }),
    world_units("traps", None, |handles, state| {
        archetypes::resolve_traps(handles, state)
    }),
    world("trigger_pools", None, archetypes::arm_trigger_pools),
    world(
        "spawner_models",
        Some("archetype_sweep"),
        |handles, state| archetypes::collect_spawner_models(handles, state),
    ),
    // After both dispatch sweeps, so the model sweep sees every mesh entity.
    world("model_tables", None, |handles, state| {
        models::reset_model_tables(handles, state);
    }),
    // Records its own marks.
    CommitStage {
        name: "model_install",
        mark: None,
        reach: Presented,
        body: StageBody::Models,
    },
    world_units(
        "model_bindings",
        Some("model_bindings"),
        models::bind_models,
    ),
    world("first_player_bind", None, |handles, state| {
        archetypes::bind_first_player(handles, state);
    }),
    world_units(
        "progress_membership",
        Some("progress_membership"),
        level_load::capture_progress,
    ),
    // Every placement is registered before `levelLoad` can address it.
    app_units(
        "host_registration",
        Some("host_registration"),
        World,
        |app, state| app.host_register_level_unit(&mut state.installed.pass, &mut state.registered),
    ),
    app(
        "sprite_collections",
        Some("sprite_collections"),
        Presented,
        |app, state| {
            state.count_sprites(app.install_level_sprite_collections(
                &state.prm_cache_root,
                state.role.suppress,
                LevelSpritePass::Install,
            ));
        },
    ),
    world("level_load", None, |handles, _| {
        level_load::fire_level_load(handles);
    }),
    world("progress_already_met", None, |handles, state| {
        level_load::fire_progress_already_met(handles, state);
    }),
    world(
        "level_load_models",
        Some("level_load_event"),
        |handles, _| level_load::bind_level_load_spawned_models(handles),
    ),
    // The same two registrations, for what `levelLoad` spawned.
    app(
        "level_load_registration",
        Some("level_load_registration"),
        World,
        |app, _| app.host_register_level(),
    ),
    app(
        "level_load_sprites",
        Some("level_load_sprites"),
        Presented,
        |app, state| {
            state.count_sprites(app.install_level_sprite_collections(
                &state.prm_cache_root,
                state.role.suppress,
                LevelSpritePass::AfterLevelLoad,
            ));
        },
    ),
    world("link_bindings", None, |handles, state| {
        level_load::build_link_bindings(handles, state);
    }),
    app("respawn_placements", None, World, |app, state| {
        app.publish_level_respawn_placements(&state.installed);
    }),
    app("teleporters", None, World, |app, _| {
        app.bind_level_teleporters();
    }),
    app("mover_navigation", None, World, |app, state| {
        app.install_level_mover_navigation(&mut state.installed);
    }),
    app("ghost_links", None, World, |app, _| {
        app.install_level_ghost_links();
    }),
    app("sky_controls", None, World, |app, _| {
        app.install_level_sky_controls();
    }),
    // The level's trees joined the tree set.
    app("accessibility_entry", None, World, |app, _| {
        app.level_session_mut().check_accessibility_entry();
    }),
    app("carried_lights", None, World, |app, state| {
        app.bind_level_carried_lights(&state.installed);
    }),
    app("tick_state", None, World, |app, state| {
        app.keep_level_install_state(&mut state.installed);
    }),
    app("install_warnings", None, World, |app, _| {
        app.warn_hosted_trigger_machine_local();
        app.warn_if_local_player_cannot_swim();
    }),
    // After the boot pawn spawns: drift reads its descriptor's terminal
    // velocity.
    app("fluid_drift", None, Level, |app, _| {
        app.resolve_fluid_surface_drift();
    }),
    // Every player starts unobserved: no edge memory carries from the previous
    // level.
    app("player_events", None, World, |app, _| {
        app.rebuild_player_events(false);
    }),
    app(
        "weapon_attachment",
        Some("post_load_bindings"),
        World,
        |app, _| app.attach_local_pawn_weapon(),
    ),
    // After `levelLoad`: it starts what that spawned too.
    app("installed_animations", None, World, |app, _| {
        app.start_level_animations();
    }),
    app("seams", None, World, |app, state| {
        state.installed.first_spawn = app.install_level_seams(state.installed.first_spawn);
    }),
    app("spawn_pose_hints", None, World, |app, _| {
        app.send_install_spawn_pose_hints();
    }),
    app("camera_pose", Some("camera_pose"), World, |app, state| {
        app.install_level_camera_pose(state.installed.first_spawn);
        app.check_presented_pose(state.hold.as_ref().and_then(|hold| hold.pose));
    }),
    app("fog_masks", Some("fog_masks"), Presented, |app, state| {
        app.install_level_fog_masks(state.fog_masks);
    }),
    app(
        "level_sounds",
        Some("audio_load"),
        Presented,
        |app, state| {
            if let Some(sounds) = state.sounds.take() {
                app.install_level_sounds(sounds);
            }
        },
    ),
    app("level_clocks", None, World, |app, _| {
        app.presentation.script_time = 0.0;
        // Level-relative like `script_time`. The scale is engine config, not
        // level state, so it stays.
        app.presentation.anim_time = 0.0;
    }),
    // After the model install: an entry only a released level held stays
    // hittable until the miss fallback ran.
    app("model_cache_sweep", None, Presented, |app, state| {
        app.sweep_committed_model_cache(&mut state.report);
    }),
    // A level tree drawing a loading-only image keeps it loaded.
    app("loading_images", None, Level, |app, _| {
        app.promote_level_tree_images();
    }),
    // What streamed into the held set is the running level's from here.
    app(
        "streaming_sessions",
        Some("streaming_sessions"),
        Presented,
        |app, state| app.promote_committed_streaming(state.set),
    ),
    app(
        "enter_running",
        Some("enter_running"),
        Level,
        |app, state| {
            if let Some(hold) = state.hold.take() {
                app.finish_level_entry(hold);
            }
        },
    ),
];
