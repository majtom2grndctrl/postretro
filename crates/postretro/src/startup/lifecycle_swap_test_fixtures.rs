//! A level in play and one held past its door, for tests that swap to it. No
//! renderer: every stage runs but the ones that present the level.
//! See: context/lib/boot_sequence.md §3 (Swap in parts, The stepper)

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_entities::SystemReactionCommand;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_loader::{LevelLoadProgress, LevelWorld};

use super::lifecycle_commit_crowd_fixtures::{ARRIVAL, crowd_in_cells, crowded_app};
use super::lifecycle_commit_run_fixtures::{data_script, spawn_the_wave};
use super::lifecycle_swap_report::SwapReport;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_test_fixtures::*;
use super::*;
use crate::level_load::SeamLoad;
use crate::netcode::NetEndpoint;
use crate::startup::level_loads::{ActivePhase, SetBuild};
use crate::startup::settle_test_fixtures::checked_bundle;

/// Where the host stands in the source door, and clear of it.
pub(super) const INSIDE: Vec3 = Vec3::new(21.0, 1.2, 1.0);
pub(super) const OUTSIDE: Vec3 = Vec3::new(-10.0, 1.2, -10.0);

pub(super) const NO_TIME: Duration = Duration::ZERO;

/// Hold `world` as [`DESTINATION`], loaded beside the running level through its
/// door in the cells `seam`. The load's generation.
pub(super) fn hold_beyond(app: &mut App, world: LevelWorld, seam: &[u32]) -> u64 {
    let seam = SeamLoad::arriving_in(&world, seam);
    let bundle = checked_bundle(world, Some(Arc::new(seam)));
    let loads = &mut app.level_loads;
    let generation = loads.start_beside(
        load_entry(DESTINATION),
        SetBuild::ThroughSeam(Arc::from(DOOR)),
        Arc::new(LevelLoadProgress::new()),
    );
    loads.test.world_without_a_renderer = true;
    let held = app.settle_checked_bundle(bundle, Instant::now());
    app.level_loads.active_mut().unwrap().phase = ActivePhase::Ready(Box::new(held));
    generation
}

/// `app` running [`SOURCE`], its host in the door, turned and moving.
pub(super) fn run_source(app: &mut App) {
    let world = seam_world(vec![source_door()], &spawn_points(2));
    install(app, SOURCE, world);
    let host = local_pawn(app);
    place(app, host, INSIDE, 0.3, Vec3::new(2.0, 0.0, -1.0));
}

/// One player at the door between two bare levels.
pub(super) fn door_app() -> App {
    let mut app = seam_app();
    run_source(&mut app);
    let beyond = seam_world(vec![destination_door()], &spawn_points(2));
    hold_beyond(&mut app, beyond, &[0]);
    app
}

/// `levelLoad` fires a spawner and plays `intro`.
pub(super) fn announcing_script() -> DataScriptSection {
    data_script(serde_json::json!([
        spawn_the_wave(),
        { "name": "levelLoad", "primitive": "playSound", "args": { "sound": "intro" } },
    ]))
}

/// The crowded level with the door in its arrival cell, every open cell drawn.
fn crowd_beyond() -> LevelWorld {
    let mut world = crowd_in_cells(&announcing_script());
    for cell in &mut world.cells {
        cell.is_drawable = !cell.is_solid;
    }
    let landmark = Vec3::new(62.5, 0.0, 0.0);
    place_seams(&mut world, vec![seam(DOOR, SOURCE, landmark, 0.0)]);
    world
}

/// A host at the door of a level that has something of everything placed.
pub(super) fn crowd_app() -> App {
    let mut app = crowded_app();
    list_seam_levels(&app);
    crate::scripting_systems::system_reactions::register_system_reaction_primitives(
        &mut app.session.as_mut().unwrap().scripting.system_registry,
    );
    run_source(&mut app);
    hold_beyond(&mut app, crowd_beyond(), &[ARRIVAL]);
    app
}

/// What a swap's clock timed, in order.
pub(super) type Ran = Rc<RefCell<Vec<&'static str>>>;

/// The next swap's work takes what `cost` says, a unit at a time.
pub(super) fn pace(app: &mut App, cost: impl Fn(&str) -> Duration + 'static) -> Ran {
    let ran = Ran::default();
    let seen = Rc::clone(&ran);
    let mut now = Instant::now();
    app.level_loads.test.swap_clock = Some(Box::new(move |ended| {
        if let Some(stage) = ended {
            now += cost(stage);
            seen.borrow_mut().push(stage);
        }
        now
    }));
    ran
}

/// One redraw's boot dispatch: the request drain, a queued swap, then the
/// stepper.
pub(super) fn redraw(app: &mut App) {
    let swap = app.swap_under_way();
    app.drain_level_requests();
    app.commit_queued_swap();
    app.step_level_swap(swap);
}

/// Every redraw a swap still takes; what the clock timed on each.
pub(super) fn step_to_the_end(app: &mut App, ran: &Ran) -> Vec<Vec<&'static str>> {
    ran.borrow_mut().clear();
    let mut frames = Vec::new();
    while app.swap_under_way().is_some() {
        redraw(app);
        frames.push(std::mem::take(&mut *ran.borrow_mut()));
        assert!(frames.len() < 1000, "the stepper gets nowhere");
    }
    frames
}

pub(super) fn ended_swap(app: &App) -> &SwapReport {
    let ended = app.level_loads.test.ended_swap.as_ref();
    ended.expect("a swap ended")
}

/// How often `levelLoad` played its sound since the last call.
pub(super) fn intros(app: &App) -> usize {
    let commands = script_ctx(app).system_commands.take().into_iter();
    commands
        .filter(|command| {
            matches!(command, SystemReactionCommand::PlaySound { sound, .. } if sound == "intro")
        })
        .count()
}

/// The level the host lets its clients into.
pub(super) fn host_revealed(app: &App) -> Option<String> {
    match app.session.as_ref()?.net_endpoint.as_ref()? {
        NetEndpoint::Host { server, .. } => server.revealed_level().map(str::to_owned),
        NetEndpoint::Client { .. } => None,
    }
}
