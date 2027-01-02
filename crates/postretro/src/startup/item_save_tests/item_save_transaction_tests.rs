//! A payment and what it bought are saved together or not at all.

use super::super::item_level_fixture_tests::carried;
use super::*;
use crate::startup::LevelSource;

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
fn a_save_in_the_reaction_that_sells_saves_what_the_sale_fired() {
    for (saves, checkpoint) in [
        ("checkpoint(\"counter\")", Some("counter")),
        ("saveRun()", None),
        ("checkpoint(\"counter\"), saveRun()", Some("counter")),
        ("saveRun(), checkpoint(\"counter\")", Some("counter")),
    ] {
        let ending = format!(
            r#"
            const sellThenSave = sells("sellThenSave", buyShells as never, {saves});
            const game = saveMod({{ {REVERT} }}) as any;
            game.reactions = [...game.reactions, sellThenSave];
            game.playerEvents = [
              ...game.playerEvents, players().on(pickedUp(savingDeal), [sellThenSave]),
            ];
            export default game;
            "#
        );
        let game = game_ending(&ending, LEVEL);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());
        playing.take_at([-32, 0]);
        // One frame, at whose end the saves asked for in it run.
        stand_on(&playing.level, [160, 0]);
        playing.frame();
        assert_eq!(playing.saved_at().1.as_deref(), checkpoint, "{saves}");
        let mut playing = playing.crash();
        playing.resume();
        assert_eq!(books(&playing), (50, 8, 0.0, 1.0), "{saves}");
    }
}

/// A sale of vigor that sells shells too, whose own event is due a tick later.
fn one_sale_makes_another(keys: &str) -> Game {
    let ending = format!(
        r#"
        const game = saveMod({{ {keys} }}) as any;
        game.playerEvents = [
          ...game.playerEvents, players().on(transacted(raiseVigor), [sellShells]),
        ];
        export default game;
        "#
    );
    game_ending(&ending, LEVEL)
}

#[test]
fn a_sale_made_by_a_reaction_to_another_is_saved_with_what_it_fired() {
    for asks in [
        "checkpoint",
        "saveRun",
        "level start",
        "menu",
        "exit",
        "suspend",
    ] {
        let game = one_sale_makes_another(KEEP);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());
        playing.take_at([-32, 0]);
        stand_on(&playing.level, [96, 0]);
        playing.frame();
        let (paid, heard) = ((0, 8, 1.0, 0.0), (0, 8, 1.0, 1.0));
        assert_eq!(books(&playing), paid, "{asks}: not heard of yet");
        match asks {
            "checkpoint" => playing.checkpoint("counter"),
            "saveRun" => playing.save_run(),
            "level start" => playing.leave_for(LevelSource::Catalog("hall".into())),
            "menu" => playing.quit_to_menu(),
            "exit" => playing.level.app.leave_end_and_save_for_exit(),
            _ => playing.level.app.suspend_platform(),
        }
        if matches!(asks, "checkpoint" | "saveRun") {
            playing.run(3);
            assert_eq!(books(&playing), heard, "{asks}: heard of once");
        }
        let mut playing = playing.crash();
        playing.resume();
        assert_eq!(books(&playing), heard, "{asks}");
    }
}

// What a reaction fires, or a command's end, runs after the sale's own events: a
// sale it comes to waits too.
#[test]
fn a_sale_that_a_save_comes_to_by_another_reaction_waits_for_the_next_tick() {
    for body in [
        "() => [fire(give)]",
        r#"(on: PlayerEventParams) => ({ ...on.player.addSlot(progress.skill, 0), onComplete: "give" })"#,
    ] {
        let ending = format!(
            r#"
            import {{ fire }} from "postretro";
            const bonus = defineTransaction({{ gives: [xp.amount(1)] }});
            const give = defineReaction("give", {{
              primitive: "transact", tag: "vex", args: {{ transaction: bonus }},
            }} as never);
            const pass = defineReaction("pass", ({body}) as never);
            const transactions = [buyShells, raiseVigor, bonus];
            const game = saveMod({{ {KEEP}, transactions }}) as any;
            game.reactions = [...game.reactions, give, pass];
            game.playerEvents = [
              ...game.playerEvents,
              players().on(transacted(raiseVigor), [sellShells]),
              players().on(transacted(buyShells), [pass]),
              players().on(transacted(bonus), [raises[1]]),
            ];
            export default game;
            "#
        );
        let game = game_ending(&ending, LEVEL);
        let bonus = |playing: &Playing<'_>| {
            let given = carried(&playing.level, "xp");
            (given, playing.slot("progress.run"))
        };
        for asks in ["checkpoint", "level start", "menu"] {
            let case = format!("{asks}: {body}");
            let dir = tempfile::tempdir().unwrap();
            let mut playing = game.begin(dir.path());
            let pawn = playing.level.pawn;
            let mut registry = playing.level.ctx.registry.borrow_mut();
            registry.set_tags(pawn, vec!["vex".into()]).unwrap();
            drop(registry);
            playing.take_at([-32, 0]);
            stand_on(&playing.level, [96, 0]);
            playing.frame();
            assert_eq!(bonus(&playing), (0, 0.0), "{case}: shells not heard of yet");
            match asks {
                "checkpoint" => playing.checkpoint("counter"),
                "level start" => playing.leave_for(LevelSource::Catalog("hall".into())),
                _ => playing.quit_to_menu(),
            }
            if asks == "checkpoint" {
                assert_eq!(bonus(&playing), (0, 1.0), "{case}: not sold yet");
                playing.run(3);
                assert_eq!(bonus(&playing), (1, 11.0), "{case}: sold and heard once");
            }
            let mut playing = playing.crash();
            playing.resume();
            assert_eq!(bonus(&playing), (0, 1.0), "{case}");
        }
    }
}

// Nothing is bought while the save reads the player: not paid for and unheard of,
// and not given up.
#[test]
fn a_reaction_that_tries_again_until_paid_goes_on_after_a_save() {
    let ending = format!(
        r#"
        import {{ refused }} from "postretro";
        const game = saveMod({{ {KEEP} }}) as any;
        game.playerEvents = [
          ...game.playerEvents, players().on(refused(buyShells), [sellShells]),
        ];
        export default game;
        "#
    );
    let game = game_ending(&ending, LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at([32, 0]);
    playing.run(2);
    playing.checkpoint("counter");
    playing.run(2);
    assert_eq!(books(&playing), (0, 0, 0.0, 0.0));
    playing.take_at([-32, 0]);
    playing.run(2);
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
    assert_eq!(playing.slot("progress.run"), 1.0);
    playing.quit_to_menu();
    playing.resume();
    playing.run(90);
    assert_eq!((playing.cash(), playing.slot("progress.run")), (100, 1.0));
    assert!(!playing.there("cash_stack"));
}
