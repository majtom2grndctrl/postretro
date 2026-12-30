//! What ends with a level however its players leave it: none of it reaches the next,
//! by a swap or behind a loading screen. And what the way through a seam takes on
//! besides a player.
//! See: context/lib/entity_model.md §7e (What a swap keeps) · context/lib/boot_sequence.md §4

use postretro_audio::SoundRequest;
use postretro_entities::components::light::LightComponent;
use postretro_entities::{
    ComponentKind, EntityId, NamedReaction, PresentationSpawn, ReactionDescriptor, RespawnRequest,
    SequenceStep, SequenceTarget, SystemReactionCommand,
};
use postretro_foundation::impact_particles::{ImpactParticleRequest, ImpactShot, ImpactTarget};
use postretro_foundation::{GhostLinkCommand, GroundRef, SkyControlSet};
use postretro_level_format::sky::{SkyControl, SkySection};
use postretro_sim::weapon::ClientFireResolution;
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::lifecycle_commit_run_fixtures::data_script;
use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_doorway_test_fixtures::Doorway;
use super::seam_test_fixtures::*;
use super::*;
use crate::input::InputMode;
use crate::scripting_systems::input_mode::ModeSignal;
use crate::seam_transition::Viewer;

/// Something of a level's own: how it comes about, and whether it is there.
struct Of {
    what: &'static str,
    put: fn(&mut App),
    there: fn(&App) -> bool,
}

/// An entity no level here has.
fn nobody() -> EntityId {
    EntityId::from_raw(0x7fff_fff0)
}

