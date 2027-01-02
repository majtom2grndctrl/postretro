//! The mod and the rooms the co-op item tests play in.

use crate::startup::map_groups_test_map::{RoomMap, box_brush};

/// What every test's mod is made of. `itemSpawns`, `droppedWieldables` and the
/// like are each test's own.
const MOD_TS: &str = r#"
import {
  activation, defineEntity, defineMod, defineReaction, defineResource, defineStore,
  defineTransaction, getGameState, players, read, refused, shotFired,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { Button, Text, Tree, VStack, defineUiTree } from "postretro/ui";

const { player } = getGameState();
const skills = defineStore("skills", {
  belt: { type: "number", default: 0, range: [0, 4], perOwner: true, network: "ownerPrivate" },
  vigor: { type: "number", default: 0, range: [-10, 10], perOwner: true, network: "ownerPrivate" },
  straps: { type: "number", default: 0, range: [0, 4], perOwner: true, network: "ownerPrivate" },
});
const keys = defineStore("keys", {
  red: { type: "number", default: 0, range: [0, 1], perOwner: true, network: "ownerPrivate" },
});
const pool = defineStore("pool", {
  scrap: { type: "number", default: 100, range: [0, 100], network: "shared" },
});

const cash = defineResource({ max: 999 });
const shells = defineResource({ max: read(skills.belt).times(10).plus(50) });
const slugs = defineResource({ max: 20 });
const cells = defineResource({ max: 4, refill: { perSecond: 4, delayMs: 200 } });
const buzzed = defineResource({ max: 999 });

const shot = { trigger: "press", recoveryMs: 50, steps: [activation.shot()] } as const;
const pistol = defineEntity({
  canonicalName: "pistol",
  components: {
    weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
    touchable: { mode: "press", radius: 2 },
  },
});
const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: {
      damage: 1, range: 64, resolution: "hitscan", primary: shot,
      ammo: { resource: shells, magazine: 4, reserve: 20 },
    },
    touchable: { mode: "press", radius: 2, label: "Shotgun" },
  },
});
const plasma = defineEntity({
  canonicalName: "plasma",
  components: {
    weapon: {
      damage: 1, range: 64, resolution: "hitscan", primary: shot,
      ammo: { resource: slugs, costPerShot: 2 },
    },
    touchable: { mode: "press", radius: 2 },
  },
});
const pocketGun = defineEntity({
  canonicalName: "pocket_gun",
  components: {
    weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
    touchable: { mode: "auto", radius: 0.5 },
  },
});

const auto = { mode: "auto", radius: 0.5 } as const;
const item = (canonicalName: string, touchable: object) =>
  defineEntity({ canonicalName, components: { touchable: touchable as never } });
const medkit = item("medkit", { mode: "press", radius: 2, gives: [player.health.amount(25)] });
const shellBox = item("shell_box", { ...auto, gives: [shells.amount(8)], sound: "pickup" });
const belt = item("belt", { ...auto, gives: [skills.belt.amount(1)] });
const strap = item("strap", { ...auto, gives: [skills.straps.amount(1)] });
const tonic = item("tonic", { ...auto, gives: [skills.vigor.amount(1)] });
const redKey = item("red_key", { ...auto, gives: [keys.red.amount(1)] });
const teamSupply = item("team_supply", {
  ...auto, credits: "everyone", gives: [cash.amount(10), shells.amount(8), player.health.amount(25)],
});
const items = [
  pistol, shotgun, plasma, pocketGun, medkit, shellBox, belt, strap, tonic, redKey, teamSupply,
];

