// particle-gallery.map's switches: the crowd starts stopped, since it takes most
// of the room that every other cutout particle in the level shares.

import { defineReaction } from "postretro";

export function setupLevel() {
  return {
    reactions: [
      defineReaction("particleGallery.crowdStart", {
        primitive: "setEmitterRate", tag: "gallery_crowd", args: { scale: 1 },
      }),
      defineReaction("particleGallery.crowdStop", {
        primitive: "setEmitterRate", tag: "gallery_crowd", args: { scale: 0 },
      }),
    ],
  };
}