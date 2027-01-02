//! When a point's item comes and goes on a guest's screen: its timer or the
//! mod's, a fire, what refills itself, and a script that counts a guest's shots
//! and kills.

use super::*;

const AT: Spot = [160, 0];
const EMPTY_HANDS: &str = "{ loadout: [], slots: 2 }";

#[test]
fn an_item_is_back_on_every_screen_after_its_wait_and_at_once_on_a_fire() {
    let mut map = room();
    add_point(&mut map, "shell_box", AT, &[("respawn_ms", "4000")]);
    let mut coop = Coop::with(mod_of(EMPTY_HANDS, ""), map, &[Some(1), Some(2)]);
    for fired in [true, false] {
        coop.stand(1, AT);
        coop.frames(ROUND_TRIP);
        coop.stand(1, ASIDE[1]);
        coop.frames(ROUND_TRIP);
        assert!(coop.who_sees("shell_box", AT).is_empty(), "taken");
        if fired {
            coop.fire("shell_box");
            coop.frames(ROUND_TRIP);
        } else {
            coop.frames(240);
        }
        assert_eq!(coop.who_sees("shell_box", AT), [0, 1, 2], "fired: {fired}");
    }
    assert_eq!(coop.carries(1, "shells").0, 16);
}

#[test]
fn an_item_placed_by_its_own_name_keeps_the_keys_of_a_point() {
    let mut map = room();
    let [x, y] = AT;
    let origin = format!("{x} {y} {ITEM_Z}");
    map.entity(
        &[
            ("classname", "shell_box"),
            ("origin", origin.as_str()),
            ("per_player", "1"),
            ("_tags", "shell_box"),
        ],
        "",
    );
    let mut coop = Coop::with(mod_of(EMPTY_HANDS, ""), map, &[Some(1), Some(2)]);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1, 2], "filled at once");
    coop.stand(1, AT);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 2]);

    // A fire gives it back to whoever had it.
    coop.stand(1, ASIDE[1]);
    coop.frames(ROUND_TRIP);
    coop.fire("shell_box");
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1, 2]);
}

#[test]
fn a_crate_that_refills_itself_never_leaves_a_guests_screen_for_good() {
    let mut map = room();
    add_point(&mut map, "shell_box", AT, &[("on_taken", "refill")]);
    map.script(
        "crate.ts",
        r#"
        import { defineReaction } from "postretro";
        import type { ItemTakenParams } from "postretro";
        const refill = defineReaction("refill", (on: ItemTakenParams) => on.itemSpawn.fire());
        export function setupLevel() {
          return { reactions: [refill] };
        }
        "#,
    );
    let mut coop = Coop::with(mod_of(EMPTY_HANDS, ""), map, &[Some(1)]);
    coop.stand(1, AT);
    coop.until("the guest carries all they may", |coop| {
        coop.carries(1, "shells").0 == 50
    });
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("shell_box", AT), [0, 1]);
    assert_eq!(coop.drawn(1, "shell_box").len(), 1);
    coop.assert_counts_agree("from the crate");
}

#[test]
fn a_guests_shots_refill_what_a_script_counts_them_for() {
    let mut map = room();
    add_point(&mut map, "medkit", AT, &[]);
    map.script(
        "arena.ts",
        r#"
        import { defineReaction, getMapEntities, players, shotFired } from "postretro";
        const restock = defineReaction("restock",
          getMapEntities("itemSpawn", { tag: "medkit" }).map((m) => m.fire()));
        export function setupLevel() {
          return { reactions: [restock], playerEvents: [players().on(shotFired(), [restock])] };
        }
        "#,
    );
    let source = mod_of("{ loadout: [shotgun, pistol], slots: 2 }", "");
    let mut coop = Coop::with(source, map, &[Some(1)]);
    coop.set_health(1, 50.0);
    coop.face(1, AT);
    coop.tap(1, KeyCode::KeyE);
    assert_eq!(coop.health(1), 75.0);
    assert!(coop.who_sees("medkit", AT).is_empty());
    coop.pull(1);
    assert_eq!(coop.who_sees("medkit", AT), [0, 1]);
}

