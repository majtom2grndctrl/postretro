//! What ends with a level: every item its unload clears, and whether a swap
//! through a seam keeps it. The unload does what this table says and nothing
//! else, so an item with no row outlives its level.
//! See: context/lib/boot_sequence.md §4 (Unload) · context/lib/entity_model.md
//! §7e (What a swap keeps)

use glam::Vec3;
use postretro_ui::modal_stack::ScopeTier;

use crate::App;
use crate::app::level_retirement::RetiredLevel;
use crate::camera::Camera;
use crate::frame_timing::InterpolableState;
use crate::session::Session;
use crate::session::level_streaming::LevelStreaming;
use crate::startup::commit_edge::LevelEntry;
use crate::trigger_bindings::TriggerBindingTable;
use crate::trigger_pools::TriggerPoolInstallReport;

/// A level on its way out.
pub(super) struct Leaving<'a> {
    /// The seam its players cross, if they left it by one.
    pub(super) seam: Option<&'a str>,
    /// This machine's players or its host's left it by a seam.
    pub(super) through_seam: bool,
    /// How they enter the next one.
    pub(super) next: LevelEntry,
    /// Its pawns are players', whose state their seats carry on.
    pub(super) harvest: bool,
    /// What the level only held, for the unload to free.
    pub(super) retired: RetiredLevel,
}

type Step = fn(&mut App, &mut Leaving<'_>);

/// When an item is cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    /// The level unloads.
    Unload,
    /// It unloads, or the platform takes the surface it is drawn on.
    UnloadOrSuspend,
    /// The next one installs: the frames with no level may still read it.
    Install,
}

/// What becomes of an item when another level swaps in through a seam. Behind a
/// loading screen every item is cleared.
enum OnSwap {
    /// It goes on. The step does what that takes in place of the clear.
    Keep(Step),
    /// It goes on with a player on their feet. One who is dead or down stands up in
    /// the next level as at any level change, so there it is cleared.
    KeepAlive(Step),
    /// Cleared, as a rule of its own says.
    Drop,
    /// Cleared, since no rule names it: a swap follows a classic crossing.
    AsClassic,
}

struct Row {
    /// Named only in the table: a row says what its step clears.
    #[cfg_attr(not(test), allow(dead_code))]
    item: &'static str,
    when: When,
    clear: Step,
    on_swap: OnSwap,
}

impl Row {
    const fn new(item: &'static str, clear: Step, on_swap: OnSwap) -> Self {
        Self {
            item,
            when: When::Unload,
            clear,
            on_swap,
        }
    }

    const fn at(mut self, when: When) -> Self {
        self.when = when;
        self
    }
}

const fn keep(item: &'static str, clear: Step, instead: Step) -> Row {
    Row::new(item, clear, OnSwap::Keep(instead))
}

const fn keep_alive(item: &'static str, clear: Step, instead: Step) -> Row {
    Row::new(item, clear, OnSwap::KeepAlive(instead))
}

const fn dropped(item: &'static str, clear: Step) -> Row {
    Row::new(item, clear, OnSwap::Drop)
}

const fn classic(item: &'static str, clear: Step) -> Row {
    Row::new(item, clear, OnSwap::AsClassic)
}

