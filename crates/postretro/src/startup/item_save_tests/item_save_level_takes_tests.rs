//! What was taken since the level began is remembered with what it gave, until
//! the level starts afresh.

use super::super::item_level_fixture_tests::fire;
use super::*;

const LEVEL: &[Placed] = &[
    ("cash_stack", [-32, 0], &[]),
    ("cash_key", [32, 0], &[]),
    ("door_key", [96, 0], &[]),
    ("lever", [160, 0], &[]),
    (
        "paid_key",
        [224, 0],
        &[("price", "50"), ("price_resource", "cash")],
    ),
];

#[test]
fn saved_give_or_priced_items_remembered_keys_reset_p36_checkpoint_crash_per_player_and_trigger_refire()
 {
    for keys in [KEEP, REVERT] {
        let game = game(keys, LEVEL);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());

        // Taken before the checkpoint: held, and gone, whatever ends the game.
        playing.take_at([-32, 0]);
        playing.take_at([96, 0]);
        playing.take_at([160, 0]);
        playing.buy_at([224, 0]);
        assert_eq!(playing.cash(), 50);
        assert_eq!(playing.slot("progress.door"), 11.0);
        playing.checkpoint("bridge");
        // Taken after it, and lost with it.
        playing.take_at([32, 0]);
        assert_eq!((playing.cash(), playing.slot("progress.run")), (60, 110.0));

        for crash in ["a crash", "another straight after Continue"] {
            playing = playing.crash();
            playing.resume();
            assert_eq!(playing.cash(), 50, "{keys}: {crash}");
            assert_eq!(playing.slot("progress.run"), 100.0, "{keys}: {crash}");
            assert!(!playing.there("cash_stack"), "{keys}: {crash}");
            assert!(!playing.there("paid_key"), "{keys}: {crash}");
            assert!(playing.there("cash_key"), "{keys}: {crash}");
            assert_eq!(
                playing.saved_at(),
                ("arena".into(), Some("bridge".into())),
                "{keys}: {crash}"
            );
            // What a save does not hold is undone, and its key is back for it.
            assert_eq!(playing.slot("progress.door"), 0.0, "{keys}: {crash}");
            assert!(playing.there("door_key") && playing.there("lever"));
        }
        playing.take_at([96, 0]);
        assert_eq!(playing.slot("progress.door"), 10.0, "it opens again");

        playing.quit_to_menu();
        playing.resume();
        assert_eq!(playing.cash(), 50);
        assert!(!playing.there("cash_stack"), "{keys}: a quit");

        // A trigger is fresh after Continue, and fills the point it fires.
        let stack = point(&playing.level, "cash_stack");
        fire(&playing.level, stack);
        assert!(playing.there("cash_stack"));
        playing.take_at([-32, 0]);
        assert_eq!(playing.cash(), 150);

        playing.restart();
        assert_eq!(playing.cash(), 150, "{keys}");
        for (item, ..) in LEVEL {
            assert!(playing.there(item), "{keys}: {item} after restartLevel");
        }
        playing.take_at([-32, 0]);
        playing.go("hall");
        playing.go("arena");
        assert!(playing.there("cash_stack"), "{keys}: after a return");
    }
}

// What it lists counts, not what its taker had room for.
#[test]
fn a_take_at_the_cash_limit_is_remembered_and_a_refilled_point_is_full_again() {
    let game = game(
        KEEP,
        &[("cash_stack", [-32, 0], &[]), ("cash_lever", [32, 0], &[])],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    for _ in 0..10 {
        playing.take_at([-32, 0]);
        let stack = point(&playing.level, "cash_stack");
        fire(&playing.level, stack);
    }
    assert_eq!(playing.cash(), 999);
    playing.take_at([32, 0]);
    assert_eq!((playing.cash(), playing.slot("progress.door")), (999, 1.0));
    playing.quit_to_menu();
    playing.resume();
    assert!(playing.there("cash_stack"), "full when it was saved");
    assert!(!playing.there("cash_lever"), "it lists cash");
}

#[test]
fn a_point_for_each_remembers_each_taker_until_it_returns_theirs() {
    let game = game(KEEP, &[("cash_stack", [-32, 0], &[("per_player", "1")])]);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.checkpoint("bridge");
    let mut playing = playing.crash();
    playing.resume();
    playing.take_at([-32, 0]);
    assert_eq!(playing.cash(), 100, "theirs is taken");
    let stack = point(&playing.level, "cash_stack");
    fire(&playing.level, stack);
    playing.quit_to_menu();
    playing.resume();
    playing.take_at([-32, 0]);
    assert_eq!(playing.cash(), 200, "a fire gave it back to them");
}

// One take is all such a point gives, so nobody in particular has had theirs.
#[test]
fn a_point_that_credited_everyone_is_empty_for_everyone_after_continue() {
    let ending = format!(
        r#"
        const supply = item("supply", [cash.amount(10)], {{ credits: "everyone" }});
        const game = saveMod({{ {KEEP} }}) as any;
        game.entities = [...game.entities, supply];
        export default game;
        "#
    );
    let game = game_ending(&ending, &[("supply", [-32, 0], &[("per_player", "1")])]);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.quit_to_menu();
    assert!(
        playing.saved_map("arena").emptied_points[0]
            .takers
            .is_empty()
    );
    playing.resume();
    assert!(!playing.there("supply"));
    playing.take_at([-32, 0]);
    assert_eq!(playing.cash(), 10);
}
