//! The save a swap makes: read on its frame, written on the next, and never over a
//! later one.
//! See: context/lib/scripting.md §5 (Durable State Store) · context/lib/entity_model.md §7e

use std::path::Path;
use std::time::Duration;

use postretro_entities::components::health::HealthComponent;
use postretro_sim::scripting::save_files::{SaveDir, read_document};
use postretro_test_log_capture::LogCapture;

use super::lifecycle_swap_test_fixtures::{ended_swap, hold_beyond, pace, step_to_the_end};
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_checkpoint_tests::*;
use super::seam_test_fixtures::*;
use super::*;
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

// P40: the swap frame reads what it saves and touches no file; the next frame writes
// it first.
#[test]
fn a_swap_saves_what_its_player_left_with_on_the_frame_after() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = swapped(dir.path());
    assert_eq!(run_level(dir.path()).catalog_id, SOURCE);
    assert_ne!(saved_health(dir.path()), Some(40.0));
    app.change_levels();
    assert_eq!(run_level(dir.path()), seam_level(Some(saved_pose())));
    assert_eq!(saved_health(dir.path()), Some(40.0));
    assert!(app.swap_under_way().is_none() || app.level.is_some());

    // Nothing is left to write a second time.
    hurt(&app, 25.0);
    app.harvest_bound_pawns_for_save();
    let session = app.session.as_mut().unwrap();
    crate::session::progress_save::save_world_and_character(session).unwrap();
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
