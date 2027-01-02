//! The save a swap makes: read on its frame, written on a thread of its own from the
//! next, and never over a later one.
//! See: context/lib/scripting.md §5 (Durable State Store) · context/lib/entity_model.md §7e

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use postretro_entities::components::health::HealthComponent;
use postretro_scripting_core::slot_table::SlotValue;
use postretro_sim::scripting::save_files::{SaveDir, read_document};
use postretro_test_log_capture::LogCapture;

use super::lifecycle_swap_test_fixtures::{ended_swap, hold_beyond, pace, step_to_the_end};
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_checkpoint_tests::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::session::progress_save::save_progress;
use crate::session::saves::SavePoint;
use crate::session::saves::test_fixtures::MOD_ID;
use crate::startup::LevelRequest;

/// The health the character's file holds.
fn saved_health(dir: &Path) -> Option<f32> {
    let character = read_document(&SaveDir::new(dir, MOD_ID).character_path(0));
    character.unwrap().unwrap().seats[0].loadout.health
}

fn hurt(app: &App, health: f32) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.local_player_pawn().unwrap();
    let max = serde_json::from_value(serde_json::json!({ "max": 100.0 })).unwrap();
    let mut component = HealthComponent::from_descriptor(&max);
    component.current = health;
    registry.set_component(pawn, component).unwrap();
}

/// A run whose host stands in the door with 40 health, the level past it held.
fn about_to_swap(dir: &Path) -> App {
    let mut app = run_in_source(dir);
    place(&app, local_pawn(&app), INSIDE, 0.0, Vec3::ZERO);
    (app.camera.yaw, app.camera.pitch) = (0.4, -0.2);
    hurt(&app, 40.0);
    hold_beyond(&mut app, destination_world(&spawn_points(2)), &[0]);
    app
}

/// [`about_to_swap`], just swapped, the host hurt on that frame.
fn swapped(dir: &Path) -> App {
    let mut app = about_to_swap(dir);
    assert!(app.swap_through_seam(DOOR));
    hurt(&app, 10.0);
    app
}

/// The next save written aside reaches no file until the sender goes.
fn hold_the_disk(app: &mut App) -> Sender<()> {
    let (gate, held) = channel();
    app.session.as_mut().unwrap().saves.writer_gate = Some(held);
    gate
}

/// [`swapped`], a frame on: its save is on its way to a disk that takes its time.
fn saving(dir: &Path) -> (App, Sender<()>) {
    let mut app = swapped(dir);
    let gate = hold_the_disk(&mut app);
    app.change_levels();
    assert_eq!(run_level(dir).catalog_id, SOURCE);
    (app, gate)
}

/// The disk is done a while from now, on its own.
fn done_soon(gate: Sender<()>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        drop(gate);
    });
}

/// Frames go on until one takes in the save on its way.
fn frames_until_saved(app: &mut App) {
    for _ in 0..10_000 {
        app.change_levels();
        if !app.session.as_ref().unwrap().saves.has_a_save_to_finish() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("no frame took the save in");
}

/// Where the next write of `file` goes first: with a directory there it fails.
fn block_writes_of(file: PathBuf) {
    let mut staged = file.into_os_string();
    staged.push(".tmp");
    std::fs::create_dir(staged).unwrap();
}

// P40: the swap frame reads what it saves and touches no file; the next frame has
// it written first.
#[test]
fn a_swap_saves_what_its_player_left_with_from_the_frame_after() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    assert_eq!(run_level(dir.path()).catalog_id, SOURCE);
    assert_ne!(saved_health(dir.path()), Some(40.0));
    frames_until_saved(&mut app);
    assert_eq!(run_level(dir.path()), seam_level(Some(saved_pose())));
    assert_eq!(saved_health(dir.path()), Some(40.0));
    assert!(app.swap_under_way().is_none() || app.level.is_some());

    // Nothing is left to write a second time.
    hurt(&app, 25.0);
    app.harvest_level_for_save();
    let session = app.session.as_mut().unwrap();
    save_progress(session, SavePoint::SaveRun).unwrap();
    assert_eq!(saved_health(dir.path()), Some(25.0));
    app.change_levels();
    assert_eq!(saved_health(dir.path()), Some(25.0));
}

