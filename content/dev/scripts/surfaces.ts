// What a hit throws off the dev mod's own surfaces. Every other texture answers
// as the engine's surfaces say.
// See: docs/particles.md

import { defaultParticles, defineParticles, defineSurface, type ParticleLayer } from "postretro";

// Brown where the engine's chips are pale stone: light as split wood, dark as bark.
const wooden = (layer: ParticleLayer): ParticleLayer => ({
  ...layer,
  color: layer.blend === "cutout"
    ? [[0.36, 0.19, 0.08], [0.95, 0.62, 0.32]]
    : [[0.55, 0.42, 0.28], [0.75, 0.6, 0.42]],
});

export const woodChips = defineParticles("wood_chips", defaultParticles.chips.layers.map(wooden));

export const wood = defineSurface("wood", {
  textures: ["wood"],
  impact: { particles: woodChips },
});
