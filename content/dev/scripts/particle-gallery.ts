// particle-gallery.map's switches: the crowd starts stopped, since it takes most
// of the room that every other cutout particle in the level shares. Bay 3's AMMO
// button tops up every weapon that carries a reserve.

import { defineReaction, players } from "postretro";
import { bulletsLight, bulletsRifle, rockets, shellsBuck } from "./resources";

const REFILL = 600;

export function setupLevel() {
  return {
    reactions: [
      defineReaction("particleGallery.crowdStart", {
        primitive: "setEmitterRate", tag: "gallery_crowd", args: { scale: 1 },
      }),
      defineReaction("particleGallery.crowdStop", {
        primitive: "setEmitterRate", tag: "gallery_crowd", args: { scale: 0 },
      }),
      defineReaction("particleGallery.refillAmmo", [
        players().grantResource(shellsBuck, REFILL),
        players().grantResource(bulletsLight, REFILL),
        players().grantResource(bulletsRifle, REFILL),
        players().grantResource(rockets, REFILL),
      ]),
    ],
  };
}