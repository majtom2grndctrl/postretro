use postretro_entities::reactions::system_commands::SystemReactionCommand;

use super::*;

/// What `resource` gains each frame, over five of them.
fn gained(shop: &mut Shop, resource: &str) -> Vec<u32> {
    let mut last = shop.count(resource);
    (0..5)
        .map(|_| {
            shop.level.run(1);
            let now = shop.count(resource);
            let gained = now - last;
            last = now;
            gained
        })
        .collect()
}

#[test]
fn p22_a_reaction_that_buys_or_tries_again_runs_once_a_tick() {
    let mut shop = Shop::open_with(
        "penny",
        false,
        r#"
        const again = defineReaction((on: PlayerEventParams) => on.player.transact(penny));
        const retry = defineReaction((on: PlayerEventParams) => on.player.transact(penny));
        export default shopWith([again, retry], [
          players().on(transacted(penny), [again]),
          players().on(refused(penny), [retry]),
        ]);
        "#,
    );
    shop.hold("cash", 500);
    shop.step_on();
    assert_eq!(gained(&mut shop, "sold"), [1; 5]);
    shop.hold("cash", 0);
    shop.level.run(1);
    assert_eq!(gained(&mut shop, "denied"), [1; 5]);
    assert_eq!(gained(&mut shop, "sold"), [0; 5]);
}

/// A shop where a refused `penny`, and a sold `gift`, is heard by `events`.
fn shop_that_tries_again(reaction: &str, events: &str) -> Shop {
    Shop::open_with(
        "penny",
        false,
        &format!(
            r#"
            const again = defineReaction((on: PlayerEventParams) => {reaction});
            const andAgain = defineReaction((on: PlayerEventParams) => {reaction});
            export default shopWith([again, andAgain], [{events}]);
            "#
        ),
    )
}

#[test]
fn p22_each_refused_press_is_heard_and_their_tries_again_run_once_a_tick_together() {
    let mut shop = shop_that_tries_again(
        "on.player.transact(penny)",
        "players().on(refused(penny), [again])",
    );
    shop.press("penny", 10);
    shop.level.run(1);
    assert_eq!(shop.count("denied"), 10);
    assert_eq!(gained(&mut shop, "denied"), [1; 5]);

    // A try again is one with a press refused on its tick.
    for presses in [1, 3] {
        let before = shop.count("denied");
        shop.press("penny", presses);
        shop.level.run(1);
        assert_eq!(shop.count("denied") - before, presses as u32);
        assert_eq!(gained(&mut shop, "denied"), [1; 5]);
    }
}

#[test]
fn p22_two_reactions_or_two_steps_that_try_again_never_grow() {
    let one = "on.player.transact(penny)";
    let two = "[on.player.transact(penny), on.player.transact(penny)]";
    let by_one = "players().on(refused(penny), [again])";
    let by_both = "players().on(refused(penny), [again]), players().on(refused(), [andAgain])";
    for (reaction, events) in [(one, by_both), (two, by_one), (two, by_both)] {
        let mut shop = shop_that_tries_again(reaction, events);
        shop.press("penny", 1);
        shop.level.run(1);
        assert_eq!(gained(&mut shop, "denied"), [1; 5], "{reaction}, {events}");
    }
}

#[test]
fn p22_a_free_sale_made_again_by_two_reactions_to_it_never_grows() {
    let mut shop = shop_that_tries_again(
        "on.player.transact(gift)",
        "players().on(transacted(gift), [again]), players().on(transacted(), [andAgain])",
    );
    shop.press("gift", 1);
    shop.level.run(1);
    // Both reactions buy, and the two sales are heard as one.
    assert_eq!(shop.counts(["sold", "xp"]), [1, 3]);
    shop.level.run(5);
    assert_eq!(shop.counts(["sold", "xp"]), [6, 13]);
}

#[test]
fn p42_a_player_event_that_sells_then_changes_level_is_heard_before_the_level_goes() {
    let mut shop = Shop::open_with(
        "openVault",
        false,
        r#"
        const leave = defineReaction((on: PlayerEventParams) => [on.player.transact(vend), loadLevel("next")]);
        export default shopWith([leave], [players().on(becomes(read(vault.open).ge(1)), [leave])]);
        "#,
    );
    shop.hold("cash", 550);
    shop.step_on();
    assert_eq!(shop.counts(["cash", "slugs", "vended"]), [0, 8, 1]);
    let queued = shop.level.ctx.system_commands.take();
    assert!(
        queued
            .iter()
            .any(|command| matches!(command, SystemReactionCommand::LoadLevel { .. })),
        "the level change is still to come: {queued:?}"
    );
}
