//! The ways back a level script writes for its medkits: after so many kills,
//! after so many shots, or on the mod's timer. And what counts as one shot.
//! See: context/lib/items.md §3 · context/lib/scripting.md §12 (Player events)

use postretro_sim::weapon::FireButtonState;

use super::item_level_fixture_tests::{
    AWAY, carried, component, frames_until_back, health, holds, install, mod_of, mod_with, place,
    set_health, stand_on, standing,
};
use super::level_host::Level;
use super::map_groups_test_map::{RoomMap, box_brush};

const KITS: [[i32; 2]; 2] = [[-32, 0], [64, 0]];
const PLATES: [(&str, [i32; 2]); 2] = [("hunt", [-32, 144]), ("twice", [64, 144])];

/// A mod whose store counts kills and shots, whose player carries one of each
/// kind of weapon, and whose dummies die.
fn hunt_mod() -> String {
    mod_with(
        r#"
        const hunt = defineStore("hunt", {
          kills: { type: "number", default: 0, network: "shared" },
          shots: { type: "number", default: 0, network: "shared" },
        });
        const dummy = defineEntity({
          canonicalName: "dummy",
          components: {
            health: { max: 10 },
            behavior: standsStill,
          },
        });
        const dies = defineImpactEvent("dies", { tag: "prey" }, ({ target }) => [
          { when: target.healthAfter.le(0), do: [target.setLifeState("dead")] },
        ]);
        const oneShot = defineReaction((on: PlayerEventParams) => on.player.grantResource(tokens, 1));
        const oneShotgunShot = defineReaction((on: PlayerEventParams) => on.player.grantResource(ofOne, 1));
        export default defineMod({
          ...base,
          entities: [...items, dummy, body([shotgun, burstRifle, knife, emptyGun])],
          stores: [hunt],
          events: [dies],
          defaultNpcLifeStates: { initial: "alive", states: { alive: {}, dead: {} } },
          reactions: [oneShot, oneShotgunShot],
          playerEvents: [
            players().on(shotFired(), [oneShot]),
            players().on(shotFired(shotgun), [oneShotgunShot]),
          ],
        });
        "#,
    )
}

const RULES: &str = r#"
import {
  defineReaction, defineStore, entersLifeState, getMapEntities, npcs, players, read, shotFired, updateState,
} from "postretro";
import type { TriggerEventParams } from "postretro";
import { onStateCrossing } from "postretro/ui";

const hunt = defineStore("hunt", {
  kills: { type: "number", default: 0, network: "shared" },
  shots: { type: "number", default: 0, network: "shared" },
});
const medkits = getMapEntities("itemSpawn", { tag: "arena_health" });
const countKill = defineReaction("hunt.countKill", updateState(hunt.kills, read(hunt.kills).plus(1)));
const countShot = defineReaction("hunt.countShot", updateState(hunt.shots, read(hunt.shots).plus(1)));
const restock = defineReaction("hunt.restock", [
  updateState(hunt.kills, 0), updateState(hunt.shots, 0), medkits.map((m) => m.fire()),
]);
const kill = defineReaction("hunt.kill", npcs({ tag: "prey" }).damage(99));
const twice = defineReaction("twice", medkits.flatMap((m) => [...m.fire(), ...m.fire()]));
const plate = (tag: string, reaction: typeof kill) =>
  getMapEntities("trigger", { tag }).map((t) => t.on("enter", [reaction]));

export function setupLevel() {
  return {
    reactions: [countKill, countShot, restock, kill, twice],
    triggerEvents: [...plate("hunt", kill), ...plate("twice", twice)],
    npcEvents: [npcs().on(entersLifeState("dead"), [countKill])],
    playerEvents: [players().on(shotFired(), [countShot])],
    crossings: [
      onStateCrossing(read(hunt.kills).ge(2), [restock]),
      onStateCrossing(read(hunt.shots).ge(3), [restock]),
    ],
  };
}
"#;

/// Two medkits whose points carry `keys`, two dummies, and a plate that kills
/// those and one that fires each medkit twice.
fn arena(source: &str, keys: &[(&str, &str)]) -> Level {
    let mut map = RoomMap::for_copies(1);
    for at in KITS {
        let own = [("item", "medkit"), ("_tags", "arena_health")];
        place(&mut map, "item_spawn", at, &[&own[..], keys].concat());
    }
    for at in [[0, -96], [64, -96]] {
        place(&mut map, "dummy", at, &[("_tags", "prey")]);
    }
    for (tag, [x, y]) in PLATES {
        map.entity(
            &[
                ("classname", "trigger_volume"),
                ("activation", "touch"),
                ("fire_mode", "multiple"),
                ("rearm_ms", "0"),
                ("_tags", tag),
            ],
            &box_brush([x - 16, y - 16, 0], [x + 16, y + 16, 48]),
        );
    }
    map.script("arena.ts", RULES);
    install(source, map.compile())
}

