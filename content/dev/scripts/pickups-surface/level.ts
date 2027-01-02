// The level script: a guarded key, a crate that never runs out, the shop's
// counter, a vending machine, a door that costs money, and medkits that come
// back as the hunt goes on. Luau twin: level.luau.

import {
  becomes, defineReaction, entersLifeState, getMapEntities, npcs, players, read, shotFired, updateState,
} from "postretro";
import type { ItemTakenParams, TriggerEventParams } from "postretro";
import { onStateCrossing, openMenu } from "postretro/ui";
import { hunt, openVault, vault, vendShells } from "./shop";

const ambush = defineReaction("vault.ambush", (on: ItemTakenParams) => on.activators.damage(5));
// A crate that never runs out: on_taken "refill".
const refill = defineReaction("refill", (on: ItemTakenParams) => on.itemSpawn.fire());

// The menu opens for whoever used the counter.
const openShop = defineReaction("shop.open", (on: TriggerEventParams) => openMenu("shop", { audience: on.activators }));
const vend = defineReaction("shop.vend", (on: TriggerEventParams) => on.activators.transact(vendShells));
const payForVault = defineReaction("vault.pay", (on: TriggerEventParams) => on.activators.transact(openVault));
// The plate goes quiet once the door is paid for, or every step on it would buzz.
const raiseDoor = defineReaction("vault.raiseDoor", [
  getMapEntities("mover", { tag: "vault_door" }).map((m) => m.start()),
  getMapEntities("trigger", { tag: "vault_plate" }).map((t) => t.disarm()),
]);
const onEnter = (tag: string, reaction: typeof vend) =>
  getMapEntities("trigger", { tag }).map((t) => t.on("enter", [reaction]));

// Three ways back for the arena's medkits: kills, shots, or any the map gives a `respawn_ms`.
const medkits = getMapEntities("itemSpawn", { tag: "arena_health" });
const countKill = defineReaction("hunt.countKill", updateState(hunt.kills, read(hunt.kills).plus(1)));
const countShot = defineReaction("hunt.countShot", updateState(hunt.shots, read(hunt.shots).plus(1)));
const restock = defineReaction("hunt.restock", [
  updateState(hunt.kills, 0), updateState(hunt.shots, 0), medkits.map((m) => m.fire()),
]);

export function setupLevel() {
  return {
    reactions: [ambush, refill, openShop, vend, payForVault, raiseDoor, countKill, countShot, restock],
    // The map's item_spawn carries _tags "vault_key".
    itemEvents: getMapEntities("itemSpawn", { tag: "vault_key" }).map((s) => s.on("taken", [ambush])),
    triggerEvents: [...onEnter("shop", openShop), ...onEnter("vending", vend), ...onEnter("vault_plate", payForVault)],
    npcEvents: [npcs().on(entersLifeState("dead"), [countKill])],
    playerEvents: [
      // Not `transacted`: this also opens the door when a level loads with it already paid for.
      players().on(becomes(read(vault.open).ge(1)), [raiseDoor]),
      players().on(shotFired(), [countShot]),
    ],
    crossings: [
      onStateCrossing(read(hunt.kills).ge(20), [restock]),
      onStateCrossing(read(hunt.shots).ge(200), [restock]),
    ],
  };
}