const LEVELS_OWN: &[Of] = &[
    Of {
        what: "a respawn asked for",
        put: |app| {
            let request = RespawnRequest {
                pawn: nobody(),
                health: None,
                state: None,
            };
            let ctx = script_ctx(app);
            ctx.pending_respawns.borrow_mut().insert(nobody(), request);
        },
        there: |app| !script_ctx(app).pending_respawns.borrow().is_empty(),
    },
    Of {
        what: "a teleporter to switch",
        put: |app| {
            let ctx = script_ctx(app);
            let mut queued = ctx.pending_teleporter_mutations.borrow_mut();
            queued.push((nobody(), true));
        },
        there: |app| {
            let ctx = script_ctx(app);
            !ctx.pending_teleporter_mutations.borrow().is_empty()
        },
    },
    Of {
        what: "a seam to switch",
        put: |app| {
            let ctx = script_ctx(app);
            let mut queued = ctx.pending_seam_mutations.borrow_mut();
            queued.push((nobody(), true));
        },
        there: |app| !script_ctx(app).pending_seam_mutations.borrow().is_empty(),
    },
    Of {
        what: "a ghost link to switch",
        put: |app| {
            let ctx = script_ctx(app);
            let mut queued = ctx.pending_ghost_link_commands.borrow_mut();
            queued.push((nobody(), GhostLinkCommand::Armed(true)));
        },
        there: |app| {
            let ctx = script_ctx(app);
            !ctx.pending_ghost_link_commands.borrow().is_empty()
        },
    },
    Of {
        what: "a teleport to sound",
        put: |app| {
            app.pending_teleport_sounds.push(SoundRequest {
                bus: "sfx".into(),
                sound: "left".into(),
                looping: false,
                anchor: None,
            });
        },
        there: |app| !app.pending_teleport_sounds.is_empty(),
    },
    Of {
        what: "a clip mark skipped",
        put: |app| {
            let ctx = script_ctx(app);
            let mut skips = ctx.clip_mark_skips.borrow_mut();
            skips.insert(("left".into(), "mark".into()));
        },
        there: |app| !script_ctx(app).clip_mark_skips.borrow().is_empty(),
    },
    Of {
        what: "a death to tell of",
        put: |app| {
            let session = app.session.as_mut().unwrap();
            session.pending_death_events.push("left".into());
        },
        there: |app| {
            let session = app.session.as_ref().unwrap();
            !session.pending_death_events.is_empty()
        },
    },
    Of {
        what: "a system command to run",
        put: |app| {
            let sound = SystemReactionCommand::PlaySound {
                sound: "left".into(),
                bus: None,
                at: None,
                audience: None,
            };
            script_ctx(app).system_commands.push(sound);
        },
        there: |app| {
            let commands = script_ctx(app).system_commands.take().into_iter();
            commands.count() > 0
        },
    },
    Of {
        what: "a number over a head",
        put: |app| {
            let ctx = script_ctx(app);
            let mut registry = ctx.registry.borrow_mut();
            registry.push_presentation_spawn(PresentationSpawn {
                world_anchor: Vec3::ZERO,
                template: "left".into(),
                facts: Default::default(),
                presenter: None,
                lifetime_seconds: 1.0,
                motion: Default::default(),
                fade: Default::default(),
                scatter_radius: 0.0,
            });
        },
        there: |app| {
            let ctx = script_ctx(app);
            let mut registry = ctx.registry.borrow_mut();
            !registry.take_presentation_spawns().is_empty()
        },
    },
    Of {
        what: "health bars over what a host said was hurt",
        put: |app| {
            let facts = &mut app.session.as_mut().unwrap().client_overlay_facts;
            assert!(facts.receive(postretro_net::wire::WireOverlayRoster {
                revision: 91,
                server_script_time: 1.0,
                entries: Vec::new(),
            }));
        },
        there: |app| {
            let facts = &app.session.as_ref().unwrap().client_overlay_facts;
            facts.revision().is_some()
        },
    },
    Of {
        what: "the lift underfoot",
        put: |app| app.mover_yaw_carry_ground = GroundRef::Mover(7),
        there: |app| app.mover_yaw_carry_ground != GroundRef::Airborne,
    },
    Of {
        what: "that its host named it",
        put: |app| app.active_level_host_named = true,
        there: |app| app.active_level_host_named,
    },
    Of {
        what: "that its session's end stopped it",
        put: |app| app.level_stopped_by_session_end = true,
        there: |app| app.level_stopped_by_session_end,
    },
    Of {
        what: "a hit to throw sparks from",
        put: |app| {
            let requests = &mut app.presentation.impact_particle_requests;
            requests.push(ImpactParticleRequest {
                point: Vec3::ZERO,
                normal: Vec3::Y,
                direction: Vec3::ZERO,
                radius: 0.0,
                target: ImpactTarget::World,
                mover: None,
                shot: ImpactShot::default(),
                tick: 0,
                order: 0,
                age_secs: 0.0,
            });
        },
        there: |app| !app.presentation.impact_particle_requests.is_empty(),
    },
    Of {
        what: "a shot foreseen",
        put: |app| {
            let shots = &mut app.client_fire_resolutions;
            shots.push(ClientFireResolution {
                client_tick: 1,
                hits: Vec::new(),
                world_contacts: Vec::new(),
                fluid_splashes: Vec::new(),
                projectile_launch: None,
            });
        },
        there: |app| !app.client_fire_resolutions.is_empty(),
    },
    Of {
        what: "the cell an eye was in",
        put: |app| app.eye_cells.follow([(Viewer::Local, Some(9001))]),
        there: |app| app.eye_cells.any_in(&[9001]),
    },
    Of {
        what: "a cursor that was up",
        put: |app| {
            let tracker = &mut app.session.as_mut().unwrap().scripting.input_mode_tracker;
            tracker.update(Some(ModeSignal::MouseMotion), 10.0);
        },
        there: |app| {
            let tracker = &app.session.as_ref().unwrap().scripting.input_mode_tracker;
            tracker.mode() != InputMode::default()
        },
    },
    Of {
        what: "how its trigger pools fell",
        put: |app| app.trigger_pool_report.seed = Some(91),
        there: |app| app.trigger_pool_report.seed == Some(91),
    },
    Of {
        what: "a ghost sound a script set",
        put: |app| {
            app.ghost_bus
                .queue(postretro_foundation::GhostAudioTargets {
                    volume: Some(0.5),
                    high_pass_hz: None,
                    low_pass_hz: None,
                    drive: None,
                    period_ms: 0.0,
                });
            app.ghost_bus.apply_pending(0.0);
        },
        there: |app| !app.ghost_bus.script_fields().is_empty(),
    },
    Of {
        what: "a write to something of its own that never showed",
        put: |app| {
            let ctx = script_ctx(app);
            let mut overrides = ctx.presentation_overrides.borrow_mut();
            overrides.warned_unresolvable.insert(nobody());
        },
        there: |app| {
            let ctx = script_ctx(app);
            let overrides = ctx.presentation_overrides.borrow();
            !overrides.warned_unresolvable.is_empty()
        },
    },
    Of {
        what: "a light of the map's",
        put: |app| {
            let ctx = script_ctx(app);
            let mut registry = ctx.registry.borrow_mut();
            let light = registry.spawn(Default::default());
            let left = serde_json::from_value(json!({
                "origin": [0.0, 0.0, 0.0], "lightType": "Point", "intensity": 91.0,
                "color": [1.0, 1.0, 1.0], "falloffModel": "Linear", "falloffRange": 4.0,
                "coneAngleInner": null, "coneAngleOuter": null, "coneDirection": null,
            }));
            registry
                .set_component::<LightComponent>(light, left.unwrap())
                .unwrap();
        },
        there: |app| {
            let ctx = script_ctx(app);
            let registry = ctx.registry.borrow();
            let mut lights = registry.iter_with_kind(ComponentKind::Light);
            lights.any(|(id, _)| {
                registry
                    .get_component::<LightComponent>(id)
                    .unwrap()
                    .intensity
                    == 91.0
            })
        },
    },
];