/// The points at `KITS`, in that order.
fn kits(level: &Level) -> [postretro_entities::EntityId; 2] {
    use postretro_entities::{ComponentKind, Transform};
    let registry = level.ctx.registry.borrow();
    let mut found: Vec<_> = registry
        .query_by_component_and_tag(ComponentKind::ItemSpawn, Some("arena_health"))
        .map(|(id, _)| {
            (
                registry.get_component::<Transform>(id).unwrap().position.z,
                id,
            )
        })
        .collect();
    // Map +x is -z.
    found.sort_by(|(left, _), (right, _)| right.total_cmp(left));
    [found[0].1, found[1].1]
}

/// Take the first medkit and leave the second.
fn take_first(level: &mut Level) {
    set_health(level, 50.0);
    stand_on(level, KITS[0]);
    level.frame();
    stand_on(level, AWAY);
    level.frame();
    let [first, second] = kits(level);
    assert!(!holds(level, first) && holds(level, second));
}

/// Press fire with the weapon in `slot` and let it run out.
fn shoot(level: &mut Level, slot: usize) {
    level.select_slot = Some(slot);
    level.run(60);
    level.fire_button = FireButtonState {
        pressed: true,
        active: true,
    };
    level.frame();
    level.fire_button = FireButtonState::default();
    level.run(20);
}

#[test]
fn kill_shot_fired_and_timer_refill_pellet_burst_melee_dry_fire_counts_and_per_player_fire_reset() {
    // Kills.
    let mut level = arena(&hunt_mod(), &[]);
    take_first(&mut level);
    let [first, second] = kits(&level);
    let standing_one = component(&level, second).active_item;
    stand_on(&level, PLATES[0].1);
    level.run(3);
    assert!(holds(&level, first), "two kills refill what was taken");
    assert_eq!(
        component(&level, second).active_item,
        standing_one,
        "and do nothing to the one still there"
    );
    assert_eq!(standing(&level, "medkit"), 2);

    // Shots: a blast of eight pellets is one, a burst of three is three, a
    // swing at nothing one, and a dry fire none.
    let mut level = arena(&hunt_mod(), &[]);
    let counts = |level: &Level| (carried(level, "tokens"), carried(level, "ofOne"));
    for (slot, shots) in [(0, (1, 1)), (1, (4, 1)), (2, (5, 1)), (3, (5, 1))] {
        shoot(&mut level, slot);
        assert_eq!(counts(&level), shots, "slot {slot}");
    }
    let mut level = arena(&hunt_mod(), &[]);
    take_first(&mut level);
    let [first, second] = kits(&level);
    let standing_one = component(&level, second).active_item;
    shoot(&mut level, 0);
    shoot(&mut level, 3);
    shoot(&mut level, 0);
    assert!(!holds(&level, first), "two shots and a dry fire");
    shoot(&mut level, 0);
    assert!(holds(&level, first), "three");
    assert_eq!(component(&level, second).active_item, standing_one);

    // The mod's timer.
    let mut level = arena(
        &mod_of(
            "itemSpawns: { respawnMs: 500 }, stores: [defineStore(\"hunt\", { kills: { type: \"number\", default: 0, network: \"shared\" }, shots: { type: \"number\", default: 0, network: \"shared\" } })]",
        ),
        &[],
    );
    take_first(&mut level);
    let [first, second] = kits(&level);
    let standing_one = component(&level, second).active_item;
    assert_eq!(frames_until_back(&mut level, first, 60), Some(29));
    assert_eq!(component(&level, second).active_item, standing_one);

    // Two fires on one tick.
    let mut level = arena(&hunt_mod(), &[]);
    take_first(&mut level);
    stand_on(&level, PLATES[1].1);
    level.run(3);
    assert_eq!(standing(&level, "medkit"), 2);

    // A point that every player may take from once.
    let mut level = arena(&hunt_mod(), &[("per_player", "1")]);
    let take = |level: &mut Level| {
        set_health(level, 50.0);
        stand_on(level, KITS[0]);
        level.run(3);
        health(level)
    };
    assert_eq!(take(&mut level), 75.0);
    assert_eq!(standing(&level, "medkit"), 2, "it stays for the others");
    assert_eq!(take(&mut level), 50.0, "once each");
    stand_on(&level, PLATES[1].1);
    level.run(3);
    assert_eq!(take(&mut level), 75.0, "a fire returns it");
    assert_eq!(standing(&level, "medkit"), 2);
}
