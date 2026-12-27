// A level script moves controls, and needs only their file.
import { defineReaction, wait } from "postretro";
import { playSound, screenShake } from "postretro/ui";
import { clouds, dust, power, strike, tower } from "../skies/controls";

export function setupLevel(_ctx: unknown) {
  return {
    reactions: [
      defineReaction("transformerDestroyed", power.set(0, { periodMs: 6000 })),
      defineReaction("towerFalls", { sequence: [
        tower.set(0, { periodMs: 4000 }),
        playSound("collapse"),
        screenShake(8, 1500),
        wait(900),
        dust.set(1, { periodMs: 4000 }),
        wait(1600),
        clouds.set(0, { periodMs: 10000 }),
        wait(3500),
        dust.set(0, { periodMs: 8000 }),
      ] }),
      defineReaction("lightning", strike.play({ periodMs: 400 })),
    ],
  };
}
