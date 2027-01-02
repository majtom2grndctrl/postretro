// DEV FIXTURE: items, ammo and money, the worked scripting-surface example as
// a mod of its own. `items` declares what can be carried and taken, `shop`
// what is for sale, `hud` what the player sees, `mod` lists them all, and
// `level` is its level script; `identity.json` is the mod's ledger. Each script
// has a Luau twin that lowers to the same descriptors;
// `startup::scripting_surface_parity_tests` runs both. No map or mod loads
// these files.
// See: docs/scripting-reference.md (Items)

import {
  activation, defineEntity, defineReaction, defineResource, defineStore, getGameState, glow, pickedUp, players, read,
} from "postretro";
import type { PlayerEventParams } from "postretro";
import { flashScreen } from "postretro/ui";
import { armor } from "../defenses";

const { player } = getGameState();

// What each character keeps: XP to spend, and the two upgrades it buys.
export const skills = defineStore("pickups.skills", {
  xp: { type: "number", default: 0, range: [0, 9999], perOwner: true, persist: true, network: "ownerPrivate" },
  belt: { type: "number", default: 0, range: [0, 5], perOwner: true, persist: true, network: "ownerPrivate" },
  vigor: { type: "number", default: 0, range: [0, 10], perOwner: true, persist: true, network: "ownerPrivate" },
});

// 50, plus 10 for each level of the belt upgrade.
export const shells = defineResource({ max: read(skills.belt).times(10).plus(50) });
export const bullets = defineResource(); // carries up to 250
export const cash = defineResource({ max: 999999 });
// Refills itself, and pickups can still top it up.
export const plasma = defineResource({ max: 100, refill: { perSecond: 25, delayMs: 600 } });

// Walk over it. Stays on the floor at full health.
export const medkit = defineEntity({
  canonicalName: "medkit",
  components: {
    mesh: { model: "models/scripted-run/red-weapon.gltf" },
    touchable: { gives: [player.health.amount(25)], sound: "sfx/test_tone" },
  },
});

// One player walks over it and everyone is paid.
export const cashStack = defineEntity({
  canonicalName: "cash_stack",
  components: {
    mesh: { model: "models/cyberpunk_weapons/c4/model.gltf" },
    touchable: { gives: [cash.amount(10)], credits: "everyone" },
  },
});

// Press use. Only offered below half health.
export const fieldKit = defineEntity({
  canonicalName: "field_kit",
  components: {
    mesh: { model: "models/scripted-run/slab.gltf" },
    touchable: {
      mode: "press",
      label: "Field kit",
      radius: 1.2,
      gives: [player.health.amount(100), armor.amount(50)],
      takeWhen: read(player.health).lt(50),
    },
  },
});

const shot = { trigger: "press", recoveryMs: 100, steps: [activation.shot()] } as const;

// A weapon gives itself. A second one is shells.
export const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: {
      damage: 3,
      pelletCount: 8,
      spreadDegrees: 5,
      range: 64,
      resolution: "hitscan",
      primary: shot,
      ammo: { resource: shells, magazine: 8, reserve: 16 },
    },
    mesh: { model: "models/cyberpunk_weapons/shotgun/model.gltf" },
    touchable: { mode: "press", label: "Shotgun", ifOwned: [shells.amount(8)] },
  },
});

// No magazine: every shot spends 5 plasma. A weapon that overheats has
// `heat: { perShot: 6, overheatAt: 100, coolPerSecond: 40 }` instead of `ammo`.
export const plasmaRifle = defineEntity({
  canonicalName: "plasma_rifle",
  components: {
    weapon: {
      damage: 8,
      range: 64,
      resolution: "hitscan",
      primary: shot,
      ammo: { resource: plasma, costPerShot: 5 },
      glow: glow.byAmmo({ empty: { strength: 0.1 }, full: { strength: 1 } }),
    },
    mesh: { model: "models/cyberpunk_weapons/rifle/model.gltf" },
    touchable: { mode: "press", label: "Plasma rifle" },
  },
});

// Vigor raises the health limit. Full slots leave a weapon where it is, and
// `trade_wieldable` puts down the one in hand for it.
export const hero = defineEntity({
  canonicalName: "player",
  components: {
    health: { max: read(skills.vigor).times(5).plus(100), layers: [{ layer: armor, capacity: 100 }] },
    inventory: { loadout: [shotgun], slots: 6, whenFull: "leave" },
    movement: {
      capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
      ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3 },
      air: {
        forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false,
        jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0,
      },
      fall: { terminalVelocity: 40 },
    },
  },
});

export const healed = defineReaction("pickups.healed", (_on: PlayerEventParams) => flashScreen([0, 1, 0, 0.2], 150));
export const learned = defineReaction("pickups.learned", (on: PlayerEventParams) => on.player.addSlot(skills.xp, 10));
export const pickupEvents = [
  players().on(pickedUp(medkit), [healed]),
  players().on(pickedUp(), [learned]),
];
