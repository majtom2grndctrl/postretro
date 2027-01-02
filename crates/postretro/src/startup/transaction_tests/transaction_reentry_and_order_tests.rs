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
