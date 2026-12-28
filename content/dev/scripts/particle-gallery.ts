// particle-gallery.map's switches: the crowd starts stopped, since it takes most
// of the room that every other cutout particle in the level shares. Bay 3's AMMO
// button tops up every weapon that carries a reserve.

import { defineReaction, players } from "postretro";

const REFILL = 500;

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
        players().grantAmmo("shells.buck", REFILL),
        players().grantAmmo("bullets.light", REFILL),
        players().grantAmmo("bullets.rifle", REFILL),
        players().grantAmmo("rockets", REFILL),
      ]),
    ],
  };
}