#[test]
fn a_guests_kills_refill_what_a_script_counts_them_for() {
    const PREY: [Spot; 2] = [[288, -64], [288, 64]];
    let mut map = room();
    add_point(&mut map, "medkit", AT, &[]);
    for [x, y] in PREY {
        let origin = format!("{x} {y} 0");
        let keys = [
            ("classname", "dummy"),
            ("origin", origin.as_str()),
            ("_tags", "prey"),
        ];
        map.entity(&keys, "");
    }
    map.script(
        "arena.ts",
        r#"
        import {
          defineReaction, defineStore, entersLifeState, getMapEntities, npcs, read, updateState,
        } from "postretro";
        import { onStateCrossing } from "postretro/ui";
        const hunt = defineStore("hunt", {
          kills: { type: "number", default: 0, network: "shared" },
        });
        const countKill = defineReaction("hunt.countKill",
          updateState(hunt.kills, read(hunt.kills).plus(1)));
        const restock = defineReaction("hunt.restock", [
          updateState(hunt.kills, 0),
          getMapEntities("itemSpawn", { tag: "medkit" }).map((m) => m.fire()),
        ]);
        export function setupLevel() {
          return {
            reactions: [countKill, restock],
            npcEvents: [npcs().on(entersLifeState("dead"), [countKill])],
            crossings: [onStateCrossing(read(hunt.kills).ge(2), [restock])],
          };
        }
        "#,
    );
    let source = mod_ending(
        r#"
        import { defineImpactEvent } from "postretro";
        const hunt = defineStore("hunt", {
          kills: { type: "number", default: 0, network: "shared" },
        });
        const dummy = defineEntity({
          canonicalName: "dummy",
          components: {
            health: { max: 1, hitbox: { halfExtents: [0.4, 0.9, 0.4], offset: [0, 0.9, 0] } },
            behavior: {
              initial: "idle", moveSpeed: 3, transitions: {},
              activities: { idle: { animation: "idle", motion: "hold" } },
            },
          },
        });
        const dies = defineImpactEvent("dies", { tag: "prey" }, ({ target }) => [
          { when: target.healthAfter.le(0), do: [target.setLifeState("dead")] },
        ]);
        export default defineMod({
          ...base,
          entities: [...items, dummy, body({ loadout: [pistol], slots: 2 })],
          stores: [...base.stores, hunt],
          events: [dies],
          defaultNpcLifeStates: { initial: "alive", states: { alive: {}, dead: {} } },
        });
        "#,
    );
    let mut coop = Coop::with(source, map, &[Some(1)]);
    coop.set_health(1, 50.0);
    coop.face(1, AT);
    coop.tap(1, KeyCode::KeyE);
    assert!(coop.who_sees("medkit", AT).is_empty());

    for (prey, kills, sees) in [(PREY[0], 1.0, &[][..]), (PREY[1], 0.0, &[0, 1][..])] {
        coop.face(1, prey);
        coop.pull(1);
        for who in [HOST, 1] {
            assert_eq!(coop.number(who, "hunt.kills"), kills, "player {who}");
        }
        assert_eq!(coop.who_sees("medkit", AT), sees, "{kills} counted");
    }
}

#[test]
fn the_mods_timer_brings_back_what_a_guest_took_and_they_may_take_it_again() {
    let mut map = room();
    add_point(&mut map, "shell_box", AT, &[]);
    let source = mod_of(EMPTY_HANDS, "itemSpawns: { respawnMs: 3000 }");
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    for taken in [8, 16] {
        coop.stand(1, AT);
        coop.frames(ROUND_TRIP);
        coop.stand(1, ASIDE[1]);
        coop.frames(ROUND_TRIP);
        assert!(coop.who_sees("shell_box", AT).is_empty());
        assert_eq!(coop.carries(1, "shells").0, taken);
        coop.frames(180);
        assert_eq!(coop.who_sees("shell_box", AT), [0, 1, 2]);
    }
    coop.assert_counts_agree("after two takes");
}
