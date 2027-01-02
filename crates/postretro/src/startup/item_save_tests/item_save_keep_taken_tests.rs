//! A point that keeps its take holds it for the run, whatever its item is.

use super::super::item_level_fixture_tests::{fire, frames_until_back, holds, point, stand_on};
use super::*;

const KEPT: &[(&str, &str)] = &[("keep_taken", "1")];

/// Cash, a key whose reaction raises a run slot, an item that does both, one
/// for sale, and one whose reaction raises a saved slot of its taker's.
const SHAPES: &[Placed] = &[
    ("cash_stack", [-32, 0], KEPT),
    ("run_key", [32, 0], KEPT),
    ("cash_key", [96, 0], KEPT),
    ("manual", [160, 0], KEPT),
    (
        "paid_key",
        [224, 0],
        &[
            ("keep_taken", "1"),
            ("price", "50"),
            ("price_resource", "cash"),
        ],
    ),
];

/// The cash carried, the run's slot, the character's, and the points still full.
fn ledger(playing: &Playing<'_>) -> (u32, f32, f32, Vec<&'static str>) {
    let full = SHAPES.iter().map(|(item, ..)| *item);
    (
        playing.cash(),
        playing.slot("progress.run"),
        playing.slot("progress.skill"),
        full.filter(|item| playing.there(item)).collect(),
    )
}

fn take_all(playing: &mut Playing<'_>) {
    for (item, at, _) in SHAPES {
        match *item {
            "paid_key" => playing.buy_at(*at),
            _ => playing.take_at(*at),
        }
    }
    assert_eq!(ledger(playing), (60, 111.0, 1.0, vec![]), "all taken");
}

#[test]
fn seam_return_restart_continue_new_run_and_p14_keep_vs_revert_across_item_shapes() {
    let all: Vec<&str> = SHAPES.iter().map(|(item, ..)| *item).collect();

    // Kept: gone with everything they did, through every way back into the level
    // but a new run.
    let keep = game(KEEP, SHAPES);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = keep.begin(dir.path());
    assert_eq!(ledger(&playing), (0, 0.0, 0.0, all.clone()));
    take_all(&mut playing);
    let taken = (60, 111.0, 1.0, vec![]);
    playing.restart();
    assert_eq!(ledger(&playing), taken, "restartLevel");
    playing.go("hall");
    playing.go("arena");
    assert_eq!(ledger(&playing), taken, "leaving and returning");
    playing.quit_to_menu();
    playing.resume();
    assert_eq!(ledger(&playing), taken, "Continue");
    let mut playing = playing.exit();
    playing.resume();
    assert_eq!(ledger(&playing), taken, "another process");
    playing.quit_to_menu();
    playing.new_run(1);
    assert_eq!(
        ledger(&playing),
        (60, 0.0, 1.0, all.clone()),
        "a new run has its character's, and nothing taken"
    );

    // Quit at once after taking them, under either rule.
    for (keys, after) in [(KEEP, taken), (REVERT, (0, 0.0, 0.0, all))] {
        let game = game(keys, SHAPES);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());
        take_all(&mut playing);
        playing.quit_to_menu();
        playing.resume();
        assert_eq!(ledger(&playing), after, "{keys}: the menu and Continue");
    }
}

#[test]
fn a_point_refilled_before_leaving_is_full_and_a_timer_starts_over_with_the_level() {
    const SECOND: usize = 60;
    let game = game(
        KEEP,
        &[
            ("cash_stack", [-32, 0], KEPT),
            (
                "cash_key",
                [96, 0],
                &[("keep_taken", "1"), ("respawn_ms", "1000")],
            ),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.take_at([96, 0]);
    playing.level.run(SECOND / 2);
    fire(&playing.level, point(&playing.level, "cash_stack"));
    playing.go("hall");
    playing.go("arena");
    assert!(playing.there("cash_stack"), "refilled before leaving");
    let timed = point(&playing.level, "cash_key");
    assert!(!holds(&playing.level, timed));
    // Its second began with the two frames the arrival ran.
    let back = frames_until_back(&mut playing.level, timed, 2 * SECOND);
    assert_eq!(back, Some(SECOND - 2));
}

#[test]
fn the_games_rule_keeps_where_a_point_says_nothing() {
    let game = game(
        &format!("{KEEP}, itemSpawns: {{ keepTaken: true }}"),
        &[
            ("cash_stack", [-32, 0], &[]),
            ("cash_key", [96, 0], &[("keep_taken", "0")]),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.take_at([96, 0]);
    playing.restart();
    assert!(!playing.there("cash_stack"), "the game keeps it");
    assert!(playing.there("cash_key"), "and the point says not");
}

// A point that hands out one each remembers who, not that it is empty.
#[test]
fn a_host_finds_no_second_item_of_a_kept_point_for_each() {
    let game = game(
        KEEP,
        &[(
            "cash_stack",
            [-32, 0],
            &[("keep_taken", "1"), ("per_player", "1")],
        )],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    assert_eq!(playing.cash(), 100);
    for way_back in ["restart", "Continue"] {
        match way_back {
            "restart" => playing.restart(),
            _ => {
                playing.quit_to_menu();
                playing.resume();
            }
        }
        assert!(playing.there("cash_stack"), "{way_back}: for anybody else");
        stand_on(&playing.level, [-32, 0]);
        playing.level.run(5);
        assert_eq!(playing.cash(), 100, "{way_back}");
        stand_on(&playing.level, AWAY);
        playing.level.frame();
    }
    let saved = playing.saved_map("arena");
    assert_eq!(saved.emptied_points[0].takers.len(), 1);
}
