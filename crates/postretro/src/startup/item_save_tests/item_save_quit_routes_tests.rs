//! Every way of quitting leaves what one quit left.

use super::super::item_level_fixture_tests::standing;
use super::*;

const LEVEL: &[Placed] = &[("cash_stack", [-32, 0], &[])];

/// What the player did: took the cash, and put a weapon down.
fn play(playing: &mut Playing<'_>) {
    playing.take_at([-32, 0]);
    stand_on(&playing.level, AWAY);
    playing.level.drop_pressed = true;
    playing.level.frame();
    playing.level.frame();
    assert_eq!(
        (playing.cash(), standing(&playing.level, "revolver")),
        (100, 1)
    );
}

fn finds_it_as_left(playing: &mut Playing<'_>, route: &str) {
    playing.resume();
    assert_eq!(playing.cash(), 100, "{route}");
    assert!(!playing.there("cash_stack"), "{route}");
    assert_eq!(standing(&playing.level, "revolver"), 1, "{route}");
}

#[test]
fn p38_menu_then_exit_join_and_return_and_mid_load_exit_with_or_without_backdrop_and_saves_block() {
    for keys in [KEEP, KEEP_IN_ONE_RUN, "version: \"0.1.0\""] {
        for backdrop in [false, true] {
            let ending = format!("export default saveMod({{ {keys} }}, [revolver]);");
            let game = game_ending(&ending, LEVEL);
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            play(&mut playing);
            let at_menu = |playing: &mut Playing<'_>| {
                playing.quit_to_menu();
                if backdrop {
                    playing.show_behind_the_menu("arena");
                }
            };

            at_menu(&mut playing);
            let mut playing = playing.exit();
            finds_it_as_left(&mut playing, "the menu, then the desktop");

            at_menu(&mut playing);
            playing.join_and_return();
            finds_it_as_left(&mut playing, "another game, and back");

            at_menu(&mut playing);
            playing.ask_to_continue();
            playing.level.app.drain_level_requests();
            let mut playing = playing.exit();
            finds_it_as_left(&mut playing, "an exit as Continue loads");

            let mut playing = playing.exit();
            finds_it_as_left(&mut playing, "an exit from the level");

            playing.level.app.suspend_platform();
            let mut playing = playing.crash();
            finds_it_as_left(&mut playing, "a suspend");
        }
    }
}

#[test]
fn a_level_behind_the_menu_adds_nothing_to_the_run_and_takes_nothing_from_it() {
    let game = game(KEEP_IN_ONE_RUN, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.quit_to_menu();
    let kept = playing.run_file();
    playing.show_behind_the_menu("arena");
    assert!(
        playing.there("cash_stack"),
        "the menu shows the level as built"
    );
    playing.level.app.leave_end_and_save_for_exit();
    let after = playing.run_file();
    assert_eq!((after.maps, after.level), (kept.maps, kept.level));
    assert_eq!(playing.character_file().loadout.reserve["cash"], 100);
}