// Files take what time they take, and the frame that waits for them is a player's.
#[test]
fn the_frame_that_writes_a_swaps_save_counts_the_time_it_took() {
    const SLOW: Duration = Duration::from_millis(20);
    let log = LogCapture::start();
    let dir = tempfile::tempdir().unwrap();
    let mut app = about_to_swap(dir.path());
    let ran = pace(&mut app, |stage| match stage {
        "owed_save" => SLOW,
        _ => Duration::ZERO,
    });
    assert!(app.swap_through_seam(DOOR));
    log.assert_not_logged(log::Level::Warn, "a frame spent");
    let frames = step_to_the_end(&mut app, &ran);
    assert_eq!(frames[0][0], "owed_save");
    assert!(
        frames[0].len() > 1,
        "the stages keep their share: {frames:?}"
    );
    let ended = ended_swap(&app);
    assert_eq!((ended.owed_save, ended.slowest_frame), (SLOW, SLOW));
    log.assert_logged_once(
        log::Level::Warn,
        "its slowest stage was `owed_save`, 20.0ms",
    );
    log.assert_logged_once(log::Level::Info, "owed_save=20.0ms, late_spawns=0");
}

// P40: whatever saves next, the swap's save goes under it.
#[test]
fn a_save_after_a_swap_stands_on_disk() {
    // A level request the next frame drains.
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    app.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog(THIRD.into())));
    app.change_levels();
    assert_eq!(run_level(dir.path()).catalog_id, THIRD);
    assert_eq!(saved_health(dir.path()), Some(10.0));

    // A checkpoint of the mod's on the swap frame itself.
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    checkpoint(&mut app, "c1");
    let reached = run_level(dir.path());
    assert_eq!(reached.catalog_id, DESTINATION);
    assert_eq!(reached.checkpoint.as_deref(), Some("c1"));
    app.change_levels();
    assert_eq!(run_level(dir.path()), reached);
    assert_eq!(saved_health(dir.path()), Some(10.0));

    // A suspend, which saves the player too.
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    app.suspend_platform();
    assert_eq!(run_level(dir.path()), seam_level(Some(saved_pose())));
    assert_eq!(saved_health(dir.path()), Some(10.0));

    // The exit.
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    app.leave_end_and_save_for_exit();
    assert_eq!(run_level(dir.path()), seam_level(Some(saved_pose())));
    assert_eq!(saved_health(dir.path()), Some(10.0));
}

#[test]
fn no_frame_waits_for_a_swaps_save_to_reach_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, gate) = saving(dir.path());
    let log = LogCapture::start();
    for _ in 0..5 {
        app.change_levels();
        assert_eq!(run_level(dir.path()).catalog_id, SOURCE);
    }
    log.assert_not_logged(log::Level::Info, "saved persistent slots");
    drop(gate);
    frames_until_saved(&mut app);
    // The capture hears this thread alone.
    log.assert_logged_once(log::Level::Info, "saved persistent slots");
    assert_eq!(run_level(dir.path()), seam_level(Some(saved_pose())));
    assert_eq!(saved_health(dir.path()), Some(40.0));
}

// Whoever writes or reads a save next waits for the one on its way, so that one
// lands under it and is not lost.
#[test]
fn whatever_follows_a_save_on_its_way_waits_for_it() {
    let reached = |checkpoint: &str| postretro_sim::scripting::save_files::LevelRecord {
        catalog_id: DESTINATION.into(),
        checkpoint: Some(checkpoint.into()),
        seam: None,
    };
    let crossed = seam_level(Some(saved_pose()));
    type Follows = fn(&mut App);
    let cases: [(&str, Follows, _, f32); 5] = [
        (
            "the exit",
            App::leave_end_and_save_for_exit,
            crossed.clone(),
            10.0,
        ),
        ("a suspend", App::suspend_platform, crossed.clone(), 10.0),
        (
            "a checkpoint",
            |app| checkpoint(app, "c1"),
            reached("c1"),
            10.0,
        ),
        (
            "the frontend",
            |app| {
                app.navigate_to_frontend();
                app.change_levels();
            },
            crossed.clone(),
            10.0,
        ),
        // Nothing asks for it: the app goes, as an error or a panic ends it.
        ("the end of the app", |_| (), crossed, 40.0),
    ];
    for (label, follow, level, health) in cases {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, gate) = saving(dir.path());
        done_soon(gate);
        follow(&mut app);
        drop(app);
        assert_eq!(run_level(dir.path()), level, "{label}");
        assert_eq!(saved_health(dir.path()), Some(health), "{label}");
    }
}

