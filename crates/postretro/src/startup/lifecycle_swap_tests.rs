//! The swap verb and its stepper, by a clock the test winds: what refuses a
//! swap, how much of the commit each frame runs, what ends one early and leaves
//! behind, and what a swap says of itself.
//! See: context/lib/boot_sequence.md §3 (Swap in parts, The stepper)

use std::time::{Duration, Instant};

use postretro_entities::{ComponentKind, HeldCommand, Transform};
use postretro_telemetry::Kind;
use postretro_test_log_capture::LogCapture;
use postretro_visibility::VisibleCells;

use super::lifecycle_commit_crowd_fixtures::{ARCHETYPES, ARRIVAL};
use super::lifecycle_commit_run::StageRun;
use super::lifecycle_commit_run_fixtures::{RAIDER, registered, registry_dump};
use super::lifecycle_commit_stages::{COMMIT_STAGES, InstallReach, SwapPart};
use super::lifecycle_commit_watch::CommitWatch;
use super::lifecycle_swap::STEPPER_CPU_CAP;
use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::{
    connect_test_app_as_client, level_world, lifecycle_events, script_ctx, telemetry_hub, test_app,
};
use super::seam_test_fixtures::*;
use super::*;
use crate::startup::LevelRequest;
use crate::startup::level_loads::SetBuild;

const MS: Duration = Duration::from_millis(1);
const SWAP_LINE: &str = "[Swap] ";
const WARNING: &str = "a frame spent";
const DROPPED_COMMANDS: &str = "that waited for the level";

/// The stages `part` runs any of when no renderer presents the level.
fn stages_of(part: SwapPart) -> Vec<&'static str> {
    let stages = COMMIT_STAGES
        .iter()
        .filter(|stage| stage.reach < InstallReach::Presented)
        .filter(|stage| stage.on_swap.share_in(part).is_some());
    stages.map(|stage| stage.name).collect()
}

