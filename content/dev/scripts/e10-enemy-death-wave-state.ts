import { defineEntity, defineStore } from "postretro";
import { referenceEnemyEntity } from "./reference-enemy";

export const waves = defineStore("waves", {
  kills: { type: "number", default: 0, network: "shared" },
});

// A standard wave has the dev brute's model and behavior. Its fixed, unarmored
// health gives the benchmark exactly one scripted downing hit per fresh enemy.
export const HORDE_HEALTH = 36;
const referenceComponents = referenceEnemyEntity.components;
if (!referenceComponents?.health || !referenceComponents.behavior) {
  throw new Error("The corpse-budget fixture needs the reference enemy's health and behavior");
}
export const hordeEnemyEntity = defineEntity({
  canonicalName: "e10_horde_enemy",
  components: {
    ...referenceComponents,
    health: {
      ...referenceComponents.health,
      max: HORDE_HEALTH,
      layers: [],
      resist: {},
    },
  },
});