#[test]
fn a_new_level_start_lands_after_the_one_on_its_way() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, gate) = saving(dir.path());
    done_soon(gate);
    app.enqueue_level_request(LevelRequest::Load(LevelSource::Catalog(THIRD.into())));
    app.change_levels();
    drop(app);
    assert_eq!(run_level(dir.path()).catalog_id, THIRD);
    assert_eq!(saved_health(dir.path()), Some(10.0));
}

// The suspended process may be ended with nothing more run of it, so what the
// suspend leaves on its way is lost.
#[test]
fn a_suspend_leaves_no_save_on_its_way() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    let gate = hold_the_disk(&mut app);
    let ran = pace(&mut app, |_| Duration::ZERO);
    step_to_the_end(&mut app, &ran);
    done_soon(gate);
    app.suspend_platform();
    assert!(!app.session.as_ref().unwrap().saves.has_a_save_to_finish());
    assert_eq!(run_level(dir.path()), seam_level(Some(saved_pose())));
}

#[test]
fn a_failed_write_of_a_swaps_save_warns_from_a_frame_and_keeps_the_last() {
    let log = LogCapture::start();
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    let files = SaveDir::new(dir.path(), MOD_ID);
    let before = saved_health(dir.path());
    block_writes_of(files.run_path(0));
    frames_until_saved(&mut app);
    log.assert_logged_once(log::Level::Warn, "the run did not save at this level start");
    // The character's gear is the next level's, which the run did not reach.
    assert_eq!(run_level(dir.path()).catalog_id, SOURCE);
    assert_eq!(saved_health(dir.path()), before);
    let saves = &app.session.as_ref().unwrap().saves;
    let run = saves.selected_run().unwrap().level.as_ref().unwrap();
    assert_eq!(run.catalog_id, SOURCE, "the slot says what the file does");
    drop((app, log));

    let log = LogCapture::start();
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    let files = SaveDir::new(dir.path(), MOD_ID);
    block_writes_of(files.world_path());
    frames_until_saved(&mut app);
    log.assert_logged_once(log::Level::Warn, "the previous saves are kept");
    assert_eq!(run_level(dir.path()).catalog_id, DESTINATION);
    assert_eq!(saved_health(dir.path()), Some(40.0));
}

/// The level the menu's list says the run is at.
fn listed_level(app: &App) -> Option<SlotValue> {
    let table = script_ctx(app).slot_table.clone();
    let table = table.borrow();
    table
        .get("saves.runs.0.levelName")
        .and_then(|slot| slot.value.clone())
}

// The list follows the file, written on a thread or, with none to be had, there.
#[test]
fn the_list_of_runs_shows_the_level_a_swap_saved() {
    let shown = [false, true].map(|no_writer_thread| {
        let log = LogCapture::start();
        let dir = tempfile::tempdir().unwrap();
        let mut app = swapped(dir.path());
        app.session.as_mut().unwrap().saves.no_writer_thread = no_writer_thread;
        let before = listed_level(&app);
        frames_until_saved(&mut app);
        assert_eq!(run_level(dir.path()).catalog_id, DESTINATION);
        if no_writer_thread {
            log.assert_logged_once(log::Level::Warn, "no thread to write saves on");
        }
        let after = listed_level(&app);
        assert!(after.is_some() && after != before, "{before:?}, {after:?}");
        after
    });
    assert_eq!(shown[0], shown[1]);
}