const body = (inventory: object, lifeStates?: object) => defineEntity({
  canonicalName: "player",
  components: {
    health: { max: read(skills.vigor).times(10).plus(100) },
    inventory: inventory as never,
    ...(lifeStates ? { lifeStates: lifeStates as never } : {}),
    movement: {
      capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
      ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3 },
      air: { forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0 },
      fall: { terminalVelocity: 40 },
    },
  },
});
const vend = defineTransaction({ cost: [cash.amount(50)], gives: [shells.amount(8)] });
const teamOrder = defineTransaction({
  cost: [pool.scrap.amount(40)], gives: [shells.amount(8)], credits: "everyone",
});
const teamHeal = defineTransaction({
  cost: [pool.scrap.amount(40)], gives: [player.health.amount(50)], credits: "everyone",
});
const vigorPrice = read(skills.vigor).plus(1).times(100);
const raiseVigor = defineTransaction({
  cost: [cash.amount(vigorPrice)], gives: [skills.vigor.amount(1)],
});
const gym = defineUiTree({
  name: "gym",
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture" },
    VStack({ gap: 4, padding: 4, align: "start", focus: { policy: "linear" } }, [
      Button({ id: "raiseVigor", label: "raiseVigor", onPress: raiseVigor }),
      Text({ id: "price", content: "", bind: vigorPrice }),
    ]),
  ),
});
const buzz = defineReaction((on: PlayerEventParams) => on.player.grantResource(buzzed, 1));
const base = {
  id: "coop-items", name: "Co-op Items", version: "0.1.0",
  resources: [cash, shells, slugs, cells, buzzed],
  stores: [skills, keys, pool],
  transactions: [vend, teamOrder, teamHeal, raiseVigor],
  uiTrees: [gym],
  reactions: [buzz],
  playerEvents: [players().on(refused(), [buzz])],
};
"#;

/// Life states for a [`MOD_TS`] player who can be revived where they fall, and
/// takes nothing while down.
pub(super) const STATES_TS: &str = r#"{
  initial: "alive",
  states: {
    alive: {},
    down: { use: false, touch: false, assistable: { radius: 2, holdMs: 10000 } },
  },
}"#;

/// The mod, bundled, with `rest` after its parts: what it exports.
pub(super) fn mod_ending(rest: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("start-script.ts");
    std::fs::write(&entry, format!("{MOD_TS}\n{rest}")).unwrap();
    postretro_script_compiler::bundle_entry(&entry).expect("the mod bundles")
}

/// The mod whose players have `inventory`, with `keys` beside its manifest's own.
pub(super) fn mod_of(inventory: &str, keys: &str) -> String {
    mod_ending(&format!(
        "export default defineMod({{ ...base, entities: [...items, body({inventory})], {keys} }});"
    ))
}

/// A place on the room's floor, in map units.
pub(super) type Spot = [i32; 2];
/// Where the host and each friend stand while nothing is asked of them.
pub(super) const ASIDE: [Spot; 4] = [[-32, -160], [-32, 160], [32, 160], [96, 160]];

/// A room with a start for each player, for a test to put items in.
pub(super) fn room() -> RoomMap {
    let mut map = RoomMap::for_copies(4);
    for [x, y] in &ASIDE[1..] {
        let origin = format!("{x} {y} 32");
        map.entity(
            &[("classname", "player_spawn"), ("origin", origin.as_str())],
            "",
        );
    }
    map
}

/// How high over the floor the map puts an item, in map units.
pub(super) const ITEM_Z: i32 = 32;

/// An item point at `spot`, tagged with its item's name.
pub(super) fn add_point(map: &mut RoomMap, item: &str, [x, y]: Spot, keys: &[(&str, &str)]) {
    let origin = format!("{x} {y} {ITEM_Z}");
    let own = [
        ("classname", "item_spawn"),
        ("origin", origin.as_str()),
        ("item", item),
        ("_tags", item),
    ];
    map.entity(&[&own[..], keys].concat(), "");
}

/// A plate at `spot`, worked by `activation`, that sells `transaction` to
/// whoever works it.
pub(super) fn add_machine(map: &mut RoomMap, transaction: &str, activation: &str, [x, y]: Spot) {
    map.entity(
        &[
            ("classname", "trigger_volume"),
            ("activation", activation),
            ("fire_mode", "multiple"),
            ("rearm_ms", "0"),
            ("_tags", transaction),
        ],
        &box_brush([x - 24, y - 24, 0], [x + 24, y + 24, 48]),
    );
    map.script("machine.ts", MACHINE_TS);
}

/// Each plate asks for the transaction it is tagged with.
const MACHINE_TS: &str = r#"
import { defineReaction, getMapEntities } from "postretro";
import type { TriggerEventParams } from "postretro";
const names = ["vend", "teamOrder", "teamHeal"];
const asks = names.map((name) =>
  defineReaction(`ask.${name}`, (on: TriggerEventParams) =>
    on.activators.transact({ kind: "transaction", name })));
export function setupLevel() {
  return {
    reactions: asks,
    triggerEvents: names.flatMap((tag, index) =>
      getMapEntities("trigger", { tag }).map((t) => t.on("enter", [asks[index]]))),
  };
}
"#;
