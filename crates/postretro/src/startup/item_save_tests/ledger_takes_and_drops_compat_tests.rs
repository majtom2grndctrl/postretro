//! A save from before the game or its map changed still loads, and what it
//! remembers that is no longer there is forgotten.

use postretro_test_log_capture::LogCapture;

use super::super::item_level_fixture_tests::{PUT_DOWN, carries, standing};
use super::*;

const KEPT: &[(&str, &str)] = &[("keep_taken", "1")];
const BEFORE: &[Placed] = &[
    ("cash_stack", [-32, 0], KEPT),
    ("cash_key", [32, 0], KEPT),
    ("lever", [96, 0], KEPT),
    ("revolver", [160, 0], KEPT),
];

/// Everything taken, the revolver on the floor, and the game quit.
fn save_it(dir: &std::path::Path) {
    let game = game(KEEP, BEFORE);
    let mut playing = game.begin(dir);
    for (_, at, _) in BEFORE {
        playing.take_at(*at);
    }
    stand_on(&playing.level, AWAY);
    playing.level.drop_pressed = true;
    playing.level.frame();
    playing.level.frame();
    playing.quit_to_menu();
    let saved = playing.saved_map("arena");
    assert_eq!(saved.emptied_points.len(), 4);
    assert_eq!(saved.dropped_weapons.len(), 1);
}

#[test]
fn pre_change_save_and_moved_or_removed_map_points_load_cleanly() {
    let log = LogCapture::start();
    let dir = tempfile::tempdir().unwrap();
    save_it(dir.path());

    // `cash_stack` stands where it stood, `cash_key` a metre off, and `lever`
    // has gone; where it stood is another item, and there is a new one.
    let edited = game(
        KEEP,
        &[
            ("manual", [96, 0], KEPT),
            ("cash_key", [72, 0], KEPT),
            ("run_key", [-96, 0], KEPT),
            ("cash_stack", [-32, 0], KEPT),
            ("revolver", [160, 0], KEPT),
        ],
    );
    let mut playing = edited.boot(dir.path());
    playing.resume();
    assert_eq!(playing.cash(), 110);
    let there =
        ["cash_stack", "revolver", "cash_key", "manual", "run_key"].map(|item| playing.there(item));
    assert_eq!(there, [false, false, true, true, true]);
    assert_eq!(standing(&playing.level, "revolver"), 1);
    log.assert_logged_once(
        log::Level::Info,
        "remembers 2 taken item(s) this map no longer places",
    );
    playing.quit_to_menu();
    let kept = playing.saved_map("arena").emptied_points;
    let mut kept: Vec<_> = kept.iter().map(|point| point.item.as_str()).collect();
    kept.sort_unstable();
    assert_eq!(
        kept,
        ["cash_stack", "revolver"],
        "the lost ones are dropped"
    );
}

// A file written before a run remembered its items has no such section.
#[test]
fn a_save_without_the_section_finds_every_point_full() {
    let dir = tempfile::tempdir().unwrap();
    save_it(dir.path());
    let game = game(KEEP, BEFORE);
    let mut playing = game.boot(dir.path());
    let path = playing.files().run_path(0);
    let text = std::fs::read(&path).unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(&text).unwrap();
    assert!(file.as_object_mut().unwrap().remove("maps").is_some());
    drop(playing);
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();

    playing = game.boot(dir.path());
    playing.resume();
    assert_eq!(playing.cash(), 110, "the character is as it was");
    for (item, ..) in BEFORE {
        assert!(playing.there(item), "{item}");
    }
    assert_eq!(standing(&playing.level, "revolver"), 1, "its point's own");
}

// The mod lost the weapon, and another is no longer one to take.
#[test]
fn a_dropped_weapon_the_mod_no_longer_has_is_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    save_it(dir.path());
    let without = game_ending(
        &format!(
            "const game = saveMod({{ {KEEP} }}) as any;
             game.entities = game.entities.filter((entity: any) => entity !== revolver);
             export default game;"
        ),
        &BEFORE[..3],
    );
    let mut playing = without.boot(dir.path());
    playing.resume();
    assert_eq!(standing(&playing.level, "revolver"), 0);
    playing.take_at(PUT_DOWN);
    assert_eq!(carries(&playing.level, "revolver"), 0);
    playing.quit_to_menu();
    assert!(playing.saved_map("arena").dropped_weapons.is_empty());
}

// The point now hands out one each, or no longer does.
#[test]
fn a_take_survives_a_point_that_changed_who_it_is_for() {
    const EACH: &[(&str, &str)] = &[("keep_taken", "1"), ("per_player", "1")];
    const FOR_ONE: &[Placed] = &[("cash_stack", [-32, 0], KEPT)];
    const FOR_EACH: &[Placed] = &[("cash_stack", [-32, 0], EACH)];
    for (before, after, cash) in [(FOR_EACH, FOR_ONE, 100), (FOR_ONE, FOR_EACH, 200)] {
        let dir = tempfile::tempdir().unwrap();
        let old = game(KEEP, before);
        let mut playing = old.begin(dir.path());
        playing.take_at([-32, 0]);
        playing.quit_to_menu();
        drop(playing);
        let new = game(KEEP, after);
        let mut playing = new.boot(dir.path());
        playing.resume();
        playing.take_at([-32, 0]);
        // A take nobody is named for keeps nobody from one of their own.
        assert_eq!(playing.cash(), cash);
    }
}
