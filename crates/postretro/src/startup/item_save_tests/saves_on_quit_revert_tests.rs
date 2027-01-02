//! `saves.onQuit`: what a quit leaves of a run, and what `saveRun` keeps of it.

use postretro_test_log_capture::LogCapture;

use super::*;
use crate::startup::layer_lifecycle_surface_tests::commit_staged;
use crate::startup::lifecycle::tests::test_app;

const LEVEL: &[Placed] = &[
    ("cash_stack", [-32, 0], &[]),
    ("run_key", [32, 0], &[]),
    ("manual", [96, 0], &[]),
    ("shrine", [160, 0], &[]),
];

/// Cash, the run's slot, the character's and the world's.
fn held(playing: &Playing<'_>) -> (u32, f32, f32, f32) {
    let [run, skill, world] =
        ["progress.run", "progress.skill", "progress.world"].map(|name| playing.slot(name));
    (playing.cash(), run, skill, world)
}

fn take_all(playing: &mut Playing<'_>) {
    for (_, at, _) in LEVEL {
        playing.take_at(*at);
    }
    assert_eq!(held(playing), (100, 1.0, 1.0, 1.0));
}

#[derive(Clone, Copy, Debug)]
enum Route {
    Menu,
    Exit,
    AnotherGame,
}

fn quit_by<'g>(mut playing: Playing<'g>, route: Route) -> Playing<'g> {
    match route {
        Route::Menu => playing.quit_to_menu(),
        Route::Exit => playing = playing.exit(),
        Route::AnotherGame => {
            playing.quit_to_menu();
            playing.join_and_return();
        }
    }
    playing
}

const ROUTES: [Route; 3] = [Route::Menu, Route::Exit, Route::AnotherGame];

#[test]
fn revert_discards_unsaved_gear_skills_run_slots_keeps_world_slots_and_save_run_preserves_seam_pose()
 {
    for keys in [REVERT, REVERT_IN_ONE_RUN] {
        for route in ROUTES {
            for saves_first in [false, true] {
                let case = format!("{keys}, {route:?}, saveRun {saves_first}");
                let game = game(keys, LEVEL);
                let dir = tempfile::tempdir().unwrap();
                let mut playing = game.begin(dir.path());
                playing.checkpoint("bridge");
                take_all(&mut playing);
                if saves_first {
                    playing.save_run();
                }
                let after = match saves_first {
                    true => (100, 1.0, 1.0, 1.0),
                    false => (0, 0.0, 0.0, 1.0),
                };
                let mut playing = quit_by(playing, route);
                // The menu shows what was saved. With no pawn, the cash is the
                // character's file's.
                let menu = ["progress.skill", "progress.world"].map(|name| playing.slot(name));
                assert_eq!(menu, [after.2, after.3], "{case}: the menu");
                let saved = playing.character_file().loadout.reserve;
                assert_eq!(saved.get("cash").copied().unwrap_or(0), after.0, "{case}");

                playing.resume();
                assert_eq!(held(&playing), after, "{case}");
                assert_eq!(playing.there("cash_stack"), !saves_first, "{case}");
                assert_eq!(
                    playing.saved_at(),
                    ("arena".into(), Some("bridge".into())),
                    "{case}"
                );
            }
        }
    }
}

// The menu's own next save must not write back what the quit dropped, nor the
// next level start carry it in.
#[test]
fn a_mod_with_one_run_starts_its_next_level_with_what_was_saved() {
    let game = game(REVERT_IN_ONE_RUN, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    take_all(&mut playing);
    playing.quit_to_menu();
    assert_eq!(playing.slot("progress.run"), 0.0);
    playing.go("hall");
    assert_eq!(held(&playing), (0, 0.0, 0.0, 1.0));
}

#[test]
fn a_manifest_that_says_nothing_of_quitting_keeps_the_run() {
    for keys in [
        KEEP,
        "saves: { characterSlots: 2, runSlots: 2, onQuit: \"keep\" }",
    ] {
        for route in ROUTES {
            let game = game(keys, LEVEL);
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            take_all(&mut playing);
            let mut playing = quit_by(playing, route);
            playing.resume();
            assert_eq!(held(&playing), (100, 1.0, 1.0, 1.0), "{keys}, {route:?}");
        }
    }
}

#[test]
fn save_run_outside_a_played_level_changes_nothing_and_warns_once() {
    let log = LogCapture::start();
    let game = game(KEEP, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.quit_to_menu();
    let before = (playing.run_file(), playing.character_file());
    playing.save_run();
    playing.save_run();
    assert_eq!((playing.run_file(), playing.character_file()), before);
    log.assert_logged_once(
        log::Level::Warn,
        "saveRun refused: no level is being played",
    );

    assert!(
        playing
            .level
            .app
            .join_from_frontend(([127, 0, 0, 1], 9).into())
    );
    let before = (playing.run_file(), playing.character_file());
    playing.save_run();
    playing.save_run();
    assert_eq!((playing.run_file(), playing.character_file()), before);
    log.assert_logged_once(
        log::Level::Warn,
        "saveRun refused: a connected client saves no run",
    );
}

#[test]
fn a_hot_reload_changes_what_quitting_does() {
    let mut app = test_app();
    app.session.as_mut().unwrap().saves.set_run_active(true);
    let root = tempfile::tempdir().unwrap();
    for (saves, goes_back) in [
        (r#"saves: { onQuit: "revert" }"#, true),
        (r#"saves: { onQuit: "keep" }"#, false),
        (r#"saves: { onQuit: "revert" }"#, true),
        ("", false),
    ] {
        let manifest = format!(r#"{{ name: "Saves", id: "saves", version: "1", {saves} }}"#);
        std::fs::write(
            root.path().join("start-script.js"),
            format!("globalThis.__postretroModManifest = {manifest};"),
        )
        .unwrap();
        commit_staged(&mut app, root.path());
        let session = app.session.as_ref().unwrap();
        assert_eq!(session.saves.quit_goes_back(), goes_back, "`{saves}`");
    }
}
