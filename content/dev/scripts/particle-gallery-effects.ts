// The effects of maps/particle-gallery.map, each showing one thing alone. The
// map's emitters name them; tools/gen_particle_gallery_map.py places those.

import { defineParticles, type ParticleLayer } from "postretro";

const smoke: ParticleLayer = {
  blend: "additive", sprite: "smoke_puff_isotropic",
  rate: 14, lifetimeMs: [2200, 3200],
  spawnArea: { radius: 0.15 }, spreadDegrees: 14, speed: 0.7, gravityScale: -0.02, drag: 0.3,
  size: 1.1, sizeOverLifetime: [0.35, 1, 1.5],
  rotationDegrees: [0, 360], spinDegreesPerSecond: [-20, 20],
  color: [0.8, 0.8, 0.8], opacityOverLifetime: [0, 0.8, 0.6, 0],
};

const soot: ParticleLayer = {
  blend: "cutout", sprite: "soot_puff",
  rate: 9, lifetimeMs: [2000, 3000],
  spawnArea: { radius: 0.15 }, spreadDegrees: 14, speed: 0.7, gravityScale: -0.02, drag: 0.3,
  size: 0.9, sizeOverLifetime: [0.4, 1, 1.4],
  rotationDegrees: [0, 360], spinDegreesPerSecond: [-20, 20], frames: "random",
  color: [[0.35, 0.33, 0.31], [0.6, 0.57, 0.53]], opacityOverLifetime: [1, 0.8, 0.4, 0],
};

const scrap: ParticleLayer = {
  blend: "cutout", sprite: "bolt_scrap",
  rate: 8, lifetimeMs: [2500, 3500],
  spreadDegrees: 18, speed: [5, 7], gravityScale: 1, drag: 0.1,
  collide: { bounce: 0.4 },
  rotationDegrees: [0, 360], spinDegreesPerSecond: [-300, 300], frames: "random",
};

const sparks: ParticleLayer = {
  blend: "additive", sprite: "spark",
  rate: 60, lifetimeMs: [500, 900],
  spreadDegrees: 30, speed: [6, 9], gravityScale: 1,
  size: 0.1, stretchMs: 35,
  colorOverLifetime: [[1, 0.95, 0.7], [1, 0.5, 0.15], [0.7, 0.15, 0.05]], emissive: 4,
};

// Molten drops, so where each ends stays easy to follow.
const drop: ParticleLayer = {
  blend: "cutout", sprite: "molten_drop",
  rate: 14, lifetimeMs: 2500,
  spreadDegrees: 35, speed: [3, 5], gravityScale: 1, drag: 0.1,
  frames: "random", rotationDegrees: [0, 360],
  colorOverLifetime: [[1, 0.7, 0.3], [1, 0.35, 0.1], [0.3, 0.26, 0.24]],
  emissive: 2, emissiveOverLifetime: [1, 0.4, 0, 0],
};

const gore: ParticleLayer = {
  blend: "cutout", sprite: "impact/blood",
  rate: 26, lifetimeMs: [1200, 2200],
  spreadDegrees: 24, speed: [3, 5], gravityScale: 1, drag: 0.3,
  rotationDegrees: [0, 360], frames: "random",
  color: [[0.32, 0.01, 0.01], [0.6, 0.04, 0.03]],
};

export const particleGallery = [
  defineParticles("gallery_smoke", [smoke]),
  defineParticles("gallery_smoke_smooth", [{ ...smoke, pixelLook: false }]),
  defineParticles("gallery_soot", [soot]),
  defineParticles("gallery_scrap", [scrap]),
  defineParticles("gallery_scrap_smooth", [{ ...scrap, pixelLook: false }]),
  defineParticles("gallery_sparks", [sparks]),
  defineParticles("gallery_sparks_still", [{ ...sparks, stretchMs: 0 }]),
  defineParticles("gallery_die", [{ ...drop, collide: "die" }]),
  defineParticles("gallery_stick", [{ ...drop, collide: "stick" }]),
  defineParticles("gallery_bounce", [{ ...drop, collide: { bounce: 0.5 } }]),
  defineParticles("gallery_gore", [{ ...gore, collide: "stick" }]),
  // Straight down, through the water's surface and on to the bottom.
  defineParticles("gallery_gore_fall", [
    { ...gore, collide: "stick", direction: [0, -1, 0], spreadDegrees: 20, speed: [0.2, 0.8] },
  ]),
  // Hangs in the water.
  defineParticles("gallery_gore_drift", [
    {
      ...gore,
      rate: 14, lifetimeMs: [3000, 4500],
      spawnArea: { box: [0.8, 0.4, 0.8] }, spreadDegrees: 180, speed: [0.05, 0.2], gravityScale: 0,
    },
  ]),
  // Four of these keep over thirteen thousand pieces bouncing, which ask for
  // more casts than the highest tier's frame allows.
  defineParticles("gallery_crowd", [{
    ...drop,
    rate: 1100, lifetimeMs: 3000,
    spreadDegrees: 80, speed: [2, 6], collide: { bounce: 0.6 },
  }]),
];