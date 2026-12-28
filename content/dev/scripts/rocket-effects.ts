// What the dev rocket launcher shows beside its lights and its glowing exhaust:
// the trail its rocket leaves and the blast it adds wherever it lands. The art is
// tools/gen_dev_particle_sprites.py's.
// Its additive layers fade by colour: black adds nothing, so they dim evenly,
// where `opacityOverLifetime` would thin them to scattered pixels.
// See: docs/particles.md

import { defineParticles } from "postretro";

export const rocketSmoke = defineParticles("rocket_smoke", [
  // Small as it leaves the rocket, most of the way to full size a quarter of a
  // second later, then a slow swell as it fades.
  {
    blend: "additive", sprite: "smoke_puff_isotropic",
    rate: 60, lifetimeMs: 1750,
    direction: [0.8, 0.4, 0.2], spreadDegrees: 100, speed: 0.92, gravityScale: -0.03, drag: 1,
    size: 1, sizeOverLifetime: [0.33, 1.6, 2, 2.2, 2.3, 2.4, 2.45, 2.5],
    spinDegreesPerSecond: -86,
    // Whoever fires looks down the whole trail at the blast behind it: every puff
    // would pass that light on, and the screen flash.
    scatterBias: 0,
    color: [0.9, 0.9, 0.9], colorOverLifetime: [[0.9, 0.9, 0.9], [0.3, 0.3, 0.3], [0, 0, 0]],
  },
  // A short tail of flame. At 30 m/s these leave a quarter of a metre apart.
  {
    blend: "additive", sprite: "glow_puff",
    rate: 120, lifetimeMs: [90, 160],
    spreadDegrees: 12, speed: 2,
    size: 0.55, sizeOverLifetime: [1, 0.4],
    colorOverLifetime: [[1, 0.75, 0.4], [1, 0.3, 0.08]],
    emissive: 2.5, emissiveOverLifetime: [1, 0.2],
  },
]);

export const rocketBlast = defineParticles("rocket_blast", [
  // The flash.
  {
    blend: "additive", sprite: "glow_puff",
    burst: 1, lifetimeMs: 130,
    size: 4.5, sizeOverLifetime: [0.6, 1],
    color: [1, 0.72, 0.4], colorOverLifetime: [[1, 1, 1], [1, 1, 1], [0.3, 0.3, 0.3]],
    emissive: 5, emissiveOverLifetime: [1, 0.5, 0],
  },
  // Fire: out fast, held back by drag, white-hot to a dull red.
  {
    blend: "additive", sprite: "fire_puff",
    burst: [13, 17], lifetimeMs: [240, 460],
    spawnArea: { radius: 0.5 }, spreadDegrees: 85, speed: [2, 7], gravityScale: -0.15, drag: 6,
    size: [0.9, 1.7], sizeOverLifetime: [0.5, 1, 1.15],
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-60, 60],
    colorOverLifetime: [[1, 1, 1], [0.9, 0.72, 0.54], [0.14, 0.06, 0.04]],
    emissive: [3, 4], emissiveOverLifetime: [1, 0.45, 0],
  },
  // The glow the fire leaves hanging.
  {
    blend: "additive", sprite: "glow_puff",
    burst: [3, 5], delayMs: 60, lifetimeMs: [450, 800],
    spawnArea: { radius: 0.6 }, direction: "up", spreadDegrees: 60, speed: [0.3, 1], drag: 1,
    size: [1.2, 2],
    colorOverLifetime: [[0.9, 0.45, 0.16], [0.45, 0.16, 0.055], [0, 0, 0]],
    emissive: 1.2, emissiveOverLifetime: [1, 0.4, 0],
  },
  // Smoke follows the fire for under half a second. It covers what is behind it,
  // so it cannot dim away: each puff shrinks to nothing as it rises.
  {
    blend: "cutout", sprite: "soot_puff",
    delayMs: 90, burst: [5, 7], rate: 34, durationMs: 420, lifetimeMs: [1300, 2300],
    spawnArea: { radius: 0.7 }, direction: "up", spreadDegrees: 45,
    speed: [0.6, 1.8], gravityScale: -0.06, drag: 1.2,
    size: [0.8, 1.5], sizeOverLifetime: [0.4, 1, 1.2, 1.1, 0.7, 0],
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-25, 25], frames: "random",
    color: [[0.2, 0.18, 0.17], [0.42, 0.39, 0.35]],
  },
  // Molten debris: it bounces, settles and goes dark where it lies.
  {
    blend: "cutout", sprite: "molten_drop",
    burst: [12, 18], lifetimeMs: [1800, 3200],
    spreadDegrees: 65, speed: [4, 10], gravityScale: 1, drag: 0.3,
    collide: { bounce: 0.35 },
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-360, 360], frames: "random",
    colorOverLifetime: [[1, 0.72, 0.3], [1, 0.38, 0.1], [0.45, 0.22, 0.14], [0.24, 0.22, 0.21]],
    emissive: [2.5, 4], emissiveOverLifetime: [1, 0.55, 0.12, 0, 0],
  },
  // Torn metal, lit by the room alone.
  {
    blend: "cutout", sprite: "bolt_scrap",
    burst: [4, 7], lifetimeMs: [2000, 3500],
    spreadDegrees: 60, speed: [5, 9], gravityScale: 1, drag: 0.2,
    collide: { bounce: 0.45 },
    rotationDegrees: [0, 360], spinDegreesPerSecond: [-540, 540], frames: "random",
    color: [[0.45, 0.45, 0.5], [0.75, 0.75, 0.78]],
  },
  // Sparks as streaks.
  {
    blend: "additive", sprite: "spark",
    burst: [18, 26], lifetimeMs: [220, 520],
    spreadDegrees: 80, speed: [9, 18], gravityScale: 1, drag: 1,
    size: 0.1, stretchMs: 35,
    colorOverLifetime: [[1, 0.95, 0.7], [1, 0.5, 0.15], [0.7, 0.15, 0.05]], emissive: 5,
  },
]);