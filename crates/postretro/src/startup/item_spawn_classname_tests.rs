//! An item placed by its own classname is an item point that names it.
//! See: context/lib/items.md §3

use postretro_level_loader::LevelWorld;

use super::item_level_fixture_tests::{
    AWAY, carried, component, fire, frames_until_back, health, holds, install, mod_of, place,
    point, set_health, stand_on, standing,
};
use super::level_host::Level;
use super::map_groups_test_map::RoomMap;

const AT: [i32; 2] = [32, 0];

/// A medkit with `keys` at `AT`, placed by its classname or by an `item_spawn`.
fn world(by_classname: bool, keys: &[(&str, &str)]) -> LevelWorld {
    let mut map = RoomMap::for_copies(1);
    let named = [("item", "medkit")];
    let item: &[_] = if by_classname { &[] } else { &named };
    let keys = [item, &[("_tags", "kit")], keys].concat();
    let classname = if by_classname { "medkit" } else { "item_spawn" };
    place(&mut map, classname, AT, &keys);
    map.compile()
}

/// What a hurt player standing on the medkit sees: their health after one
/// frame and after two more, whether the medkit is there still, and how soon
/// it is back.
fn walk_over(level: &mut Level) -> (f32, f32, bool, Option<usize>, u32) {
    let point = point(level, "kit");
    set_health(level, 10.0);
    stand_on(level, AT);
    level.frame();
    let first = health(level);
    level.run(2);
    let stays = holds(level, point);
    stand_on(level, AWAY);
    let back = frames_until_back(level, point, 70);
    (first, health(level), stays, back, carried(level, "tokens"))
}

#[test]
fn classname_placement_starts_filled_and_honors_point_keys_and_mod_defaults() {
    let plain = mod_of("");
    let noting = mod_with_note();
    for (source, keys, seen) in [
        (&plain, &[][..], (35.0, 35.0, false, None, 0)),
        // `start_empty` is an `item_spawn`'s alone, and 58 frames after the
        // two that follow the take make one second.
        (
            &plain,
            &[("respawn_ms", "1000")],
            (35.0, 35.0, false, Some(58), 0),
        ),
        (
            &plain,
            &[("per_player", "1")],
            (35.0, 35.0, true, Some(1), 0),
        ),
        (
            &noting,
            &[("on_taken", "note")],
            (35.0, 35.0, false, None, 1),
        ),
    ] {
        let seen_by = [true, false].map(|by_classname| {
            let mut level = install(source, world(by_classname, keys));
            assert_eq!(standing(&level, "medkit"), 1, "there at level start");
            walk_over(&mut level)
        });
        assert_eq!(seen_by, [seen, seen], "{keys:?}, by classname and not");
    }

    // What the save will read: both placements say the same.
    let keys = [
        ("respawn_ms", "250"),
        ("per_player", "1"),
        ("keep_taken", "1"),
        ("on_taken", "note"),
    ];
    let [own, named] = [true, false].map(|by_classname| {
        let level = install(&noting, world(by_classname, &keys));
        let mut component = component(&level, point(&level, "kit"));
        assert!(component.active_item.take().is_some());
        component
    });
    assert_eq!(own, named);
    assert_eq!(own.keys.keep_taken, Some(true));

    let per_player = mod_of("itemSpawns: { perPlayer: true }");
    for (keys, stays) in [
        (&[][..], true),
        (&[("per_player", "")], true),
        (&[("per_player", "0")], false),
    ] {
        for by_classname in [true, false] {
            let mut level = install(&per_player, world(by_classname, keys));
            let (first, after, stood, ..) = walk_over(&mut level);
            assert_eq!((first, after), (35.0, 35.0), "one take for one player");
            assert_eq!(stood, stays, "{keys:?} by classname: {by_classname}");
        }
    }
}

fn mod_with_note() -> String {
    super::item_level_fixture_tests::mod_with(
        r#"
        import type { ItemTakenParams } from "postretro";
        const note = defineReaction("note", (on: ItemTakenParams) =>
          on.activators.grantResource(tokens, 1));
        export default defineMod({ ...base, entities: [...items, body([])], reactions: [note] });
        "#,
    )
}

#[test]
fn start_empty_is_not_a_classname_placements_key() {
    let level = install(&mod_of(""), world(true, &[("start_empty", "1")]));
    assert_eq!(standing(&level, "medkit"), 1);
    fire(&level, point(&level, "kit"));
    assert_eq!(standing(&level, "medkit"), 1);
}