#[cfg(feature = "dev-tools")]
#[test]
fn a_debug_chaser_is_nobody_in_the_next_level() {
    for swap in [true, false] {
        let mut app = door_app();
        app.debug_chase_agent = Some(nobody());
        leave(&mut app, swap);
        assert_eq!(app.debug_chase_agent, None, "swapped: {swap}");
    }
}

/// Through the door, until the level past it is whole.
fn leave(app: &mut App, swap: bool) {
    if swap {
        assert!(app.swap_through_seam(DOOR));
        while app.swap_under_way().is_some() {
            app.change_levels();
        }
    } else {
        app.unload_level_crossing(Some(DOOR));
        let world = seam_world(vec![destination_door()], &spawn_points(2));
        install(app, DESTINATION, world);
    }
}

#[test]
fn nothing_of_a_levels_own_reaches_the_next_either_way() {
    for of in LEVELS_OWN {
        for swap in [true, false] {
            let mut app = door_app();
            (of.put)(&mut app);
            leave(&mut app, swap);
            assert!(!(of.there)(&app), "{}, swapped: {swap}", of.what);
        }
        // What the case puts there would be seen.
        let mut app = door_app();
        assert!(!(of.there)(&app), "{}", of.what);
        (of.put)(&mut app);
        assert!((of.there)(&app), "{}", of.what);
    }
}

fn under_a_sky(world: &mut postretro_level_loader::LevelWorld) {
    world.sky = Some(SkySection {
        controls: vec![SkyControl {
            name: "power".into(),
            start: 1.0,
        }],
        skies: Vec::new(),
        images: Vec::new(),
        textures: Vec::new(),
    });
}

// Half of a four-second blackout ran before the swap, whose clock runs on: the swap
// frame draws the other half from where it was.
#[test]
fn a_blackout_goes_on_across_a_swap() {
    let mut app = Doorway::with(under_a_sky, under_a_sky).app;
    let blackout = SkyControlSet {
        control: "power".into(),
        value: 0.0,
        period_ms: 4000.0,
    };
    let controls = &mut app.presentation.sky_controls;
    controls.queue(blackout.into());
    controls.apply_pending(100.0);
    app.presentation.script_time = 102.0;
    assert!(app.swap_through_seam(DOOR));

    assert_eq!(app.presentation.script_time, 102.0);
    let record = app.presentation.sky_controls.record();
    let (_, moved) = record.first().expect("on the swap frame itself");
    for (time, expected) in [(102.0, 0.5), (103.0, 0.25), (104.0, 0.0)] {
        let value = moved.value_at(time);
        assert!((value - expected).abs() < 1e-3, "at {time}: {value}");
    }
}

fn faulty_wait() -> NamedReaction {
    NamedReaction {
        name: "faulty".into(),
        unnamed: false,
        descriptor: ReactionDescriptor::Sequence(vec![SequenceStep {
            id: SequenceTarget::Wait,
            primitive: "wait".into(),
            args: json!({ "durationMs": -1.0 }),
        }]),
    }
}

// The mod's set composes on the swap frame and again with the level's: a mistake in
// it is told once, as behind a loading screen.
#[test]
fn a_mistake_of_the_mods_is_told_once_a_level() {
    const TOLD: &str = "reaction `faulty`";
    let mod_set = || ModSet {
        reactions: vec![faulty_wait()],
        ..Default::default()
    };
    let world = || crowd_past_the_door(&data_script(json!([])), |_| {});
    let mut hold = Hold::before(world(), mod_set());
    let log = LogCapture::start();
    hold.swap(0);
    hold.finish(1);
    log.assert_logged_once(log::Level::Error, TOLD);
    drop(log);

    let log = LogCapture::start();
    hold.load(world());
    log.assert_logged_once(log::Level::Error, TOLD);
}
