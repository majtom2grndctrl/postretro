//! When a point's item is back: after `respawn_ms`, on a fire during that wait,
//! and at once where the take itself refills it.
//! See: context/lib/items.md §3

use super::item_level_fixture_tests::{
    AWAY, PUT_DOWN, carried, carries, fire, frames_until_back, health, holds, install, mod_of,
    place, point, set_health, stand_on, standing,
};
use super::level_host::Level;
use super::map_groups_test_map::RoomMap;

/// One second of fixed ticks.
const SECOND: usize = 60;

#[test]
fn timer_tick_boundary_standing_take_dropped_never_respawns_shared_ownership_and_p3_defaults() {
    let (timed, blank, off) = ([-32, 0], [32, 0], [96, 0]);
    let (returning, once) = ([-32, 128], [64, 128]);
    let mut map = RoomMap::for_copies(1);
    for (at, item, tag, respawn) in [
        (timed, "medkit", "timed", "1000"),
        (blank, "medkit", "blank", ""),
        (off, "medkit", "off", "0"),
        (returning, "shotgun", "returning", "1000"),
        (once, "shotgun", "once", "0"),
    ] {
        let keys = [("item", item), ("_tags", tag), ("respawn_ms", respawn)];
        place(&mut map, "item_spawn", at, &keys);
    }
    let source = mod_of("itemSpawns: { respawnMs: 500 }");
    let mut level = install(&source, map.compile());
    let medkits = ["timed", "blank", "off"].map(|tag| point(&level, tag));

    for ((at, point), back) in
        [timed, blank, off]
            .into_iter()
            .zip(medkits)
            .zip([Some(SECOND), Some(SECOND / 2), None])
    {
        set_health(&level, 50.0);
        stand_on(&level, at);
        level.frame();
        assert!(!holds(&level, point), "taken");
        stand_on(&level, AWAY);
        assert_eq!(frames_until_back(&mut level, point, 2 * SECOND), back);
    }
    fire(&level, medkits[2]);
    assert!(
        holds(&level, medkits[2]),
        "a fire returns what no timer does"
    );

    // Standing on the point, the next is taken on the tick it is there.
    set_health(&level, 10.0);
    stand_on(&level, timed);
    level.frame();
    level.run(SECOND - 1);
    assert_eq!(health(&level), 35.0);
    level.frame();
    assert_eq!(health(&level), 60.0);
    // Where it is of no use, it stays.
    set_health(&level, 100.0);
    level.run(SECOND);
    assert!(holds(&level, medkits[0]));

    // Two points hand out the same weapon: who took either owns both.
    stand_on(&level, returning);
    level.frame();
    assert_eq!(carries(&level, "shotgun"), 1);
    stand_on(&level, once);
    level.run(2);
    assert_eq!(carries(&level, "shotgun"), 1);
    assert!(holds(&level, point(&level, "once")));

    // Put down away from its point it stays one weapon; the point refills once.
    stand_on(&level, AWAY);
    level.drop_pressed = true;
    level.frame();
    assert_eq!(carries(&level, "shotgun"), 0);
    level.run(3 * SECOND);
    assert_eq!(standing(&level, "shotgun"), 3);
    stand_on(&level, PUT_DOWN);
    level.frame();
    assert_eq!(carries(&level, "shotgun"), 1);
    level.run(3 * SECOND);
    assert_eq!(standing(&level, "shotgun"), 2);
}

#[test]
fn p4_fire_during_wait_refills_immediately_and_next_take_starts_fresh_wait() {
    let at = [32, 0];
    let mut map = RoomMap::for_copies(1);
    let keys = [
        ("item", "shell_box"),
        ("_tags", "box"),
        ("respawn_ms", "1000"),
    ];
    place(&mut map, "item_spawn", at, &keys);
    let mut level = install(&mod_of(""), map.compile());
    let point = point(&level, "box");
    let take = |level: &mut Level| {
        stand_on(level, at);
        level.frame();
        assert!(!holds(level, point));
        stand_on(level, AWAY);
    };

    take(&mut level);
    level.run(SECOND / 2);
    assert!(!holds(&level, point));
    fire(&level, point);
    assert!(holds(&level, point), "at once, mid-wait");

    take(&mut level);
    assert_eq!(carried(&level, "shells"), 16);
    assert_eq!(
        frames_until_back(&mut level, point, 2 * SECOND),
        Some(SECOND),
        "the second take waits in full"
    );
    level.run(2 * SECOND);
    assert_eq!(standing(&level, "shell_box"), 1);
}

#[test]
fn p30_self_refilling_on_taken_crate_yields_at_most_one_per_tick() {
    let at = [32, 0];
    let ts = r#"
        import { defineReaction } from "postretro";
        import type { ItemTakenParams } from "postretro";
        const refill = defineReaction("refill", (on: ItemTakenParams) => on.itemSpawn.fire());
        export function setupLevel() {
          return { reactions: [refill] };
        }
    "#;
    // The same, heard through the member rather than the map's key.
    let luau = r#"
        local Postretro = require("postretro")
        function setupLevel(_)
          local refill = Postretro.defineReaction(function(on) return on.itemSpawn:fire() end)
          local heard = {}
          for _, crate in ipairs(Postretro.getMapEntities("itemSpawn", { tag = "crate" })) do
            table.insert(heard, crate:on("taken", { refill }))
          end
          return { reactions = { refill }, itemEvents = heard }
        end
    "#;
    for (file, script, on_taken) in [("crate.ts", ts, "refill"), ("crate.luau", luau, "")] {
        let mut map = RoomMap::for_copies(1);
        let keys = [
            ("item", "shell_box"),
            ("_tags", "crate"),
            ("on_taken", on_taken),
        ];
        place(&mut map, "item_spawn", at, &keys);
        map.script(file, script);
        let mut level = install(&mod_of(""), map.compile());
        let point = point(&level, "crate");

        stand_on(&level, at);
        for taken in 1..=10 {
            level.frame();
            assert_eq!(carried(&level, "shells"), 8 * taken, "{file}: one a tick");
            assert!(holds(&level, point), "{file}: and it holds the next");
            assert_eq!(standing(&level, "shell_box"), 1, "{file}");
        }
    }
}
