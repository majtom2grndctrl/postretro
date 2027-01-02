// What is for sale, a vault that costs money, the one thing a player may ask
// for that is no purchase, and what a hunt counts. Luau twin: shop.luau.

import {
  becomes, defineImpactEvent, definePlayerRequest, defineReaction, defineStore, defineTransaction, fire, getGameState,
  players, read, refused, requested,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { closeDialog, openMenu, playSound } from "postretro/ui";
import { armor } from "../defenses";
import { cash, shells, shotgun, skills } from "./items";

// Only for a player still at the counter, whose trigger is tagged "shop".
const { occupancy, player } = getGameState();
const atShop = read(occupancy.tag("shop").inside);

export const shellsPrice = 50;
export const vigorPrice = read(skills.vigor).plus(1).times(100); // dearer each level
// Refused at full shells.
export const buyShells = defineTransaction({
  cost: [cash.amount(shellsPrice)],
  gives: [shells.amount(8)],
  when: atShop,
});
export const sellShells = defineTransaction({ cost: [shells.amount(8)], gives: [cash.amount(25)], when: atShop });
export const buyShotgun = defineTransaction({ cost: [cash.amount(400)], gives: [shotgun], when: atShop });
// Sold while either part would help.
export const buyFieldKit = defineTransaction({
  cost: [cash.amount(120)],
  gives: [player.health.amount(100), armor.amount(50)],
  when: atShop,
});
// Paid in XP, refused at the top of vigor's range.
export const raiseVigor = defineTransaction({ cost: [skills.xp.amount(vigorPrice)], gives: [skills.vigor.amount(1)] });
// One buzzer for every refused purchase in the game.
export const buzz = defineReaction("shop.buzz", (_on: PlayerEventParams) => playSound("weapons/dry_fire"));
export const shopEvents = [players().on(refused(), [buzz])];

// A vending machine, and a door that costs money.
export const vault = defineStore("pickups.vault", {
  open: { type: "number", default: 0, range: [0, 1], network: "shared", persist: "run" },
});
export const vendShells = defineTransaction({ cost: [cash.amount(50)], gives: [shells.amount(8)] });
export const openVault = defineTransaction({ cost: [cash.amount(500)], gives: [vault.open.amount(1)] });

// Not a purchase, so a request. Dying opens the death screen, whose button asks
// for it and closes the screen: a respawn leaves open menus alone.
export const respawnMe = definePlayerRequest();
export const askRespawn = defineReaction("player.askRespawn", [fire(respawnMe), closeDialog()]);
export const died = defineReaction("player.died", (on: PlayerEventParams) => openMenu("death", { audience: on.player }));
export const respawn = defineReaction("player.respawn", (on: PlayerEventParams) => on.player.respawn());
const isDead = read(player.health).le(0);
export const respawnEvents = [
  players().on(becomes(isDead), [died]),
  players().on(requested(respawnMe, { when: isDead }), [respawn]),
];

// What brings the arena's medkits back: enough kills, or enough shots.
export const hunt = defineStore("pickups.hunt", {
  kills: { type: "number", default: 0, network: "shared" },
  shots: { type: "number", default: 0, network: "shared" },
});
export const npcLifeStates = {
  initial: "alive",
  states: { alive: {}, dead: { body: "corpse" } },
} as const;
export const huntDeath = defineImpactEvent("hunt-death", { tag: "enemy" }, (impact) => [
  { when: impact.target.healthAfter.le(0), do: [impact.target.setLifeState("dead")] },
]);
