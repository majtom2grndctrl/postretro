//! A payment and what it bought are saved together or not at all.

use super::super::item_level_fixture_tests::carried;
use super::*;

const LEVEL: &[Placed] = &[
    ("cash_stack", [-32, 0], &[]),
    ("shell_deal", [32, 0], &[]),
    ("vigor_deal", [96, 0], &[]),
    ("saving_deal", [160, 0], &[]),
];

/// Cash, shells bought, the skill bought, and the sales the run heard of.
type Books = (u32, u32, f32, f32);

fn books(playing: &Playing<'_>) -> Books {
    (
        playing.cash(),
        carried(&playing.level, "shells"),
        playing.slot("progress.skill"),
        playing.slot("progress.run"),
    )
}

#[test]
fn buy_shells_and_raise_vigor_stay_atomic_across_quit_checkpoint_and_crash() {
    let deals: [([i32; 2], Books); 2] =
        [([32, 0], (50, 8, 0.0, 1.0)), ([96, 0], (50, 0, 1.0, 0.0))];
    let unsold = (100, 0, 0.0, 0.0);
    for (deal, sold) in deals {
        for (keys, saves, quits, expected) in [
            (KEEP, false, true, sold),
            (KEEP, true, false, sold),
            (KEEP, false, false, unsold),
            (REVERT, false, true, unsold),
            (REVERT, true, true, sold),
        ] {
            let game = game(keys, LEVEL);
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            playing.take_at([-32, 0]);
            playing.checkpoint("paid");
            playing.take_at(deal);
            assert_eq!(books(&playing), sold);
            if saves {
                playing.checkpoint("bought");
            }
            if quits {
                playing.quit_to_menu();
            } else {
                playing = playing.crash();
            }
            playing.resume();
            let case = format!("{keys}, saved {saves}, quit {quits}, at {deal:?}");
            assert_eq!(books(&playing), expected, "{case}");
        }
    }
}

// P42: the sale's own event runs before the save its reaction asks for next.
#[test]
fn a_checkpoint_in_the_reaction_that_sells_saves_what_the_sale_fired() {
    let game = game(KEEP, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.take_at([160, 0]);
    playing.level.app.dispatch_system_commands();
    assert_eq!(playing.saved_at().1.as_deref(), Some("counter"));
    let mut playing = playing.crash();
    playing.resume();
    assert_eq!(books(&playing), (50, 8, 0.0, 1.0));
}

// A quit loses what its reaction was still waiting to do, and nothing before it.
#[test]
fn a_quit_during_a_takes_wait_keeps_the_take_and_the_steps_before_it() {
    let ending = format!(
        r#"
        import {{ wait }} from "postretro";
        const slow = defineReaction("slow", () => [
          updateState(progress.run, read(progress.run).plus(1)), wait(1000),
          updateState(progress.run, read(progress.run).plus(10)),
        ] as never);
        const game = saveMod({{ {KEEP} }}) as any;
        game.reactions = [...game.reactions, slow];
        game.playerEvents = [players().on(pickedUp(cashStack), [slow])];
        export default game;
        "#
    );
    let game = game_ending(&ending, &LEVEL[..1]);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([-32, 0]);
    playing.level.app.dispatch_system_commands();
    assert_eq!(playing.slot("progress.run"), 1.0);
    playing.quit_to_menu();
    playing.resume();
    playing.level.run(90);
    playing.level.app.dispatch_system_commands();
    assert_eq!((playing.cash(), playing.slot("progress.run")), (100, 1.0));
    assert!(!playing.there("cash_stack"));
}
