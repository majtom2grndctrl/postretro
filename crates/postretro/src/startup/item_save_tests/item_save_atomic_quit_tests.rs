//! The run is written before its character, and without it the character is not.

use postretro_test_log_capture::LogCapture;

use super::*;
use crate::session::saves::{boot_restore, collect_character_record};
use crate::startup::LevelSource;

const LEVEL: &[Placed] = &[("cash_stack", [-32, 0], &[])];

/// Nothing of the take was saved: the cash is not held, and is there to take.
fn finds_nothing_taken(playing: &mut Playing<'_>, route: &str) {
    playing.resume();
    assert_eq!(playing.cash(), 0, "{route}");
    assert!(playing.there("cash_stack"), "{route}");
}

#[test]
fn p41_failed_run_write_skips_character_write() {
    for exits in [false, true] {
        let log = LogCapture::start();
        let game = game(KEEP, LEVEL);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());
        playing.take_at([-32, 0]);
        let (run, character) = (playing.run_file(), playing.character_file());
        let path = playing.files().run_path(0);
        playing.block_writes_of(path.clone());

        let route = if exits {
            playing.level.app.leave_end_and_save_for_exit();
            "an exit"
        } else {
            playing.quit_to_menu();
            "the menu"
        };
        log.assert_logged_once(
            log::Level::Warn,
            "the run did not save as its player quit; keeping the character as it was",
        );
        assert_eq!(playing.run_file(), run, "{route}");
        assert_eq!(playing.character_file(), character, "{route}");

        // The disk is well again, and a later exit does not write the cash alone.
        playing.let_writes_of(path);
        if !exits {
            playing.level.app.leave_end_and_save_for_exit();
        }
        let mut playing = playing.crash();
        finds_nothing_taken(&mut playing, route);
    }
}

