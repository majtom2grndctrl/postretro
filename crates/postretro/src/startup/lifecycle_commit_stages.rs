//! The commit's stages, in order: everything a level load runs once its checks
//! passed. Entity ids follow spawn order and network ids follow registration
//! order, so the order is load-bearing.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_run::CommitState;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use super::{
    lifecycle_world_archetypes as archetypes, lifecycle_world_data_script as data_script,
    lifecycle_world_entities as entities, lifecycle_world_level_load as level_load,
    lifecycle_world_models as models,
};
use crate::startup::commit_edge::LevelEntry;

/// One stage. A call runs it whole, or one unit of it, and leaves nothing
/// borrowed.
pub(super) struct CommitStage {
    pub(super) name: &'static str,
    /// The log-line-C mark that closes with this stage. A stage without one is
    /// measured by the next that has one.
    pub(super) mark: Option<&'static str>,
    pub(super) reach: InstallReach,
    pub(super) on_swap: OnSwap,
    pub(super) body: StageBody,
}

/// The stage that fires `levelLoad`.
pub(super) const LEVEL_LOAD: &str = "level_load";

/// Where a stage runs in a commit that swaps levels while the players watch. A
/// commit behind a loading screen runs the list once, whole, whatever this says.
///
/// The swap frame takes what its own tick and draw read. The stepper's frames
/// take the rest a few units at a time, up to `levelLoad`. The last frame arms
/// the level: `levelLoad`, everything that must follow it, and whatever a peer
/// or a reaction of this level's could notice sooner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnSwap {
    Frame,
    /// The swap frame takes the share of the placements in the cells it draws,
    /// the stepper the others'.
    FrameThenStepper,
    /// As above, but the other share waits for `levelLoad`.
    FrameThenArming,
    Stepper,
    Arming,
}

/// The parts of a swap's commit, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SwapPart {
    Frame,
    Stepper,
    Arming,
}

/// How much of a stage one part of a commit runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StageShare {
    #[default]
    Whole,
    /// What the placements in the swap frame's cells need, those alone.
    SwapFrame,
    /// What the swap frame's share left, and what the stage does once.
    Rest,
}

impl SwapPart {
    pub(super) fn next(self) -> Option<Self> {
        match self {
            Self::Frame => Some(Self::Stepper),
            Self::Stepper => Some(Self::Arming),
            Self::Arming => None,
        }
    }
}

impl OnSwap {
    /// What `part` runs of the stage, if any of it.
    pub(super) fn share_in(self, part: SwapPart) -> Option<StageShare> {
        use {OnSwap as On, SwapPart as Part};
        match (self, part) {
            (On::Frame, Part::Frame)
            | (On::Stepper, Part::Stepper)
            | (On::Arming, Part::Arming) => Some(StageShare::Whole),
            (On::FrameThenStepper | On::FrameThenArming, Part::Frame) => {
                Some(StageShare::SwapFrame)
            }
            (On::FrameThenStepper, Part::Stepper) | (On::FrameThenArming, Part::Arming) => {
                Some(StageShare::Rest)
            }
            _ => None,
        }
    }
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
    on_swap: OnSwap,
    run: fn(&mut WorldInstallHandles<'_>, &mut WorldInstallState),
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach: InstallReach::World,
        on_swap,
        body: StageBody::World(run),
    }
}

const fn world_units(
    name: &'static str,
    mark: Option<&'static str>,
    on_swap: OnSwap,
    run: fn(&mut WorldInstallHandles<'_>, &mut WorldInstallState) -> StageProgress,
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach: InstallReach::World,
        on_swap,
        body: StageBody::WorldUnits(run),
    }
}

const fn app(
    name: &'static str,
    mark: Option<&'static str>,
    reach: InstallReach,
    on_swap: OnSwap,
    run: fn(&mut App, &mut CommitState),
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach,
        on_swap,
        body: StageBody::App(run),
    }
}

const fn app_units(
    name: &'static str,
    mark: Option<&'static str>,
    reach: InstallReach,
    on_swap: OnSwap,
    run: fn(&mut App, &mut CommitState) -> StageProgress,
) -> CommitStage {
    CommitStage {
        name,
        mark,
        reach,
        on_swap,
        body: StageBody::AppUnits(run),
    }
}

use InstallReach::{Level, Presented, World};
use OnSwap::{Arming, Frame, FrameThenArming, FrameThenStepper, Stepper};