/// Nothing: the item stands as it is.
fn left_alone(_: &mut App, _: &mut Leaving<'_>) {}

/// Nothing: what holds the item is another row's to clear.
fn with_another_row(_: &mut App, _: &mut Leaving<'_>) {}

fn in_session(app: &mut App, clear: impl FnOnce(&mut Session)) {
    // A platform suspend may come before there is one.
    if let Some(session) = app.session.as_mut() {
        clear(session);
    }
}

use When::{Install, UnloadOrSuspend};

/// Every item, in the order they go.
const UNLOAD: &[Row] = &[
    // While all that the players hold still stands, for the seats and the run to
    // take it with what these do.
    classic("what a sale still does", |app, _| app.hear_waiting_sales()),
    // While its seams still stand.
    keep(
        "sky controls",
        |app, leaving| {
            if leaving.seam.is_some() {
                let time = app.presentation.script_time;
                app.leave_sky_controls_to_crossing(time);
            }
            app.presentation.sky_controls = Default::default();
        },
        |app, _| {
            app.leave_sky_controls_to_crossing(0.0);
            app.presentation.sky_controls = Default::default();
        },
    )
    .at(UnloadOrSuspend),
    // A level part-way through its swap goes as a whole one does.
    classic("a swap not whole yet", |app, _| {
        app.abandon_level_swap("unload");
    }),
    classic("the CPU timing window", |app, _| {
        app.cpu_timer.level_changed();
    }),
    classic("the level named to peers", |app, _| {
        app.clear_net_level_parity();
    }),
    classic("a client's record of its host's level", |app, _| {
        in_session(app, |session| {
            if let Some(endpoint) = session.net_endpoint.as_mut() {
                endpoint.reset_level_scoped_client_state(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                );
            }
        });
    }),
    classic("assist holds", |app, _| app.client_assist.reset()),
    // No world-anchored sound outlives its level or follows an entity id into
    // the next one.
    keep(
        "voices in the world",
        |app, _| {
            in_session(app, |session| {
                if let Some(audio) = session.audio.as_mut() {
                    audio.fade_out_positional();
                }
            });
        },
        |app, leaving| app.take_voices_through(leaving.seam.unwrap_or_default()),
    ),
    // For a frame that draws the next level before a tick of it ran. The camera's
    // row takes both ticks.
    keep_alive(
        "the eye's travel between ticks",
        with_another_row,
        |app, leaving| app.put_eye_travel_by(leaving.seam.unwrap_or_default()),
    ),
    // While its seams still stand, for a vault to be mapped through.
    keep_alive(
        "a player's movement timers",
        with_another_row,
        |app, leaving| app.put_body_by(leaving.seam.unwrap_or_default()),
    ),
    classic("the level's sounds", |app, _| {
        in_session(app, |session| {
            if let Some(audio) = session.audio.as_mut() {
                audio.release_level_sounds();
            }
        });
    }),
    classic("the level's GPU resources", |app, leaving| {
        let renderer = app.renderer.as_mut();
        leaving.retired.set = renderer.and_then(|renderer| renderer.take_level_resources());
    }),
    // Its sessions, manifests and retained file go now, not at the next
    // install. A load beside it, and the threads both read through, stay.
    classic("the level's streaming load", |app, _| {
        in_session(app, |session| {
            if let Some(set) = session.streaming.running().map(LevelStreaming::set) {
                session.streaming.release(set);
            }
        });
    }),
    classic("a set its commit had not published", |app, _| {
        app.release_committing_set();
    }),
    classic("respawn requests and placements", |app, _| {
        in_session(app, |session| {
            crate::respawn_placements::clear_for_level_unload(&session.scripting.script_ctx);
        });
    }),
    // The bound pair table is the descriptor set's, and stays.
    classic("assist progress", |app, _| {
        in_session(app, |session| session.assist_state.clear_for_level_unload());
    }),
    classic(
        "queued teleporter, ghost link and seam changes",
        |app, _| {
            in_session(app, |session| {
                let script_ctx = &session.scripting.script_ctx;
                script_ctx.pending_teleporter_mutations.borrow_mut().clear();
                script_ctx.pending_ghost_link_commands.borrow_mut().clear();
                script_ctx.pending_seam_mutations.borrow_mut().clear();
            });
        },
    ),
    classic("the level's world and navigation", |app, leaving| {
        leaving.retired.world = app.level.take();
        leaving.retired.world_row = app.level_data_row.take();
        leaving.retired.navigation = app.nav_graph.take();
    }),
    classic("teleport sounds not played yet", |app, _| {
        app.pending_teleport_sounds.clear();
    }),
    // The bus returns to the manifest's profile.
    classic("ghost audio a script set", |app, _| {
        app.drop_script_ghost_audio()
    }),
    // Attack turns and running attack pools name its entities.
    classic("what its NPCs were deciding and firing", |app, _| {
        app.ai_runtime.cancel_weapon_activations();
        app.ai_runtime.clear_level_state();
    })
    .at(UnloadOrSuspend),
    // Particles name their collections as this level registered them, and the
    // renderer that holds the art goes with the surface.
    dropped("particles and what emits them", |app, _| {
        let presentation = &mut app.presentation;
        presentation.particle_render.reset_for_level();
        presentation.emitter_bridge.clear();
        presentation.particle_pool.clear();
        presentation.impact_particle_requests.clear();
    })
    .at(UnloadOrSuspend),
    keep_alive(
        "a player's weapons at work",
        |app, _| {
            in_session(app, |session| {
                postretro_sim::weapon::execution::cancel_weapon_activations(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                );
            });
        },
        |app, _| app.put_weapons_by(),
    )
    .at(UnloadOrSuspend),
    // These go with every other entity.
    keep_alive(
        "a mod's numbers on a player and their weapons",
        with_another_row,
        |app, _| app.put_numbers_by(),
    ),
    keep_alive("a player's statuses", with_another_row, |app, _| {
        app.put_statuses_by();
    }),
    classic("script command diagnostics", |app, _| {
        in_session(app, |session| session.scripting.command_diagnostics.clear());
    })
    .at(UnloadOrSuspend),
    classic("movers due to close", |app, _| {
        in_session(app, |session| session.scripting.auto_close_timers.clear());
    })
    .at(UnloadOrSuspend),
    classic("what a script may spawn", |app, _| {
        in_session(app, |session| session.scripting.spawn_context.clear());
    })
    .at(UnloadOrSuspend),
    // The commit binds the mod's again.
    classic("store accumulators' bindings", |app, _| {
        in_session(app, |session| {
            session.scripting.slot_accumulator_bindings.clear();
        });
    })
    .at(UnloadOrSuspend),
    // Each holds this level's entity ids and a copy of a body. The clear warns
    // of how many it dropped.
    dropped("sequences parked on a `wait`", |app, _| {
        in_session(app, |session| session.scripting.scheduler.clear());
    })
    .at(UnloadOrSuspend),
    classic("clip marks skipped", |app, _| {
        in_session(app, |session| {
            let skips = &session.scripting.script_ctx.clip_mark_skips;
            skips.borrow_mut().clear();
        });
    })
    .at(UnloadOrSuspend),
    classic("sales not yet reported", |app, _| {
        in_session(app, |session| {
            session.scripting.script_ctx.sales.borrow_mut().clear();
        });
    })
    .at(UnloadOrSuspend),
    // A press as the level ends asks nothing of the next one.
    classic("what players asked for", |app, _| {
        in_session(app, |session| {
            session.scripting.script_ctx.asks.borrow_mut().clear();
        });
    })
    .at(UnloadOrSuspend),
    classic("impact policies' events", |app, _| {
        in_session(app, |session| {
            session.scripting.impact_policy_runtime.clear_level_events();
        });
    })
    .at(UnloadOrSuspend),
    // While its items and the weapons on its floor still stand, for the run's next
    // save.
    classic("what the run remembers of it", |app, _| {
        in_session(app, crate::session::saves::remember_level_left);
    })
    .at(UnloadOrSuspend),
    classic("trigger volumes and touches", |app, _| {
        in_session(app, |session| {
            session.trigger_volume_bridge.clear();
            session.trigger_system.clear();
            let registry = &session.scripting.script_ctx.registry;
            registry.borrow_mut().forget_bodies_inside();
            session.touch_system.clear();
        });
    })
    .at(UnloadOrSuspend),
    // Held buttons, and the selection's cursor, dwell and last slot.
    keep_alive(
        "held gameplay input",
        |app, _| {
            in_session(app, |session| {
                session.gameplay_input_latch.clear();
                let hud = &mut session.scripting.player_hud_state;
                hud.set_pending_weapon_slot(None);
                hud.set_press_prompts(Default::default());
                session.input_system.set_teammate_in_reach(false);
            });
        },
        left_alone,
    )
    .at(UnloadOrSuspend),
    classic("collision and movers", |app, leaving| {
        leaving.retired.collision = std::mem::take(&mut app.collision_world);
        leaving.retired.mover_colliders = std::mem::take(&mut app.kinematic_mover_colliders);
        app.kinematic_mover_tick_states.clear();
        app.mover_yaw_carry_ground = postretro_foundation::GroundRef::Airborne;
    })
    .at(UnloadOrSuspend),
    classic("fog and emissive volumes", |app, _| {
        app.presentation.fog_volume_bridge.clear();
        app.presentation.emissive_volume_bridge.clear();
    })
    .at(UnloadOrSuspend),
    // The next install restarts the animation clock, which would leave their
    // start times in the future. A swap's does not, and its first player takes
    // over the glows of the one before.
    keep_alive(
        "model glows",
        |app, _| app.presentation.model_glow.clear(),
        left_alone,
    )
    .at(UnloadOrSuspend),
    keep_alive(
        "the local player's weapon clips",
        |app, _| app.presentation.weapon_actions.clear_level(),
        left_alone,
    )
    .at(UnloadOrSuspend),
    // They index this level's models.
    classic("poses clips fade out of", |app, _| {
        app.presentation.forget_fades();
    })
    .at(UnloadOrSuspend),
    classic(
        "what draws its meshes, movers, fluids and mirror",
        |app, _| {
            app.presentation.mesh_render.clear();
            app.presentation.kinematic_mover_render.clear();
            app.presentation.fluid_surface_render.clear();
            app.presentation.planar_render.clear();
        },
    )
    .at(UnloadOrSuspend),
    classic("trigger and teleporter bindings", |app, _| {
        app.trigger_bindings = TriggerBindingTable::default();
        app.teleporter_bindings = Default::default();
    })
    .at(UnloadOrSuspend),
    classic("its seams and the way through them", |app, _| {
        app.seam_stage = Default::default();
        app.eye_cells = Default::default();
        app.seam_transition = Default::default();
        app.seam_bindings = Default::default();
    })
    .at(UnloadOrSuspend),
    classic("what the item points' takes fire", |app, _| {
        app.item_points = Default::default();
    })
    .at(UnloadOrSuspend),
    classic("ghost links and what they draw", |app, _| {
        app.presentation.ghost_links = Default::default();
        app.presentation.ghost_render.clear();
        app.presentation.mover_ghost_render.clear();
        app.presentation.billboard_ghost_render.clear();
    })
    .at(UnloadOrSuspend),
    classic("its surfaces", |app, _| {
        app.presentation.surfaces = Default::default();
    })
    .at(UnloadOrSuspend),
    #[cfg(all(debug_assertions, feature = "dev-tools"))]
    classic("the sky's live preview", |app, _| app.sky_preview = None).at(UnloadOrSuspend),
    // The mod's go on from what they last saw, so one met before the swap fires
    // nothing after it. The commit drops the level's as it composes the set.
    keep(
        "what player events saw",
        |app, _| app.player_events = Default::default(),
        left_alone,
    )
    .at(UnloadOrSuspend),
    classic("the trigger pool report", |app, _| {
        app.trigger_pool_report = TriggerPoolInstallReport::default();
    })
    .at(UnloadOrSuspend),
    // No client swaps: none of these has anything in it when one does.
    classic("a client's own weapon and shots", |app, _| {
        app.client_fire_resolutions.clear();
        app.client_predicted_shots.clear();
        app.client_weapon.clear();
        app.active_slot_resync.reset();
        app.observer_weapon_cues.clear();
        app.client_reload_edges = Default::default();
        app.client_overheat_edges = Default::default();
    })
    .at(UnloadOrSuspend),
    classic("the NPC scheduler", |app, _| app.npc_scheduler = None),
    // Nothing may resolve against its fluids, nor drift by them.
    classic("environment volumes and their fluids", |app, _| {
        app.environment_volumes = postretro_collision::EnvironmentVolumes::empty();
        app.fluid_surface_drift.clear();
    }),
    // The next level's fluids say where they go from here. A suspend clears them
    // too, by itself.
    keep(
        "the tint and muffling of an eye under a fluid",
        |app, _| app.clear_fluid_eye_presentation(),
        |app, _| app.presentation.fluid_eye.pass_seam(),
    ),
    // Their entities go below, and a stale id must never be targeted again.
    #[cfg(feature = "dev-tools")]
    classic("the debug chase agent and outlines", |app, _| {
        app.debug_chase_agent = None;
        app.blocking_volume_outlines.clear();
    }),
    classic("its lights", |app, _| app.presentation.light_bridge.clear()),
    classic("presentation overrides", |app, _| {
        in_session(app, |session| {
            let overrides = &session.scripting.script_ctx.presentation_overrides;
            overrides.borrow_mut().clear();
        });
    }),
    classic("its models' clips and hit zones", |app, _| {
        in_session(app, |session| {
            session.mesh_clip_tables.clear();
            session.hit_zone_store.clear();
        });
    }),
    classic("kill progress and deaths not told yet", |app, _| {
        in_session(app, |session| {
            session.progress_tracker.clear();
            session.pending_death_events.clear();
        });
    }),
    // As player events above.
    keep(
        "what crossings saw",
        |app, _| in_session(app, |session| session.crossing_detector.clear()),
        left_alone,
    ),
    // Every role: no player counts survive their level. A swap's players are
    // the same, and its first frame reads their rows as its commit writes them.
    keep(
        "session player counts and rows",
        |app, _| {
            in_session(app, |session| {
                session.session_players.end_level(
                    session.seat_table.as_mut(),
                    &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                );
            });
        },
        |app, _| in_session(app, |session| session.session_players.swap_level()),
    ),
    // The level's references go either way. The mod's stay, and read 0 until
    // the next level's first tick writes them, or on a swap what they read.
    keep(
        "what `occupancy` reads",
        |app, _| {
            in_session(app, |session| {
                let slots = &mut session.scripting.script_ctx.slot_table.borrow_mut();
                session.occupancy_families.unload_level(slots);
            });
        },
        |app, _| {
            in_session(app, |session| {
                let slots = &mut session.scripting.script_ctx.slot_table.borrow_mut();
                session.occupancy_families.swap_level_out(slots);
            });
        },
    ),
    // The commit composes the mod's again.
    classic("the active reactions and crossings", |app, _| {
        in_session(app, |session| {
            session
                .scripting
                .script_ctx
                .data_registry
                .borrow_mut()
                .clear();
        });
    }),
    // Each seat takes its pawn's health and inventory first. The state name it
    // takes too goes below: the next level enters `initial`.
    classic("every entity", |app, leaving| {
        let harvest = leaving.harvest;
        in_session(app, |session| {
            let script_ctx = &session.scripting.script_ctx;
            if harvest && let Some(seats) = session.seat_table.as_mut() {
                seats.harvest_bound_pawns(
                    &script_ctx.registry.borrow(),
                    &script_ctx.data_registry.borrow().life_state_names,
                );
            }
            let mut registry = script_ctx.registry.borrow_mut();
            registry.clear_for_level_unload();
            if let Some(seats) = session.seat_table.as_mut() {
                seats.clear_pawn_bindings_for_level_unload(&mut registry);
            }
        });
    }),
    // The clips that timed them went with its models.
    classic("strike timings", |app, _| {
        in_session(app, |session| {
            postretro_sim::sim::strike_timings::install_strike_timings(
                &session.scripting.script_ctx,
                None,
            );
        });
    }),
    dropped("overlays in the world", |app, _| {
        in_session(app, |session| {
            session.presentation_pool.clear_world_instances();
            session.client_overlay_facts.clear();
            session.host_overlay_fact_tracker.clear();
        });
    }),
    // A mod's tween runs on in them.
    keep(
        "presentation cells",
        |app, _| in_session(app, |session| session.presentation_cells.clear()),
        left_alone,
    ),
    // While the level's own trees still hold their place among them.
    dropped("the menus over it", |app, leaving| {
        app.close_menus_with_the_level(leaving.through_seam);
    }),
    // Pushed ones too. The mod's trees go as the row above says.
    dropped("the level's UI trees", |app, leaving| {
        if leaving.next == LevelEntry::SeamSwap {
            app.put_level_tree_names_by();
        }
        in_session(app, |session| {
            session.modal_stack.clear_script_tree_tier(ScopeTier::Level);
        });
    }),
    classic("recorded spawn poses", |app, _| {
        app.spawn_poses.clear_for_level_unload();
    }),
    classic("which level it was", |app, _| {
        app.active_level_tags.clear();
        app.active_level_source = None;
        app.active_level_host_named = false;
        app.level_stopped_by_session_end = false;
    }),
    classic("its loading screen and its log line", |app, _| {
        app.pending_level_log = false;
        app.end_loading_screen();
    }),
    classic("system commands not run yet", |app, _| {
        app.discard_level_system_commands();
    }),
    // The commit stands it where the first player arrives.
    classic("the camera", |app, _| {
        app.camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        app.frame_timing
            .push_state(InterpolableState::new(Vec3::ZERO));
    }),
    keep(
        "the script and animation clocks",
        |app, _| app.restart_presentation_clocks(),
        left_alone,
    ),
    // Tilt, bob, sway and the poses easing in and out.
    keep_alive(
        "the view's motion",
        |app, _| {
            app.view_feel_state = Default::default();
            app.view_feel_followed_pawn = None;
            app.view_feel_descriptor = None;
        },
        left_alone,
    )
    .at(Install),
    keep_alive(
        "the first-person weapon's motion",
        |app, _| app.presentation.viewmodel_motion = Default::default(),
        left_alone,
    )
    .at(Install),
    // A client's own, eased between its host's life states.
    classic("the eye a life state eases to", |app, _| {
        app.life_state_eye = Default::default();
    })
    .at(Install),
    keep_alive(
        "a flash, a vignette or a shake",
        |app, _| {
            in_session(app, |session| {
                session.scripting.flash_decay.reset();
                session.scripting.vignette_decay.reset();
                session.scripting.shake_decay.reset();
            });
        },
        left_alone,
    )
    .at(Install),
    // Whether the pointer shows over a menu. A menu of the mod's stays up.
    keep(
        "the input mode, and a change of it under way",
        |app, _| in_session(app, |session| session.scripting.input_mode_tracker.reset()),
        left_alone,
    )
    .at(Install),
];

impl App {
    /// The rows a level's unload runs.
    pub(super) fn clear_what_ends_with_the_level(&mut self, leaving: &mut Leaving<'_>) {
        self.run_unload_rows(leaving, |when| when != Install);
    }

    /// The rows the next level's install runs, `entry` being how its players
    /// come in.
    pub(super) fn clear_what_the_last_level_showed(&mut self, entry: LevelEntry) {
        let leaving = &mut Leaving::none(entry);
        self.run_unload_rows(leaving, |when| when == Install);
    }

    /// The rows a platform suspend runs: what is drawn, and whatever a level that
    /// installs over this one would find stale.
    pub(crate) fn clear_surface_lifetime_level_state(&mut self) {
        let leaving = &mut Leaving::none(LevelEntry::LoadingScreen);
        self.run_unload_rows(leaving, |when| when == UnloadOrSuspend);
    }

    fn run_unload_rows(&mut self, leaving: &mut Leaving<'_>, due: impl Fn(When) -> bool) {
        let up = !self.swaps_with_player_down();
        for row in UNLOAD.iter().filter(|row| due(row.when)) {
            let step = match (&row.on_swap, leaving.next) {
                (OnSwap::Keep(instead), LevelEntry::SeamSwap) => instead,
                (OnSwap::KeepAlive(instead), LevelEntry::SeamSwap) if up => instead,
                _ => &row.clear,
            };
            step(self, leaving);
        }
    }
}

impl Leaving<'_> {
    /// No level goes: only what the App still shows of one.
    fn none(next: LevelEntry) -> Self {
        Self {
            seam: None,
            through_seam: false,
            next,
            harvest: false,
            retired: RetiredLevel::default(),
        }
    }
}

#[cfg(test)]
#[path = "unload_table_tests.rs"]
mod tests;