// The process dies between the two writes: the run is ahead of the character,
// never behind, so what was taken is lost and not there twice.
#[test]
fn a_death_between_the_writes_holds_no_take_twice() {
    let game = game(KEEP, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.block_writes_of(playing.files().character_path(0));
    playing.level.app.leave_end_and_save_for_exit();
    playing.let_writes_of(playing.files().character_path(0));
    let mut playing = playing.crash();
    playing.resume();
    assert_eq!(playing.cash(), 0);
    assert!(!playing.there("cash_stack"));
}

// The run's file already says that the take happened, so the character must not
// come back as it was before it: not from the menu, nor after the process ends.
#[test]
fn a_character_that_alone_failed_to_save_comes_back_with_what_its_run_says_it_took() {
    for (keys, saves_at) in [(KEEP, Asks::Menu), (REVERT, Asks::Checkpoint)] {
        for well_again in [false, true] {
            let case = format!("{keys}, {saves_at:?}, the disk well again {well_again}");
            let game = game(keys, LEVEL);
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            playing.take_at([-32, 0]);
            let character = playing.character_file();
            let path = playing.files().character_path(0);
            playing.block_writes_of(path.clone());
            ask(&mut playing, saves_at);
            assert_eq!(playing.character_file(), character, "{case}");
            if well_again {
                playing.let_writes_of(path.clone());
            }
            if !matches!(saves_at, Asks::Menu) {
                playing.quit_to_menu();
            }
            playing.resume();
            assert_eq!(playing.cash(), 100, "{case}");
            assert!(!playing.there("cash_stack"), "{case}");

            if !well_again {
                playing.let_writes_of(path);
            }
            let mut playing = playing.exit();
            playing.resume();
            assert_eq!(playing.cash(), 100, "{case}, in the next process");
            assert!(!playing.there("cash_stack"), "{case}, in the next process");
        }
    }
}

#[test]
fn a_character_that_failed_to_save_outlasts_its_saves_being_read_again() {
    let game = game(KEEP, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.block_writes_of(playing.files().character_path(0));
    playing.quit_to_menu();
    boot_restore(playing.level.app.session.as_mut().unwrap());
    playing.resume();
    assert_eq!(playing.cash(), 100);
    assert!(!playing.there("cash_stack"));
}

#[test]
fn a_deleted_character_whose_save_had_failed_is_not_written_again() {
    let game = game(KEEP, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    let path = playing.files().character_path(0);
    playing.block_writes_of(path.clone());
    playing.quit_to_menu();
    playing.delete_character(0);
    playing.let_writes_of(path.clone());
    playing.level.app.leave_end_and_save_for_exit();
    assert!(!path.exists());
}

/// Everything that saves a run mid-play, and what becomes of the player next.
#[derive(Clone, Copy, Debug)]
enum Asks {
    Checkpoint,
    SaveRun,
    LevelStart,
    PathLoad,
    Menu,
    MenuThenJoin,
    Suspend,
}

fn ask(playing: &mut Playing<'_>, asks: Asks) {
    match asks {
        Asks::Checkpoint => playing.checkpoint("bridge"),
        Asks::SaveRun => playing.save_run(),
        Asks::LevelStart => playing.leave_for(LevelSource::Catalog("hall".into())),
        Asks::PathLoad => playing.leave_for(by_path()),
        Asks::Menu => playing.quit_to_menu(),
        Asks::MenuThenJoin => {
            playing.quit_to_menu();
            playing.join_and_return();
        }
        Asks::Suspend => playing.level.app.suspend_platform(),
    }
}

fn by_path() -> LevelSource {
    LevelSource::Path("maps/never-read.prl".into())
}

/// Save the selected character by itself, as a guest's machine does.
fn save_character_alone(playing: &mut Playing<'_>) -> bool {
    let session = playing.level.app.session.as_mut().unwrap();
    let record = collect_character_record(session).unwrap();
    session.saves.save_selected_character(record)
}

// Whatever asked for the save, the character is not written while its run is not,
// then or later. Once the player has left, the run has nothing left to save.
#[test]
fn a_character_is_never_saved_ahead_of_its_run_whatever_asked() {
    for keys in [KEEP, KEEP_IN_ONE_RUN, REVERT, REVERT_IN_ONE_RUN] {
        for asks in [
            Asks::LevelStart,
            Asks::PathLoad,
            Asks::Menu,
            Asks::MenuThenJoin,
            Asks::Suspend,
        ] {
            let case = format!("{keys}, {asks:?}");
            let game = game(keys, LEVEL);
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            playing.take_at([-32, 0]);
            let (run, character) = (playing.run_file(), playing.character_file());
            let path = playing.files().run_path(0);
            playing.block_writes_of(path.clone());
            ask(&mut playing, asks);
            assert_eq!(playing.run_file(), run, "{case}");
            assert_eq!(playing.character_file(), character, "{case}");

            playing.let_writes_of(path);
            if matches!(asks, Asks::LevelStart | Asks::PathLoad) {
                assert!(!save_character_alone(&mut playing), "{case}");
                assert_eq!(playing.character_file(), character, "{case}");
                playing.fail_to_load();
            }
            let mut playing = playing.exit();
            finds_nothing_taken(&mut playing, &case);
        }
    }
}

// The level goes on after these, so the next save has all of it.
#[test]
fn a_run_that_failed_to_save_mid_level_saves_with_its_character_later() {
    for asks in [Asks::Checkpoint, Asks::SaveRun] {
        for later in [false, true] {
            let case = format!("{asks:?}, saved later {later}");
            let game = game(KEEP, LEVEL);
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            playing.take_at([-32, 0]);
            let character = playing.character_file();
            let path = playing.files().run_path(0);
            playing.block_writes_of(path.clone());
            ask(&mut playing, asks);
            playing.let_writes_of(path);
            assert!(!save_character_alone(&mut playing), "{case}");
            assert_eq!(playing.character_file(), character, "{case}");
            if later {
                playing.save_run();
                assert!(save_character_alone(&mut playing), "{case}");
                let mut playing = playing.crash();
                playing.resume();
                assert_eq!(playing.cash(), 100, "{case}");
                assert!(!playing.there("cash_stack"), "{case}");
            } else {
                finds_nothing_taken(&mut playing.crash(), &case);
            }
        }
    }
}

// Loaded by its path, as from the command line, a level is none of the run's: the
// run stays where it was, with what was taken there.
#[test]
fn leaving_for_a_level_loaded_by_path_saves_what_was_taken_before() {
    let game = game(KEEP, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.checkpoint("bridge");
    playing.take_at([-32, 0]);
    playing.leave_for(by_path());
    let mut playing = playing.crash();
    assert_eq!(playing.saved_at(), ("arena".into(), Some("bridge".into())));
    playing.resume();
    assert_eq!(playing.cash(), 100);
    assert!(!playing.there("cash_stack"));
}

// The world's file is neither's, and saves without them.
#[test]
fn a_failed_run_write_still_saves_the_world() {
    let game = game(KEEP, &[("shrine", [-32, 0], &[])]);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.block_writes_of(playing.files().run_path(0));
    playing.quit_to_menu();
    let playing = playing.crash();
    assert_eq!(playing.slot("progress.world"), 1.0);
}
