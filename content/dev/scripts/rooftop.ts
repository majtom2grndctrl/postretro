// rooftop.map's switches, each moving the sky's controls. The blackout and the
// collapse follow the sky brief's numbers. Sunlight and lamps are baked, so no
// control changes how the roof is lit.

import { defineReaction, wait } from "postretro";
import { screenShake } from "postretro/ui";
import { clouds, dust, power, storm, strike, tower } from "../skies/controls";

export function setupLevel() {
  return {
    reactions: [
      defineReaction("rooftop.blackout", power.set(0, { periodMs: 6000 })),
      defineReaction("rooftop.powerBack", power.set(1, { periodMs: 6000 })),
      defineReaction("rooftop.towerFalls", { sequence: [
        tower.set(0, { periodMs: 4000 }),
        screenShake(8, 1500),
        wait(900),
        dust.set(1, { periodMs: 4000 }),
        wait(1600),
        clouds.set(0, { periodMs: 10000 }),
        wait(3500),
        dust.set(0, { periodMs: 8000 }),
      ] }),
      defineReaction("rooftop.towerBack", { sequence: [
        dust.set(0, { periodMs: 500 }),
        tower.set(1, { periodMs: 4000 }),
        clouds.set(1, { periodMs: 4000 }),
      ] }),
      defineReaction("rooftop.lightning", strike.play({ periodMs: 400 })),
      defineReaction("rooftop.stormBuilds", { sequence: [
        clouds.set(1, { periodMs: 2000 }),
        storm.set(1, { periodMs: 8000 }),
        wait(3000),
        strike.play({ periodMs: 400 }),
        wait(2500),
        strike.play({ periodMs: 400 }),
        wait(1200),
        strike.play({ periodMs: 400 }),
      ] }),
      defineReaction("rooftop.stormPasses", storm.set(0, { periodMs: 10000 })),
    ],
  };
}
