// REFERENCE CONTENT — the allegiance Scripting surface example as a standalone
// mod manifest, with a mend-typed hitscan sidearm (a copy of
// reference-pistol.ts). Players and drones are allies: a mend hit on a drone
// or a teammate registers without dealing damage, and the `mending` policy
// heals it by the hit's amount; the same hit on a raider damages it. A bullet
// passes a drone. The Luau twin is mend-weapon.luau;
// `startup::allegiance_content_tests` checks both produce the same manifest,
// and `sim::allegiance_dev_fixture_tests` drives both through real hits. The
// dev mod (start-script.ts) imports its pieces for the drone companion's
// playtest; nothing loads this manifest as a mod.
// See: docs/scripting-reference.md (Friendly fire)

import {
  activation,
  defineDamageType,
  defineEntity,
  defineImpactEvent,
  defineMod,
  defineReaction,
  defineResource,
  defineWeaponPlacement,
  when,
} from "postretro";
import {
  defineFaction,
  friendlyFire,
  playerFaction,
  sentiment,
  setFriendlyFire,
  setSentiment,
} from "postretro/combat";

export const drones = defineFaction("drones");
export const raiders = defineFaction("raiders");
export const mend = defineDamageType({ health: 1 });
export const mendCells = defineResource();

export const mending = defineImpactEvent("mending", {}, (impact) => [
  // A protected ally hit by a mend weapon heals by the hit's amount.
  when(impact.type(mend).and(impact.damageScale.eq(0)), [impact.target.grantHealth(impact.raw)]),
]);

// The drones turn on the players.
export const betrayal = defineReaction("allegiance.betrayal", [
  setFriendlyFire(drones.name, playerFaction, { damage: 1 }),
  setSentiment(drones.name, playerFaction, -1),
]);

const mendPistolPlacement = defineWeaponPlacement({
  positionFromCenter: { right: 0.25, up: -0.3, forward: 0.5 },
});

export const mendPistolEntity = defineEntity({
  canonicalName: "mend_pistol",
  components: {
    weapon: {
      damage: 12.0,
      damageType: mend,
      range: 64.0,
      primary: { trigger: "press", recoveryMs: 180.0, steps: [activation.shot()] },
      resolution: "hitscan",
      bloomPerShotDegrees: 1.6,
      bloomMaxDegrees: 4.5,
      bloomDecayDegreesPerSecond: 20.0,
      bloomDecayDelayMs: 90,
      movementSpreadDegrees: 1.5,
      spreadVerticalBias: 0.0,
      viewmodel: "models/cyberpunk_weapons/pistol/model.gltf",
      placement: mendPistolPlacement,
      muzzleOffset: [0.0, 0.225, -0.574],
      ammo: {
        resource: mendCells,
        magazine: 12,
        reserve: 48,
        reloadMs: 500,
        reloadStyle: "magazine",
      },
      sounds: {
        fire: "weapons/pistol_fire",
        dryFire: "weapons/dry_fire",
        reloadStart: "weapons/pistol_reload",
        reloadComplete: "weapons/pistol_slide_release",
      },
    },
    mesh: { model: "models/cyberpunk_weapons/pistol/model.gltf" },
    touchable: { mode: "auto", radius: 1.0 },
  },
});

export default defineMod({
  name: "mend-weapon",
  id: "example.allegiance",
  version: "1",
  factions: [drones, raiders],
  resources: [mendCells],
  damageTypes: [mend],
  events: [mending],
  reactions: [betrayal],
  entities: [mendPistolEntity],
  friendlyFireDefaults: { sameFaction: { damage: 0, shots: "stop" } }, // Doom-style: bodies block, nothing lands
  sentiment: [sentiment(drones.name, playerFaction, { sentiment: 1 })], // no tolerance of its own
  friendlyFire: [
    friendlyFire(drones.name, playerFaction, { damage: 0 }), // nothing lands; shots pass
    friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: [mend] }), // only mend hits register
    friendlyFire(playerFaction, playerFaction, { damage: 0, dispatch: [mend] }),
    friendlyFire(raiders.name, raiders.name, { damage: 1 }), // keep infighting
  ],
});