/// `ran` with the units of a stage told once.
fn stages(ran: &[&'static str]) -> Vec<&'static str> {
    let mut stages = ran.to_vec();
    stages.dedup();
    stages
}

/// The crowd's level part-way in: every stepper unit takes the whole cap, and
/// `frames` of them ran.
fn part_way(frames: usize) -> (App, Ran) {
    let mut app = crowd_app();
    let ran = pace(&mut app, |_| STEPPER_CPU_CAP);
    assert!(app.swap_through_seam(DOOR));
    for _ in 0..frames {
        app.change_levels();
    }
    assert!(app.swap_under_way().is_some());
    (app, ran)
}

// A swap goes only from a whole running level, through the seam its held level
// was loaded for, on the machine that places the players. Else nothing moves.
#[test]
fn a_swap_with_nowhere_to_go_changes_nothing() {
    type Case = (&'static str, fn(&mut App), &'static str, &'static str);
    let cases: [Case; 5] = [
        ("another seam", |_| {}, "hatch", "not loaded through it"),
        (
            "no level held",
            |app| {
                app.level_loads.take_active();
            },
            DOOR,
            "no level is loaded beside",
        ),
        (
            "loaded through no seam",
            |app| app.level_loads.active_mut().unwrap().set_build = SetBuild::AtOnce,
            DOOR,
            "not loaded through it",
        ),
        (
            "a client",
            connect_test_app_as_client,
            DOOR,
            "where its host does",
        ),
        (
            "no level running",
            |app| app.boot_state = BootState::Loading,
            DOOR,
            "no level is running",
        ),
    ];
    for (label, set, seam, why) in cases {
        let mut app = door_app();
        set(&mut app);
        let log = LogCapture::start();
        let held = app.level_loads.held_bundle().is_some();
        let state = format!("{:?}", app.boot_state);
        let before = registry_dump(&app);
        assert!(!app.swap_through_seam(seam), "{label}");
        assert!(app.swap_under_way().is_none(), "{label}");
        assert_eq!(registry_dump(&app), before, "{label}");
        assert_eq!(format!("{:?}", app.boot_state), state, "{label}");
        assert_eq!(app.level_loads.held_bundle().is_some(), held, "{label}");
        log.assert_logged_once(log::Level::Warn, "no swap through seam");
        log.assert_logged_once(log::Level::Warn, why);
    }

    let (mut app, _) = part_way(1);
    let before = registry_dump(&app);
    hold_beyond(&mut app, level_world("next", 1), &[0]);
    let log = LogCapture::start();
    assert!(!app.swap_through_seam(DOOR), "one swap at a time");
    log.assert_logged_once(log::Level::Warn, "the last swap is not whole yet");
    assert_eq!(registry_dump(&app), before);
    assert!(app.swap_under_way().is_some());
}

// The bundle was checked when it got ready; a swap goes on from there.
#[test]
fn a_swap_checks_no_bundle() {
    let mut app = door_app();
    assert!(app.swap_through_seam(DOOR));
    while app.swap_under_way().is_some() {
        app.change_levels();
    }
    assert_eq!(app.level_loads.test.commit_checks, 0);
    assert!(app.has_installed_level());
}

// The swap frame runs its own share, the unload first and the submit last, and
// none of the stepper's however little it took. The next may run all the rest but
// the part that arms the level. That frame's tick is the crowd's first, so no
// other commit work shares it (H26: 21 ms on entering a horde).
#[test]
fn the_part_that_arms_the_level_has_a_frame_of_its_own() {
    let mut app = crowd_app();
    let ran = pace(&mut app, |_| NO_TIME);
    let before_drain = app.swap_under_way();
    assert!(app.swap_through_seam(DOOR));
    app.step_level_swap(before_drain);
    let swap_frame = stages(&ran.borrow());
    let mut expected = vec!["unload", "arrival_view"];
    expected.extend(stages_of(SwapPart::Frame));
    expected.push("early_submit");
    assert_eq!(swap_frame, expected);

    let frames = step_to_the_end(&mut app, &ran);
    assert_eq!(frames.len(), 2);
    assert_eq!(stages(&frames[0]), stages_of(SwapPart::Stepper));
    assert_eq!(stages(&frames[1]), stages_of(SwapPart::Arming));
}

// A frame starts no unit past the cap, so it overruns by one at most.
#[test]
fn a_stepper_frame_runs_one_unit_past_its_cap_at_most() {
    for (cost, units) in [(MS, 4), (3 * MS, 2), (STEPPER_CPU_CAP, 1), (9 * MS, 1)] {
        let mut app = crowd_app();
        let ran = pace(&mut app, move |_| cost);
        assert!(app.swap_through_seam(DOOR));
        let frames = step_to_the_end(&mut app, &ran);
        let (last, stepped) = frames.split_last().unwrap();
        let (left_over, full) = stepped.split_last().unwrap();
        assert!(!full.is_empty(), "{cost:?}");
        for frame in full {
            assert_eq!(frame.len(), units, "{cost:?}: {frame:?}");
        }
        assert!((1..=units).contains(&left_over.len()), "{cost:?}");
        // The arming part is one frame's, however long it takes.
        assert!(last.len() as u32 * cost > STEPPER_CPU_CAP);
        assert_eq!(*last, stages_of(SwapPart::Arming), "{cost:?}");
        assert_eq!(ended_swap(&app).stepper_frames, frames.len());
    }
}

// A pass over the placements takes a frame each when each takes a frame's worth.
#[test]
fn a_pass_over_the_placements_spreads_one_a_frame() {
    let (mut app, ran) = part_way(0);
    let frames = step_to_the_end(&mut app, &ran);
    let sweeps = frames
        .iter()
        .filter(|frame| frame.as_slice() == ["archetype_sweep"])
        .count();
    // Two of the pack stand where the players arrive.
    assert_eq!(sweeps, ARCHETYPES - 2);
}

// `levelLoad` fires once, on the last frame, with every placement registered
// and what it spawned registered beside them.
#[test]
fn level_load_fires_once_on_the_steppers_last_frame() {
    let (mut app, _) = part_way(0);
    let raiders = |app: &App| {
        let entities = registered(app).into_values();
        entities.filter(|class| class == RAIDER).count()
    };
    let mut fired = 0;
    while app.swap_under_way().is_some() {
        assert_eq!(fired, 0, "a later frame ran more of the commit");
        assert_eq!(raiders(&app), 0);
        app.change_levels();
        fired += intros(&app);
    }
    assert_eq!(fired, 1);
    assert_eq!(raiders(&app), 2, "the wave");
    app.change_levels();
    assert_eq!(intros(&app), 0);
}

/// What ends a swap early.
type Interrupt = fn(&mut App);

const ROUTES: [(&str, Interrupt); 4] = [
    ("unload", |app| {
        app.enqueue_level_request(LevelRequest::Unload);
        app.change_levels();
    }),
    ("unload", |app| {
        let third = LevelSource::Catalog(THIRD.into());
        app.enqueue_level_request(LevelRequest::Load(third));
        app.change_levels();
    }),
    ("unload", |app| {
        request_seam(app, THIRD, DOOR);
        app.change_levels();
    }),
    ("suspend", App::suspend_platform),
];

fn assert_nothing_left(app: &mut App, route: &str) {
    assert!(app.swap_under_way().is_none(), "{route}");
    assert!(app.level.is_none(), "{route}");
    let ctx = script_ctx(app);
    let entities = ctx.registry.borrow();
    let left = entities.iter_with_kind(ComponentKind::Transform).count();
    drop(entities);
    assert_eq!(left, 0, "{route}: nothing it spawned stays");
    assert_eq!(intros(app), 0, "{route}: `levelLoad` never fired");
    assert_eq!(host_revealed(app), None, "{route}");
    assert!(app.published_level_identity.is_none(), "{route}");
    // Regression: the dead load stayed, for a host's relevel to adopt.
    let load = app.level_load.as_ref();
    let named = load.and_then(|load| load.entry.catalog_id.as_deref());
    assert_ne!(named, Some(DESTINATION), "{route}");
}

// Whatever ends the level part-way unloads it as an installed one: at any point
// of the stepper, one that came on the frame before the last included.
#[test]
fn whatever_ends_a_swap_early_unloads_its_level_whole() {
    let last = {
        let (mut app, ran) = part_way(0);
        step_to_the_end(&mut app, &ran).len() - 1
    };
    for (by, interrupt) in ROUTES {
        for frames in [0, 1, 9, last] {
            let log = LogCapture::start();
            let (hub, _scope) = telemetry_hub();
            let (mut app, _) = part_way(frames);
            interrupt(&mut app);
            assert_nothing_left(&mut app, by);
            assert_eq!(ended_swap(&app).stopped_by, Some(by));
            log.assert_not_logged(log::Level::Info, SWAP_LINE);
            let events = lifecycle_events(&hub);
            let mut swaps = events
                .iter()
                .filter(|event| event.kind == Kind::TransitionSwap);
            let swap = swaps.next().expect("a swap that ended says so");
            assert_eq!(swap.payload["stopped_by"], by);
            assert!(swaps.next().is_none());

            // The next level finds nothing in its way.
            app.boot_state = BootState::Frontend;
            let world = seam_world(vec![source_door()], &spawn_points(2));
            install(&mut app, SOURCE, world);
            assert_eq!(host_revealed(&app).as_deref(), Some(SOURCE));
        }
    }
}

// A process exit writes no more than the swap's event.
#[test]
fn an_exit_ends_a_swap_with_its_event_alone() {
    let log = LogCapture::start();
    let (mut app, _) = part_way(2);
    app.abandon_level_swap("exit");
    assert!(app.swap_under_way().is_none());
    assert_eq!(ended_swap(&app).stopped_by, Some("exit"));
    log.assert_not_logged(log::Level::Info, SWAP_LINE);
    log.assert_not_logged(log::Level::Debug, DROPPED_COMMANDS);
}

// What waited for the level goes with it, and one line says how much.
#[test]
fn a_swap_ended_early_logs_the_commands_it_drops() {
    let log = LogCapture::start();
    let (mut app, _) = part_way(2);
    for _ in 0..3 {
        let command = HeldCommand::Bound(Box::new(|_| {}));
        script_ctx(&app).held_commands.push(command);
    }
    app.abandon_level_swap("unload");
    assert!(script_ctx(&app).held_commands.take().is_empty());
    log.assert_logged_once(log::Level::Debug, DROPPED_COMMANDS);
    log.assert_logged_once(log::Level::Debug, "dropped 3 command(s)");
}

// A load beside the running level may start while the stepper runs, and takes
// over line C: a swap leaves no mark there, and tells its own load's figures.
#[test]
fn another_load_beside_the_stepper_changes_nothing_of_it() {
    let log = LogCapture::start();
    let (mut app, _) = part_way(1);
    let swapped = app.swap_under_way().unwrap();
    app.level_timings = StartupTimings::new();
    app.level_timings.record("the next load's");
    let next = hold_beyond(&mut app, level_world("next", 1), &[0]);
    assert_ne!(next, swapped);
    while app.swap_under_way().is_some() {
        app.change_levels();
    }
    assert_eq!(app.level_timings.entries.len(), 1);
    assert_eq!(app.level_loads.active().unwrap().generation, next);
    assert_eq!(ended_swap(&app).generation, swapped);
    log.assert_logged_once(
        log::Level::Info,
        &format!("through seam `{DOOR}`, load {swapped}: "),
    );
}

// One line and one event, both of the swap's own frames.
#[test]
fn a_swap_logs_one_line_and_emits_one_event_as_its_commit_ends() {
    let log = LogCapture::start();
    let (hub, _scope) = telemetry_hub();
    let mut app = crowd_app();
    let ran = pace(&mut app, |stage| match stage {
        "unload" => 2 * MS,
        "data_script" => 6 * MS,
        "level_load" => 5 * MS,
        _ => NO_TIME,
    });
    assert!(app.swap_through_seam(DOOR));
    log.assert_not_logged(log::Level::Info, SWAP_LINE);
    let frames = step_to_the_end(&mut app, &ran);
    assert_eq!(frames.len(), 3, "the data script ends the first");

    let generation = ended_swap(&app).generation;
    log.assert_logged_once(
        log::Level::Info,
        &format!(
            "[Swap] `{SOURCE}` to `{DESTINATION}` through seam `{DOOR}`, load {generation}: \
             swap_frame=2.0ms, stepper_frames=3, slowest_frame=6.0ms, \
             slowest_stage=data_script=6.0ms, owed_save=0.0ms, late_spawns=0, \
             incomplete_entries=0; stages: data_script=6.0ms, level_load=5.0ms"
        ),
    );
    log.assert_not_logged(log::Level::Info, "[Settling] entry outcome=");
    assert!(!app.pending_level_log, "line C is a loading screen's");

    let events = lifecycle_events(&hub);
    let swaps: Vec<_> = events
        .iter()
        .filter(|event| event.kind == Kind::TransitionSwap)
        .collect();
    assert_eq!(swaps.len(), 1);
    let level = swaps[0].level.as_ref().expect("the level entered runs");
    assert_eq!(level.generation, generation);
    let payload = &swaps[0].payload;
    assert_eq!(payload["seam"], DOOR);
    assert_eq!(payload["from"], SOURCE);
    assert_eq!(payload["to"], DESTINATION);
    assert_eq!(payload["generation"], generation);
    // No seam loaded this one ahead.
    assert!(payload["since_dispatch_ms"].is_null());
    assert_eq!(payload["swap_frame_ms"], 2.0);
    assert_eq!(payload["swap_frame"][0]["name"], "unload");
    assert_eq!(payload["swap_frame"][0]["ms"], 2.0);
    assert_eq!(payload["stepper_frames"], 3);
    assert_eq!(payload["slowest_frame_ms"], 6.0);
    assert_eq!(payload["slowest_stage"]["name"], "data_script");
    assert_eq!(payload["late_spawns"], 0);
    assert_eq!(payload["incomplete_entries"], 0);
    assert!(payload["stopped_by"].is_null());
}

// A stage that takes too long still runs whole, and one warning names it. The
// stepper goes on the frame after the data script, and ends with `levelLoad`.
#[test]
fn a_stage_past_a_frames_length_warns_once_naming_itself() {
    for (slow, next) in [
        ("data_script", Some("archetype_sweep")),
        ("level_load", None),
    ] {
        let log = LogCapture::start();
        let mut app = crowd_app();
        let ran = pace(
            &mut app,
            move |stage| {
                if stage == slow { 40 * MS } else { NO_TIME }
            },
        );
        assert!(app.swap_through_seam(DOOR));
        let frames = step_to_the_end(&mut app, &ran);
        let slowed = frames
            .iter()
            .position(|frame| frame.contains(&slow))
            .expect("it ran");
        let resumed = frames.get(slowed + 1).map(|frame| frame[0]);
        assert_eq!(resumed, next, "{slow}");
        log.assert_logged_once(log::Level::Warn, WARNING);
        log.assert_logged_once(
            log::Level::Warn,
            &format!("its slowest stage was `{slow}`, 40.0ms"),
        );
    }

    let log = LogCapture::start();
    let mut app = crowd_app();
    let ran = pace(&mut app, |stage| match stage {
        "data_script" => 16 * MS,
        _ => NO_TIME,
    });
    assert!(app.swap_through_seam(DOOR));
    step_to_the_end(&mut app, &ran);
    log.assert_not_logged(log::Level::Warn, WARNING);
}

// A frame over the limit warns though no stage of it is, the swap frame too.
#[test]
fn a_long_frame_of_short_stages_warns_naming_its_slowest() {
    let log = LogCapture::start();
    let mut app = crowd_app();
    let ran = pace(&mut app, |stage| match stage {
        "camera_pose" | "tick_bindings" => 8 * MS,
        _ => MS,
    });
    assert!(app.swap_through_seam(DOOR));
    log.assert_logged_once(log::Level::Warn, "its slowest stage was `camera_pose`");
    step_to_the_end(&mut app, &ran);
    log.assert_logged_once(log::Level::Warn, "its slowest stage was `tick_bindings`");
}

// Behind a loading screen nobody sees the frame it takes.
#[test]
fn a_commit_behind_a_loading_screen_never_warns_of_its_length() {
    let log = LogCapture::start();
    let mut app = seam_app();
    app.level_load = Some(load_entry(SOURCE));
    let ran = pace(&mut app, |_| 40 * MS);
    let clock = app.level_loads.test.swap_clock.take().unwrap();
    let world = seam_world(vec![source_door()], &spawn_points(2));
    StageRun::without_renderer(&app, world)
        .timed_by(CommitWatch::new(clock))
        .run_all(&mut app);
    assert!(ran.borrow().len() > 1);
    log.assert_not_logged(log::Level::Warn, WARNING);
}

fn stand_at(app: &App, x: f32) {
    place(
        app,
        local_pawn(app),
        Vec3::new(x, 1.2, 1.0),
        0.0,
        Vec3::ZERO,
    );
}

// A placement drawn before it spawned counts once, and a player's step into a
// cell still short of one counts each time. No longer once they all stand.
#[test]
fn what_a_frame_showed_missing_is_counted() {
    let (mut app, _) = part_way(0);
    let frame = |app: &mut App, x: f32, cells: &[u32]| {
        stand_at(app, x);
        app.count_what_a_swap_drew_missing(&VisibleCells::Culled(cells.to_vec()));
    };
    // Where the players arrive everything stands.
    frame(&mut app, 62.5, &[ARRIVAL]);
    // The first cell's grunt and lamp are to come.
    frame(&mut app, 62.5, &[0, ARRIVAL]);
    frame(&mut app, 62.5, &[0, ARRIVAL]);
    // The next cell has a glow and a trap: in, still in, out and in again.
    for x in [65.5, 65.0, 62.5, 65.5] {
        frame(&mut app, x, &[ARRIVAL]);
    }
    while app.swap_under_way().is_some() {
        app.change_levels();
    }
    frame(&mut app, 0.0, &[0, ARRIVAL]);
    let swap = ended_swap(&app);
    assert_eq!(swap.late_spawns, 2);
    assert_eq!(swap.incomplete_entries, 2);
}

#[test]
fn a_placement_seen_in_a_mirror_before_it_spawned_is_late() {
    use crate::render_preparation::planar_test_fixtures as planar;
    let world = planar::world(planar::WATER_ROOM);
    let main = planar::main_view(&world);
    let mut mirror = planar::installed(&world);
    planar::prepare(&mut mirror, &world, &main, planar::PLANAR);
    let elsewhere = VisibleCells::Culled(vec![ARRIVAL]);
    // The water's room and the two above it, by the frame it was prepared on.
    // The first of those two is a solid cell of the crowd's level.
    let shown = mirror.drawn_cells(&elsewhere);
    assert!(
        matches!(shown, VisibleCells::Culled(cells) if *cells == [0, 5, 6]),
        "{shown:?}"
    );

    let late = |mirrored, main: &VisibleCells| {
        let (mut app, _) = part_way(0);
        if let Some(mirror) = mirrored {
            app.presentation.planar_render = mirror;
        }
        app.count_what_a_swap_drew_missing(main);
        app.abandon_level_swap("exit");
        ended_swap(&app).late_spawns
    };
    assert_eq!(late(None, &elsewhere), 0);
    let alone = [0, 5, 6].map(|cell| late(None, &VisibleCells::Culled(vec![cell])));
    // A grunt and a lamp, and a pool and an emitter.
    assert_eq!(alone, [2, 0, 2]);
    assert_eq!(late(Some(mirror), &elsewhere), 4);
}

// Regression: one that had spawned counted as there, though its mesh was not
// bound yet and no frame drew it.
#[test]
fn a_placement_whose_cell_is_drawn_before_it_is_bound_is_late() {
    let (mut app, ran) = part_way(0);
    ran.borrow_mut().clear();
    let sweeps = || {
        let ran = ran.borrow();
        ran.iter().filter(|it| **it == "archetype_sweep").count()
    };
    // Two of the pack stood where the players arrive.
    while sweeps() < ARCHETYPES - 2 {
        app.change_levels();
    }
    assert!(!ran.borrow().contains(&"model_bindings"));
    // The first cell's grunt and lamp.
    app.count_what_a_swap_drew_missing(&VisibleCells::Culled(vec![0, ARRIVAL]));
    step_to_the_end(&mut app, &ran);
    assert_eq!(ended_swap(&app).late_spawns, 2);
}

/// End the swap under way: how many entries it counted.
fn entries_counted(app: &mut App) -> usize {
    app.abandon_level_swap("exit");
    ended_swap(app).incomplete_entries
}

// Regression: the swap frame kept no player's cell, so an arrival could not be
// told from a step.
#[test]
fn a_step_out_of_the_arrival_cell_on_the_first_frame_is_counted() {
    let (mut app, _) = part_way(0);
    stand_at(&app, 65.5);
    app.count_what_a_swap_drew_missing(&VisibleCells::Culled(vec![ARRIVAL]));
    assert_eq!(entries_counted(&mut app), 1);
}

// Regression: a pawn new to the level counted as stepping into the cell it
// spawned in.
#[test]
fn a_player_who_arrives_in_an_unfinished_cell_steps_into_none() {
    let (mut app, _) = part_way(0);
    let body = movement(&app, local_pawn(&app));
    {
        let ctx = script_ctx(&app);
        let mut registry = ctx.registry.borrow_mut();
        let guest = registry.spawn(Transform {
            position: Vec3::new(65.5, 1.2, 1.0),
            ..Default::default()
        });
        registry.set_component(guest, body).unwrap();
    }
    for _ in 0..2 {
        app.count_what_a_swap_drew_missing(&VisibleCells::Culled(vec![ARRIVAL]));
    }
    assert_eq!(entries_counted(&mut app), 0);
}

#[test]
fn a_swap_nothing_missing_was_seen_of_counts_none() {
    let (mut app, _) = part_way(0);
    while app.swap_under_way().is_some() {
        app.count_what_a_swap_drew_missing(&VisibleCells::Culled(vec![ARRIVAL]));
        app.change_levels();
    }
    let swap = ended_swap(&app);
    assert_eq!((swap.late_spawns, swap.incomplete_entries), (0, 0));
}

// The level left behind is only memory after the swap frame: a later frame's
// poll frees it, off this thread, and any other unload frees it there and then.
#[test]
fn the_level_left_behind_is_freed_after_the_swap_frame() {
    let mut app = door_app();
    assert!(app.swap_through_seam(DOOR));
    assert_eq!(app.stage_retirements.leaving_levels(), 1);
    assert!(
        app.stage_retirements.is_empty(),
        "a load may start beside it"
    );
    let deadline = Instant::now() + crate::level_load::test_support::APP_LOAD_TIMEOUT;
    while app.stage_retirements.leaving_levels() > 0 {
        assert!(Instant::now() < deadline, "it never went");
        app.poll_stage_retirements();
        std::thread::sleep(MS);
    }

    app.unload_level();
    assert_eq!(app.stage_retirements.leaving_levels(), 0);
}

/// Start a staged build of the mod at `root`.
#[cfg(debug_assertions)]
fn build_mod(app: &mut App, root: &std::path::Path) {
    let runtime = &mut app.session.as_mut().unwrap().scripting.script_runtime;
    let build = runtime.enqueue_staged_manifest_build(root);
    build
        .expect("staged build queued")
        .expect("debug builds stage manifest reloads");
}

#[cfg(debug_assertions)]
fn mod_is_committed(app: &App) -> bool {
    let runtime = &app.session.as_ref().unwrap().scripting.script_runtime;
    runtime.committed_staged_manifest_generation().is_some()
}

// A script reload would arm the level before its `levelLoad`, and place the rest
// from other descriptors than the first: it waits for the last frame. Another
// App's build of the same mod, asked for later, shows this one had its time.
#[cfg(debug_assertions)]
#[test]
fn a_script_reload_waits_for_the_swap_to_end() {
    let log = LogCapture::start();
    let dir = tempfile::tempdir().unwrap();
    super::lifecycle_life_state_tests::write_manifest(dir.path(), false, false);
    let (mut app, _) = part_way(1);
    let mut other = test_app();
    build_mod(&mut app, dir.path());
    build_mod(&mut other, dir.path());
    let deadline = Instant::now() + Duration::from_secs(30);
    let poll = |app: &mut App| {
        assert!(
            Instant::now() < deadline,
            "a build never ended: {:#?}",
            log.records()
        );
        app.poll_staged_manifest_results();
        std::thread::sleep(5 * MS);
    };
    while !mod_is_committed(&other) {
        poll(&mut other);
        poll(&mut app);
    }
    assert!(!mod_is_committed(&app));
    while app.swap_under_way().is_some() {
        app.change_levels();
    }
    assert_eq!(intros(&app), 1);
    // A reload may not drop the descriptor of a living enemy, and this one has
    // none of the level's.
    {
        let session = app.session.as_ref().unwrap();
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        let enemies: Vec<_> = registry
            .iter_with_kind(ComponentKind::Brain)
            .map(|(enemy, _)| enemy)
            .collect();
        for enemy in enemies {
            registry.despawn(enemy).unwrap();
        }
    }
    while !mod_is_committed(&app) {
        poll(&mut app);
    }
    assert_eq!(intros(&app), 0, "a reload fires no `levelLoad`");
}

// `redraw` needs an event loop, so where it changes levels is read off it: ahead
// of the ticks.
#[test]
fn a_redraw_changes_levels_before_it_ticks() {
    let redraw = crate::frame_loop::source::redraw_in_execution_order();
    let at = [
        "prologue::run_boot_dispatch(",
        "scheduler.begin_frame()",
        "fixed_ticks::run(",
        "app.count_what_a_swap_drew_missing(",
    ]
    .map(|needle| {
        let found = redraw.find(needle);
        found.unwrap_or_else(|| panic!("no `{needle}`"))
    });
    assert!(at.is_sorted());
}
