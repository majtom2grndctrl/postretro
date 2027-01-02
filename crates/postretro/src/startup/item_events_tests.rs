//! What a take fires: the point's `on_taken`, the level script's
//! `on("taken", …)` and the mod's `pickedUp`.
//! See: context/lib/scripting.md §12 (Item events)

use super::item_level_fixture_tests::{
    carried, health, install, mod_with, place, set_health, stand_on, standing,
};
use super::map_groups_test_map::RoomMap;

const KIT: [i32; 2] = [-32, 0];
const SHELLS: [i32; 2] = [64, 0];

/// Damage shows that the gives came first: healing 25 from 90 stops at 100, so
/// a hit before it would leave the player with more.
const LEVEL: &str = r#"
import { defineReaction, getMapEntities } from "postretro";
import type { ItemTakenParams } from "postretro";
const named = defineReaction("named", (on: ItemTakenParams) => on.activators.damage(10));
const scripted = defineReaction("scripted", (on: ItemTakenParams) => on.activators.damage(20));
export function setupLevel() {
  return {
    reactions: [named, scripted],
    itemEvents: getMapEntities("itemSpawn", { tag: "kit" }).map((s) => s.on("taken", [scripted])),
  };
}
"#;

fn listening_mod() -> String {
    mod_with(
        r#"
        const any = defineReaction((on: PlayerEventParams) => on.player.grantResource(tokens, 1));
        const kit = defineReaction((on: PlayerEventParams) => on.player.damage(5));
        const kitHeard = defineReaction((on: PlayerEventParams) => on.player.grantResource(ofOne, 1));
        export default defineMod({
          ...base,
          entities: [...items, body([])],
          reactions: [any, kit, kitHeard],
          playerEvents: [
            players().on(pickedUp(), [any]),
            players().on(pickedUp(medkit), [kit, kitHeard]),
          ],
        });
        "#,
    )
}

#[test]
fn on_taken_member_on_taken_and_picked_up_fire_once_after_gives_with_filter_and_never_on_refusal() {
    let mut map = RoomMap::for_copies(1);
    place(
        &mut map,
        "item_spawn",
        KIT,
        &[("item", "medkit"), ("_tags", "kit"), ("on_taken", "named")],
    );
    place(&mut map, "item_spawn", SHELLS, &[("item", "shell_box")]);
    map.script("events.ts", LEVEL);
    let mut level = install(&listening_mod(), map.compile());
    let heard =
        |level: &super::level_host::Level| (carried(level, "tokens"), carried(level, "ofOne"));

    stand_on(&level, KIT);
    level.run(5);
    assert_eq!(standing(&level, "medkit"), 1, "refused at full health");
    assert_eq!((health(&level), heard(&level)), (100.0, (0, 0)));

    set_health(&level, 90.0);
    level.run(5);
    assert_eq!(standing(&level, "medkit"), 0);
    assert_eq!(
        health(&level),
        65.0,
        "100 after the give, then 10, 20 and 5 off it, once each"
    );
    assert_eq!(heard(&level), (1, 1));

    stand_on(&level, SHELLS);
    level.run(5);
    assert_eq!(carried(&level, "shells"), 8);
    assert_eq!(
        heard(&level),
        (2, 1),
        "`pickedUp(medkit)` hears medkits alone"
    );
    assert_eq!(health(&level), 65.0);
}