pub(super) const COMMIT_STAGES: &[CommitStage] = &[
    app("identity", None, Level, Frame, |app, state| {
        app.install_level_identity(state.pending_world());
    }),
    // Parity, the join seed and the relevel id publish here, once, unless they
    // went out when the bundle was ready. A swap's level is named once every
    // placement is registered.
    app("level_name", None, Level, Arming, |app, state| {
        if !state.named_when_ready {
            app.name_installing_level(state.content_digest, state.installed.entry);
        }
    }),
    app("planar_mirror", None, Level, Frame, |app, state| {
        if let Some(view) = state.view.take() {
            app.adopt_bundle_mirror(state.pending_world(), view);
        }
    }),
    app("deferred_descriptors", None, Level, Frame, |app, _| {
        app.install_level_deferred_descriptors();
    }),
    app("gravity", None, Level, Frame, |app, state| {
        app.install_level_gravity(state.pending_world());
    }),
    // Nothing of a swapped level paths before it arms, and what stands reads its
    // height from the navmesh itself.
    app("navigation", None, Level, Stepper, |app, state| {
        app.install_level_navigation(state.world());
    }),
    app("presentation_resets", None, Level, Frame, |app, state| {
        app.clear_what_the_last_level_showed(state.installed.entry);
    }),
    app(
        "set_publish",
        Some("set_publish"),
        Presented,
        Frame,
        |app, state| {
            app.publish_committed_set(state);
        },
    ),
    app("level_world", None, Level, Frame, |app, state| {
        app.install_level_world(state.take_world());
        app.note_what_a_swap_carried(&mut state.installed);
    }),
    // Light ids before the fog ids the world stages assign.
    app("light_bridge", None, Presented, Frame, |app, _| {
        app.install_level_light_bridge();
    }),
    app("collision", None, Level, Frame, |app, state| {
        if let Some(collision) = state.collision.take() {
            app.install_level_collision(collision);
        }
    }),
    world("presentation_context", None, Frame, |handles, state| {
        entities::reset_presentation_context(handles, state.entry);
    }),
    world("volumes_and_links", None, Frame, |handles, _| {
        entities::spawn_volumes_and_links(handles);
    }),
    world(
        "movers",
        Some("bridges_populated"),
        Frame,
        entities::spawn_movers,
    ),
    // Every placement's slot is taken here, before one spawns.
    world("placements", None, Frame, |handles, state| {
        entities::partition_placements(handles, state);
    }),
    world_units(
        "classname_dispatch",
        Some("classname_dispatch"),
        FrameThenStepper,
        |handles, state| entities::dispatch_classnames(handles, state),
    ),
    // Before the level script runs, which asks the groups for their members.
    world("map_groups", None, Stepper, |handles, state| {
        entities::install_groups(handles, state);
    }),
    // Across a swap the mod's own reactions go on: composed alone here, and with
    // the level's when that acts.
    world("mod_set", None, Frame, |handles, state| {
        data_script::compose_mod_set(handles, state);
    }),
    world("data_script", None, Stepper, |handles, state| {
        data_script::run_level_data_script(handles, state);
    }),
    world("level_set", None, Arming, |handles, state| {
        data_script::compose_level_set(handles, state);
    }),
    world(
        "trigger_bindings",
        Some("data_script"),
        Arming,
        |handles, state| data_script::bind_level_triggers(handles, state),
    ),
    world("descriptors", None, Frame, |handles, state| {
        archetypes::read_descriptors(handles, state);
    }),
    world_units(
        "archetype_sweep",
        None,
        FrameThenStepper,
        |handles, state| archetypes::sweep_archetypes(handles, state),
    ),
    world("boot_pawn", None, Frame, |handles, state| {
        archetypes::spawn_boot_pawn(handles, state);
    }),
    world_units("spawners", None, FrameThenStepper, |handles, state| {
        archetypes::resolve_spawners(handles, state)
    }),
    // Before the model tables, which see every mesh entity of the swap frame.
    world("dropped_weapons", None, Frame, |handles, state| {
        archetypes::put_back_dropped_weapons(handles, state);
    }),
    world_units("traps", None, Stepper, |handles, state| {
        archetypes::resolve_traps(handles, state)
    }),
    // A swapped level is held from its swap frame to here. The stages before
    // this one touch no entity of it.
    app("level_let_go", None, Level, Arming, |app, _| {
        app.let_swapped_level_go();
    }),
    world("trigger_pools", None, Arming, archetypes::arm_trigger_pools),
    world(
        "spawner_models",
        Some("archetype_sweep"),
        Stepper,
        |handles, state| archetypes::collect_spawner_models(handles, state),
    ),
    // After both dispatch sweeps, so the model sweep sees every mesh entity.
    world("model_tables", None, Frame, |handles, state| {
        models::reset_model_tables(handles, state);
    }),
    // Records its own marks.
    CommitStage {
        name: "model_install",
        mark: None,
        reach: Presented,
        on_swap: FrameThenStepper,
        body: StageBody::Models,
    },
    world_units(
        "model_bindings",
        Some("model_bindings"),
        FrameThenStepper,
        models::bind_models,
    ),
    // The boot pawn already holds its weapons; this times them by their clips,
    // which the swap frame has. An NPC's attack waits for its own model.
    world("strike_timings", None, FrameThenStepper, |handles, _| {
        models::time_strikes(handles);
    }),
    // The bind evaluates the player's layers and weapon speeds, which may read them.
    app("carried_numbers", None, World, Frame, |app, state| {
        if state.installed.entry == LevelEntry::SeamSwap {
            app.hand_over_numbers();
        }
    }),
    world("first_player_bind", None, Frame, |handles, state| {
        archetypes::bind_first_player(handles, state);
    }),
    // The weapons it holds are timed: what the player had under way goes on in
    // them.
    app("carried_player", None, World, Frame, |app, state| {
        if state.installed.entry == LevelEntry::SeamSwap {
            state.installed.carried = app.hand_over_swap_carry();
        }
    }),
    world_units(
        "progress_membership",
        None,
        Stepper,
        level_load::capture_progress,
    ),
    world(
        "progress_subscriptions",
        Some("progress_membership"),
        Arming,
        level_load::subscribe_progress,
    ),
    // Every placement is registered before `levelLoad` can address it.
    app_units(
        "host_registration",
        Some("host_registration"),
        World,
        Stepper,
        |app, state| app.host_register_level_unit(&mut state.installed.pass, &mut state.registered),
    ),
    app(
        "sprite_collections",
        Some("sprite_collections"),
        Presented,
        Frame,
        |app, state| {
            state.report.sprite_created =
                app.install_level_sprite_collections(&state.prm_cache_root);
        },
    ),
    // A wait `levelLoad` enrolls counts from here: a swapped level has ticked
    // since its first frame, one behind a loading screen never.
    app("level_tick", None, World, Arming, |app, _| {
        let session = app.level_session_mut();
        session.scripting.scheduler.restart_level_clock();
    }),
    // Everything the run remembers of the level is back in it. Saves read it from
    // the level from here on, `levelLoad`'s own among them.
    app("run_memory", None, World, Arming, |app, _| {
        app.note_level_plays();
    }),
    // What `levelLoad` spawns stands in slot order after the placements.
    world("free_slots", None, Arming, |handles, _| {
        level_load::free_slots(handles);
    }),
    world(LEVEL_LOAD, None, Arming, |handles, _| {
        level_load::fire_level_load(handles);
    }),
    world("progress_already_met", None, Arming, |handles, state| {
        level_load::fire_progress_already_met(handles, state);
    }),
    // Before the stages that dress what `levelLoad` spawned: these may too.
    world("held_commands", None, Arming, |handles, _| {
        level_load::run_commands_that_waited(handles);
    }),
    world(
        "level_load_models",
        Some("level_load_event"),
        Arming,
        |handles, _| level_load::bind_level_load_spawned_models(handles),
    ),
    // The same registration, for what `levelLoad` spawned.
    app(
        "level_load_registration",
        Some("level_load_registration"),
        World,
        Arming,
        |app, _| app.host_register_level(),
    ),
    world("link_bindings", None, Arming, |handles, state| {
        level_load::build_link_bindings(handles, state);
    }),
    app("respawn_placements", None, World, Frame, |app, state| {
        app.publish_level_respawn_placements(&state.installed);
    }),
    app("teleporters", None, World, Arming, |app, _| {
        app.bind_level_teleporters();
    }),
    app("mover_navigation", None, World, Arming, |app, state| {
        app.install_level_mover_navigation(&mut state.installed);
    }),
    // A link in view draws its ghosts on the swap frame. A state `levelLoad` gives
    // one later is recorded as any change is.
    app("ghost_links", None, World, Frame, |app, _| {
        app.install_level_ghost_links();
    }),
    app("sky_controls", None, World, Frame, |app, _| {
        app.install_level_sky_controls();
    }),
    app("surfaces", None, Level, Frame, |app, _| {
        app.install_level_surfaces();
    }),
    // The level's trees joined the tree set.
    app("accessibility_entry", None, World, Arming, |app, _| {
        app.level_session_mut().check_accessibility_entry();
    }),
    app("carried_lights", None, World, Frame, |app, state| {
        app.bind_level_carried_lights(&state.installed);
    }),
    app("tick_state", None, World, Frame, |app, state| {
        app.keep_level_install_state(&mut state.installed);
    }),
    app("tick_bindings", None, World, Arming, |app, state| {
        app.keep_level_bindings(&mut state.installed);
    }),
    app("install_warnings", None, World, Arming, |app, _| {
        app.warn_hosted_trigger_machine_local();
        app.warn_if_local_player_cannot_swim();
    }),
    // After the boot pawn spawns: drift reads its descriptor's terminal
    // velocity.
    app("fluid_drift", None, Level, Frame, |app, _| {
        app.resolve_fluid_surface_drift();
    }),
    app("mod_player_events", None, World, Frame, |app, state| {
        if state.installed.entry == LevelEntry::SeamSwap {
            app.rebuild_player_events(true);
        }
    }),
    // Behind a loading screen every player starts unobserved: no edge memory
    // carries from the previous level.
    app("player_events", None, World, Arming, |app, state| {
        app.rebuild_player_events(state.installed.entry == LevelEntry::SeamSwap);
    }),
    app(
        "weapon_attachment",
        Some("post_load_bindings"),
        World,
        Frame,
        |app, _| app.attach_local_pawn_weapon(),
    ),
    // After `levelLoad`: it starts what that spawned too.
    app(
        "installed_animations",
        None,
        World,
        FrameThenArming,
        |app, _| {
            app.start_level_animations();
        },
    ),
    app("seams", None, World, Frame, |app, state| {
        let arrived_at = app.install_level_seams();
        if arrived_at.is_some() {
            state.installed.first_spawn = arrived_at;
        } else {
            // One who takes a start goes on from no seam.
            state.installed.carried.eye_travel = Vec3::ZERO;
        }
        app.hand_over_body(&state.installed.carried, arrived_at.is_some());
    }),
    app("spawn_pose_hints", None, World, Arming, |app, state| {
        app.send_install_spawn_pose_hints(state.installed.entry);
    }),
    app(
        "camera_pose",
        Some("camera_pose"),
        World,
        Frame,
        |app, state| {
            app.install_level_camera_pose(state.installed.first_spawn);
            app.check_presented_pose(state.hold.as_ref().and_then(|hold| hold.pose));
            app.keep_eye_travelling(state.installed.carried.eye_travel);
        },
    ),
    app(
        "fog_masks",
        Some("fog_masks"),
        Presented,
        Frame,
        |app, state| {
            app.install_level_fog_masks(state.fog_masks);
        },
    ),
    app(
        "level_sounds",
        Some("audio_load"),
        Presented,
        Frame,
        |app, state| {
            if let Some(sounds) = state.sounds.take() {
                app.install_level_sounds(sounds);
            }
        },
    ),
    // What the players watch across a swap goes on at its own time.
    app("level_clocks", None, World, Frame, |app, state| {
        if state.installed.entry.restarts_clocks() {
            app.restart_presentation_clocks();
        }
    }),
    // After the model install: an entry only a released level held stays
    // hittable until the miss fallback ran.
    app(
        "model_cache_sweep",
        None,
        Presented,
        Arming,
        |app, state| {
            app.sweep_committed_model_cache(&mut state.report);
        },
    ),
    // A level tree drawing a loading-only image keeps it loaded.
    app("loading_images", None, Level, Arming, |app, _| {
        app.promote_level_tree_images();
    }),
    // What streamed into the held set is the running level's from here.
    app(
        "streaming_sessions",
        Some("streaming_sessions"),
        Presented,
        Frame,
        |app, state| app.promote_committed_streaming(state.set),
    ),
    app(
        "enter_running",
        Some("enter_running"),
        Level,
        Arming,
        |app, state| {
            let Some(hold) = state.hold.take() else {
                return;
            };
            match state.installed.entry {
                LevelEntry::LoadingScreen => app.finish_level_entry(hold),
                LevelEntry::SeamSwap => app.finish_swapped_level(),
            }
        },
    ),
];
